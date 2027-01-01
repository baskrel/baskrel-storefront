//! One confidential client in the native preview. No external callback or
//! browser bearer token. The client delivers credentials to a private inbox.
use super::*;
use crate::database::run_sql;
use axum::http::Request;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as URL},
};
use baskrel_customer_postgres::{Authority, Subject};
use baskrel_oauth::{Authorization, Server};
use baskrel_orders_postgres::{BuyerQuery, BuyerSession, DelegatedHistory};
use minijinja::{Value, context};
use sha2::{Digest, Sha256};
use sqlx::Connection;
use webauthn_rs::prelude::{PasskeyAuthentication, PublicKeyCredential, RequestChallengeResponse};
mod tools;

const DENIED: StatusCode = StatusCode::FORBIDDEN;
const OFF: StatusCode = StatusCode::NOT_FOUND;
const RESOURCE: &str = "https://shop.example.test/history";
const CALLBACK: &str = "https://assistant.example.test/return";

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/account/passkey/assistant", post(start))
        .route("/account/passkey/approve", post(approve))
        .route("/account/assistants/revoke", post(revoke))
        .route("/assistant/history", post(tools::read))
}

pub(super) struct Client {
    store: u64,
    server: Server,
    secret: String,
    files: Arc<tempfile::TempDir>,
    pending: HashMap<Uuid, Consent>,
}

struct Consent {
    started: Instant,
    revision: Uuid,
    owner: Subject,
    request: Authorization,
    digest: [u8; 32],
    assertion: PasskeyAuthentication,
    verifier: String,
}

fn opaque() -> String {
    URL.encode(
        [
            Uuid::new_v4().as_bytes().as_slice(),
            Uuid::new_v4().as_bytes().as_slice(),
        ]
        .concat(),
    )
}
fn unavailable(_: impl std::fmt::Debug) -> String {
    "Assistant unavailable".into()
}
impl Accounts {
    /// Native preview only. Supply a private, disposable delivery directory.
    pub fn enable_assistants(
        &mut self,
        db: &Database,
        files: Arc<tempfile::TempDir>,
    ) -> Result<(), String> {
        run_sql(|| async {
            let pool = sqlx::PgPool::connect_with(db.options())
                .await
                .map_err(unavailable)?;
            baskrel_customer_postgres::migrate(&pool)
                .await
                .map_err(unavailable)?;
            pool.close().await;
            Ok(())
        })?;
        let secret = opaque();
        let server = Server::customer_history(
            "https://shop.example.test",
            RESOURCE,
            [baskrel_oauth::Client {
                id: 1,
                name: "local_assistant".into(),
                redirect: CALLBACK.into(),
                secret_hash: Sha256::digest(&secret).into(),
            }],
        )
        .map_err(unavailable)?;
        self.assistants = Some(Client {
            store: db.core_store_id(),
            server,
            secret,
            files,
            pending: Default::default(),
        });
        Ok(())
    }
}
fn subject(buyer: Buyer, selection: Option<Selection>) -> Subject {
    Subject {
        account: buyer.account as i64,
        customer: buyer.customer as i64,
        revision: buyer.revision as i64,
        company: selection.map(|c| c.id as i64),
        membership: selection.map(|c| c.member as i64),
    }
}
impl Client {
    fn authority(&self) -> Authority<'_> {
        Authority::new(self.store as i64, &self.server)
    }
    pub(super) fn active(&self, db: &Database, buyer: Buyer) -> Result<Vec<Value>, StatusCode> {
        run_sql(|| async {
            let mut conn = db.connect().await.map_err(unavailable)?;
            let mut tx = conn.begin().await.map_err(unavailable)?;
            let grants = self
                .authority()
                .active(&mut tx, subject(buyer, None))
                .await
                .map_err(unavailable)?;
            tx.commit().await.map_err(unavailable)?;
            Ok(grants
                .into_iter()
                .map(|g| {
                    let expires = chrono::DateTime::from_timestamp_millis(g.expires_ms())
                        .map(|t| t.format("%H:%M:%S UTC").to_string());
                    context! {id=>g.id(),scope=>g.scope(),company=>g.subject().company,expires}
                })
                .collect())
        })
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
    }
}

#[derive(Deserialize)]
struct Choice {
    scope: String,
    revision: Uuid,
}
async fn start(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(choice): Json<Choice>,
) -> Result<Json<RequestChallengeResponse>, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    let session = &store.browsers[&id];
    let buyer = session.buyer.ok_or(DENIED)?;
    let owner = subject(buyer, session.company);
    if session.revision != choice.revision
        || !(choice.scope == "orders.read"
            || choice.scope == "company.orders.read" && session.company.is_some_and(|c| c.reviewer))
    {
        return Err(DENIED);
    }
    let accounts = store.accounts.as_mut().unwrap();
    let client = accounts.assistants.as_mut().ok_or(OFF)?;
    let verifier = opaque();
    let challenge = URL.encode(Sha256::digest(&verifier));
    let uri = format!(
        "/authorize?response_type=code&client_id=local_assistant&redirect_uri={CALLBACK}&scope={}&state={}&code_challenge_method=S256&code_challenge={challenge}&resource={RESOURCE}",
        choice.scope,
        Uuid::new_v4()
    );
    let request = client
        .server
        .authorize(&Request::get(uri).body(vec![]).map_err(|_| DENIED)?)
        .map_err(|_| DENIED)?;
    let digest = client
        .authority()
        .consent(owner, &request, &choice.scope)
        .map_err(|_| DENIED)?;
    let keys = &accounts.keys;
    let (options, assertion) = keys
        .rp
        .start_passkey_authentication(keys.registered.get(&buyer.account).ok_or(DENIED)?)
        .map_err(|_| DENIED)?;
    // Bind this WebAuthn challenge to exactly one immutable consent and tab revision.
    client
        .pending
        .retain(|_, c| c.started.elapsed() < Duration::from_secs(60));
    client.pending.insert(
        id,
        Consent {
            started: Instant::now(),
            revision: choice.revision,
            owner,
            request,
            digest,
            assertion,
            verifier,
        },
    );
    Ok(Json(options))
}

async fn approve(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(response): Json<PublicKeyCredential>,
) -> Result<String, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    let session = &store.browsers[&id];
    let buyer = session.buyer.ok_or(DENIED)?;
    let owner = subject(buyer, session.company);
    let revision = session.revision;
    let accounts = store.accounts.as_mut().unwrap();
    let consent = accounts
        .assistants
        .as_mut()
        .ok_or(OFF)?
        .pending
        .remove(&id)
        .filter(|c| {
            c.owner == owner
                && c.revision == revision
                && c.started.elapsed() < Duration::from_secs(60)
        })
        .ok_or(DENIED)?;
    let keys = &accounts.keys;
    let result = keys
        .rp
        .finish_passkey_authentication(&response, &consent.assertion)
        .map_err(|_| DENIED)?;
    let mut updated = keys.registered.get(&buyer.account).ok_or(DENIED)?.clone();
    updated
        .iter_mut()
        .find_map(|k| k.update_credential(&result))
        .ok_or(DENIED)?;
    accounts.save_keys(buyer, updated)?;
    let client = accounts.assistants.as_ref().unwrap();
    let db = accounts.database.as_ref().ok_or(OFF)?;
    let issued = run_sql(|| client.exchange(db, consent)).map_err(|_| DENIED)?;
    let grant = issued.grant.id().to_string();
    let path = client.files.path().join(format!("assistant-{grant}"));
    std::fs::write(path, issued.token).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(grant)
}

impl Client {
    async fn exchange(
        &self,
        db: &Database,
        c: Consent,
    ) -> Result<baskrel_customer_postgres::Issued, String> {
        let a = self.authority();
        let scope = c.request.scope();
        if db.core_store_id() != self.store
            || a.consent(c.owner, &c.request, scope).map_err(unavailable)? != c.digest
        {
            return Err(unavailable(()));
        }
        let session = BuyerSession {
            store: self.store,
            account: c.owner.account as u64,
            revision: c.owner.revision as u64,
        };
        let context = match (c.owner.company, c.owner.membership) {
            (Some(id), Some(member)) if scope == "company.orders.read" => {
                session.company_orders(id as u64, member as u64)
            }
            (Some(id), Some(member)) => session.company(id as u64, member as u64),
            _ => session.into(),
        };
        let mut conn = db.connect().await.map_err(unavailable)?;
        let mut tx = conn.begin().await.map_err(unavailable)?;
        baskrel_orders_postgres::list_buyer_orders(
            &mut tx,
            context,
            &BuyerQuery {
                limit: 1,
                ..Default::default()
            },
            None,
        )
        .await
        .map_err(unavailable)?;
        let code = a
            .issue(&mut tx, c.owner, &c.request, scope, new_id() as i64)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        let basic = STANDARD.encode(format!("local_assistant:{}", self.secret));
        let body = format!(
            "grant_type=authorization_code&code={code}&redirect_uri={CALLBACK}&resource={RESOURCE}&code_verifier={}",
            c.verifier
        );
        let request = Request::post("/token")
            .header("authorization", format!("Basic {basic}"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body.into_bytes())
            .map_err(unavailable)?;
        let mut tx = conn.begin().await.map_err(unavailable)?;
        if a.peek_code_subject(&mut tx, &request)
            .await
            .map_err(unavailable)?
            != Some(c.owner)
        {
            return Err(unavailable(()));
        }
        let account = baskrel_customer_accounts_postgres::verify_session_revision(
            &mut tx,
            self.store,
            session.account,
            session.revision,
        )
        .await
        .map_err(unavailable)?;
        if account.customer_id != c.owner.customer as u64 {
            return Err(unavailable(()));
        }
        let issued = a.exchange(&mut tx, &request).await.map_err(unavailable)?;
        if let Some(ref issued) = issued {
            if issued.grant.subject() != c.owner {
                return Err(unavailable(()));
            }
            DelegatedHistory::new(self.store, &self.server, &issued.token)
                .discover(&mut tx)
                .await
                .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)?;
        issued.ok_or_else(|| unavailable(()))
    }
}
#[derive(Deserialize)]
struct Revoke {
    revision: Uuid,
    grant: i64,
}
async fn revoke(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Revoke>,
) -> Result<Redirect, StatusCode> {
    let store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    let session = &store.browsers[&id];
    if session.revision != form.revision {
        return Err(DENIED);
    }
    let buyer = session.buyer.ok_or(DENIED)?;
    let client = store
        .accounts
        .as_ref()
        .unwrap()
        .assistants
        .as_ref()
        .ok_or(OFF)?;
    let db = store.database.as_ref().ok_or(OFF)?;
    let revoked = run_sql(|| async {
        let mut conn = db.connect().await.map_err(unavailable)?;
        let mut tx = conn.begin().await.map_err(unavailable)?;
        let result = client
            .authority()
            .revoke(&mut tx, subject(buyer, None), form.grant)
            .await
            .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(result)
    })
    .map_err(|_| DENIED)?;
    if !revoked {
        return Err(DENIED);
    }
    let _ = std::fs::remove_file(
        client
            .files
            .path()
            .join(format!("assistant-{}", form.grant)),
    );
    Ok(Redirect::to("/account#assistants"))
}

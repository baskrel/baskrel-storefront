//! Local identity provider for disposable and PostgreSQL previews.
use super::*;
use tokio::time::{Duration, Instant};
mod passkeys;
mod persistent;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Buyer {
    pub customer: u64,
    pub account: u64,
    pub revision: u64,
}

fn new_id() -> u64 {
    ((Uuid::new_v4().as_u128() as u64) & i64::MAX as u64).max(1)
}

struct Challenge {
    expected: Option<Buyer>,
    recover: bool,
    email: String,
    code: Uuid,
    expires: Instant,
}

type Delivery = Box<dyn Fn(&str, Uuid) + Send + Sync>;
pub struct Accounts {
    database: Option<Arc<Database>>,
    standing: Box<dyn Fn(Buyer) -> bool + Send + Sync>,
    keys: passkeys::Keys,
    deliver: Delivery,
    users: HashMap<String, Buyer>,
    pending: HashMap<Uuid, Challenge>,
}

impl Accounts {
    pub fn new(deliver: impl Fn(&str, Uuid) + Send + Sync + 'static) -> Self {
        Self {
            database: None,
            standing: Box::new(|_| true),
            keys: passkeys::Keys::default(),
            deliver: Box::new(deliver),
            users: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    /// The trusted shop can reject a blocked account or an outdated revision.
    pub fn with_standing(mut self, check: impl Fn(Buyer) -> bool + Send + Sync + 'static) -> Self {
        self.standing = Box::new(check);
        self
    }

    pub(super) fn active(&self, buyer: Buyer) -> bool {
        self.users.values().any(|u| *u == buyer) && (self.standing)(buyer)
    }

    pub(super) fn email(&self, buyer: Buyer) -> Option<String> {
        self.users
            .iter()
            .find(|(_, u)| **u == buyer)
            .map(|(email, _)| email.clone())
    }
}

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/account", get(profile))
        .merge(passkeys::routes())
        .route("/account/email", post(email))
        .route("/account/verify", post(verify))
        .route("/account/logout", post(logout))
}

async fn logout(State(state): State<Shared>, headers: HeaderMap) -> Redirect {
    let mut store = state.lock().unwrap();
    if let Some(id) = cookie(&headers) {
        store.browsers.remove(&id);
        store.accounts.as_mut().unwrap().pending.remove(&id);
    }
    Redirect::to("/account")
}

async fn profile(State(state): State<Shared>, headers: HeaderMap) -> Response {
    visit(&state, &headers, Page::Account(None))
}

#[derive(Deserialize)]
struct Email {
    email: String,
    action: String,
}

pub(super) fn fictional(email: &str) -> bool {
    email.strip_suffix("@example.test").is_some_and(|name| {
        (1..=64).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

async fn email(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Email>,
) -> Result<Redirect, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| StatusCode::FORBIDDEN)?;
    if store.browsers[&id].buyer.is_some() {
        return Err(StatusCode::FORBIDDEN);
    }
    let accounts = store.accounts.as_mut().unwrap();
    let email = form.email.to_ascii_lowercase();
    if !fictional(&email) {
        return Err(StatusCode::BAD_REQUEST);
    }
    accounts.refresh(&email)?;
    let expected = accounts.users.get(&email).copied();
    accounts.pending.remove(&id);
    if expected.is_none_or(|buyer| accounts.active(buyer))
        && matches!(
            (form.action.as_str(), expected),
            ("register", None) | ("login" | "recover", Some(_))
        )
    {
        let code = Uuid::new_v4();
        (accounts.deliver)(&email, code);
        accounts.pending.insert(
            id,
            Challenge {
                email,
                code,
                expected,
                recover: form.action == "recover",
                expires: Instant::now() + Duration::from_secs(600),
            },
        );
    }
    Ok(Redirect::to("/account"))
}

#[derive(Deserialize)]
struct Verify {
    code: Uuid,
}
async fn verify(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Verify>,
) -> Result<Response, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| StatusCode::FORBIDDEN)?;
    let accounts = store.accounts.as_mut().unwrap();
    let challenge = accounts
        .pending
        .remove(&id)
        .filter(|c| {
            c.code == form.code
                && c.expires > Instant::now()
                && accounts.users.get(&c.email).copied() == c.expected
        })
        .ok_or(StatusCode::FORBIDDEN)?;
    let buyer = if let Some(db) = &accounts.database {
        persistent::verify(db, &challenge).map_err(|_| StatusCode::FORBIDDEN)?
    } else {
        let mut buyer = challenge.expected.unwrap_or_else(|| Buyer {
            account: new_id(),
            customer: new_id(),
            revision: 1,
        });
        if !(accounts.standing)(buyer) {
            return Err(StatusCode::FORBIDDEN);
        }
        if challenge.recover {
            buyer.revision += 1;
        }
        buyer
    };
    if challenge.recover {
        accounts.keys.registered.remove(&buyer.account);
        store.browsers.retain(|_, s| s.buyer != challenge.expected);
    }
    let accounts = store.accounts.as_mut().unwrap();
    accounts.users.insert(challenge.email, buyer);
    Ok(sign_in(&mut store, id, buyer))
}

fn sign_in(store: &mut Store, id: Uuid, buyer: Buyer) -> Response {
    let mut session = store.browsers.remove(&id).unwrap();
    session.buyer = Some(buyer);
    session.signed_in_at = Some(Instant::now());
    session.receipt = None;
    session.revision = Uuid::new_v4();
    let id = Uuid::new_v4();
    store.browsers.insert(id, session);
    let value = format!("baskrel_cart={id}; Path=/; HttpOnly; SameSite=Strict");
    ([(header::SET_COOKIE, value)], Redirect::to("/account")).into_response()
}

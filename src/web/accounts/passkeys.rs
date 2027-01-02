use super::*;
use webauthn_rs::prelude::*;

const DENIED: StatusCode = StatusCode::FORBIDDEN;

pub(super) struct Keys {
    pub(super) rp: Webauthn,
    pub(super) registered: HashMap<u64, Vec<Passkey>>,
    enrollments: HashMap<Uuid, (Instant, PasskeyRegistration)>,
    assertions: HashMap<Uuid, (Instant, Buyer, PasskeyAuthentication)>,
}

const LIFETIME: Duration = Duration::from_secs(60);

impl Keys {
    fn prune(&mut self) {
        self.enrollments
            .retain(|_, (at, _)| at.elapsed() < LIFETIME);
        self.assertions
            .retain(|_, (at, _, _)| at.elapsed() < LIFETIME);
    }
}

impl Accounts {
    pub(super) fn finish_passkey(
        &mut self,
        buyer: Buyer,
        response: &PublicKeyCredential,
        auth: &PasskeyAuthentication,
    ) -> Result<(), StatusCode> {
        let keys = &self.keys;
        let result = keys
            .rp
            .finish_passkey_authentication(response, auth)
            .map_err(|_| DENIED)?;
        let mut updated = keys.registered.get(&buyer.account).ok_or(DENIED)?.clone();
        updated
            .iter_mut()
            .find_map(|key| key.update_credential(&result))
            .ok_or(DENIED)?;
        self.save_keys(buyer, updated)
    }
}

impl Default for Keys {
    fn default() -> Self {
        let origin = Url::parse("http://localhost:4317").unwrap();
        Self {
            rp: WebauthnBuilder::new("localhost", &origin)
                .unwrap()
                .build()
                .unwrap(),
            registered: HashMap::new(),
            enrollments: HashMap::new(),
            assertions: HashMap::new(),
        }
    }
}

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/account/passkey/enroll", post(enroll))
        .route("/account/passkey/save", post(save))
        .route("/account/passkey/login", post(login))
        .route("/account/passkey/finish", post(finish))
        .route(
            "/account/passkey.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("passkey.js"),
                )
            }),
        )
}

async fn enroll(
    State(state): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<CreationChallengeResponse>, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    let buyer = store.browsers[&id].buyer.ok_or(DENIED)?;
    let accounts = store.accounts.as_mut().unwrap();
    let (email, _) = accounts
        .users
        .iter()
        .find(|(_, u)| **u == buyer)
        .ok_or(DENIED)?;
    let keys = &mut accounts.keys;
    let excluded = keys
        .registered
        .get(&buyer.account)
        .map(|keys| keys.iter().map(|key| key.cred_id().clone()).collect());
    let (options, registration) = keys
        .rp
        .start_passkey_registration(
            Uuid::from_u128(buyer.account.into()),
            email,
            email,
            excluded,
        )
        .map_err(|_| DENIED)?;
    keys.prune();
    keys.enrollments.insert(id, (Instant::now(), registration));
    Ok(Json(options))
}

async fn save(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(response): Json<RegisterPublicKeyCredential>,
) -> Result<StatusCode, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    let buyer = store.browsers[&id].buyer.ok_or(DENIED)?;
    let accounts = store.accounts.as_mut().unwrap();
    let keys = &mut accounts.keys;
    let (_, registration) = keys
        .enrollments
        .remove(&id)
        .filter(|(when, _)| when.elapsed() < LIFETIME)
        .ok_or(DENIED)?;
    let key = keys
        .rp
        .finish_passkey_registration(&response, &registration)
        .map_err(|_| DENIED)?;
    if keys
        .registered
        .values()
        .flatten()
        .any(|known| known.cred_id() == key.cred_id())
    {
        return Err(DENIED);
    }
    let mut updated = keys
        .registered
        .get(&buyer.account)
        .cloned()
        .unwrap_or_default();
    updated.push(key);
    accounts.save_keys(buyer, updated)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Login {
    email: String,
}

async fn login(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(request): Json<Login>,
) -> Result<Json<RequestChallengeResponse>, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    if store.browsers[&id].buyer.is_some() {
        return Err(DENIED);
    }
    let accounts = store.accounts.as_mut().unwrap();
    let email = request.email.to_ascii_lowercase();
    accounts.refresh(&email)?;
    let buyer = *accounts.users.get(&email).ok_or(DENIED)?;
    if !accounts.active(buyer) {
        return Err(DENIED);
    }
    let keys = &mut accounts.keys;
    let registered = keys.registered.get(&buyer.account).ok_or(DENIED)?;
    let (options, auth) = keys
        .rp
        .start_passkey_authentication(registered)
        .map_err(|_| DENIED)?;
    keys.prune();
    keys.assertions.insert(id, (Instant::now(), buyer, auth));
    Ok(Json(options))
}

async fn finish(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(response): Json<PublicKeyCredential>,
) -> Result<Response, StatusCode> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store).map_err(|_| DENIED)?;
    let accounts = store.accounts.as_mut().unwrap();
    let keys = &mut accounts.keys;
    let (_, buyer, auth) = keys
        .assertions
        .remove(&id)
        .filter(|(when, buyer, _)| {
            when.elapsed() < LIFETIME
                && accounts.users.values().any(|u| u == buyer)
                && (accounts.standing)(*buyer)
        })
        .ok_or(DENIED)?;
    accounts.finish_passkey(buyer, &response, &auth)?;
    Ok(sign_in(&mut store, id, buyer))
}

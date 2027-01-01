//! Local identity provider for disposable and PostgreSQL previews.
use super::*;
use tokio::time::{Duration, Instant};
mod assistants;
mod companies;
mod history;
pub(super) use companies::reconcile;
pub(crate) use companies::{Selection, choices};
mod passkeys;
mod persistent;
mod purchase;
pub(crate) use history::Continuation;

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
    counter: bool,
    expected: Option<Buyer>,
    recover: bool,
    email: String,
    code: Uuid,
    expires: Instant,
}

struct Approval {
    customer: u64,
    contact: String,
    expires: Instant,
}

#[derive(Clone)]
pub struct CounterStaff {
    store: Uuid,
    approvals: Arc<Mutex<HashMap<Uuid, Approval>>>,
}

impl CounterStaff {
    /// Independently verify the specific buyer first, then give them this
    /// one-time approval outside the contact inbox. Never expose as a route.
    pub fn approve(&self, customer: u64, contact: &str) -> Uuid {
        let proof = Uuid::new_v4();
        let mut approvals = self.approvals.lock().unwrap();
        approvals.retain(|_, a| a.expires > Instant::now());
        approvals.insert(
            proof,
            Approval {
                customer,
                contact: contact.to_ascii_lowercase(),
                expires: Instant::now() + Duration::from_secs(600),
            },
        );
        proof
    }
}

type Delivery = Box<dyn Fn(&str, Uuid) + Send + Sync>;
pub struct Accounts {
    assistants: Option<assistants::Client>,
    staff: Option<CounterStaff>,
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
            assistants: None,
            staff: None,
            database: None,
            standing: Box::new(|_| true),
            keys: passkeys::Keys::default(),
            deliver: Box::new(deliver),
            users: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    /// Keep this handle in the trusted staff application.
    pub fn enable_counter_access(&mut self, db: &Database) -> CounterStaff {
        let staff = CounterStaff {
            store: db.store_id(),
            approvals: Default::default(),
        };
        self.staff = Some(staff.clone());
        staff
    }

    pub(super) fn counter_enabled(&self) -> bool {
        matches!((&self.staff, &self.database), (Some(staff), Some(db)) if staff.store == db.store_id())
    }

    /// The trusted shop can reject a blocked account or an outdated revision.
    pub fn with_standing(mut self, check: impl Fn(Buyer) -> bool + Send + Sync + 'static) -> Self {
        self.standing = Box::new(check);
        self
    }

    pub(super) fn recognizes(&self, buyer: Buyer) -> bool {
        self.users.values().any(|u| *u == buyer)
    }

    pub(super) fn active(&self, buyer: Buyer) -> bool {
        self.recognizes(buyer) && (self.standing)(buyer)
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
        .route("/account", get(history::overview))
        .route("/account/context", post(companies::switch))
        .route("/account/orders", get(history::orders))
        .route("/account/orders/{id}", get(purchase::show))
        .merge(passkeys::routes())
        .merge(assistants::routes())
        .route("/account/email", post(email))
        .route("/account/verify", post(verify))
        .route("/account/logout", post(logout))
}

pub(super) fn forget(store: &mut Store, id: Uuid) {
    store.browsers.remove(&id);
    store.accounts.as_mut().unwrap().pending.remove(&id);
}

async fn logout(State(state): State<Shared>, headers: HeaderMap) -> Redirect {
    let mut store = state.lock().unwrap();
    if let Some(id) = cookie(&headers) {
        forget(&mut store, id);
    }
    Redirect::to("/account")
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
    let counter = form.action == "counter" && accounts.counter_enabled();
    let sms = counter
        && email
            .strip_prefix("+120255501")
            .is_some_and(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()));
    if !sms && !fictional(&email) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let expected = if counter {
        None
    } else {
        accounts.refresh(&email)?;
        accounts.users.get(&email).copied()
    };
    accounts.pending.remove(&id);
    if counter
        || expected.is_none_or(|buyer| accounts.active(buyer))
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
                counter,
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
    proof: Option<String>,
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
                && (c.counter || accounts.users.get(&c.email).copied() == c.expected)
        })
        .ok_or(StatusCode::FORBIDDEN)?;
    let mut login = challenge.email.clone();
    let buyer = if let Some(db) = &accounts.database {
        let customer = if challenge.counter {
            let approval = form
                .proof
                .and_then(|key| Uuid::parse_str(&key).ok())
                .and_then(|key| {
                    accounts
                        .staff
                        .as_ref()?
                        .approvals
                        .lock()
                        .unwrap()
                        .remove(&key)
                })
                .filter(|a| a.contact == challenge.email && a.expires > Instant::now())
                .ok_or(StatusCode::FORBIDDEN)?;
            // Separate passkey-only names keep shared/reassigned destinations
            // out of the email login and recovery paths.
            login = format!("counter-{}", Uuid::new_v4());
            Some(approval.customer)
        } else {
            None
        };
        persistent::verify(db, &challenge, &login, customer).map_err(|_| StatusCode::FORBIDDEN)?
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
    accounts.users.insert(login, buyer);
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

use crate::{
    assets,
    catalogue::Product,
    database::Database,
    pages::{self, Page, Search},
    session::{Action, Change, Confirmation, Session},
    shop::{Error, Shop},
};
use axum::{
    Form, Json, Router,
    extract::{Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const ADDRESS: &str = "127.0.0.1:4317";
pub mod accounts;
mod guest;
pub use guest::GuestDelivery;
type Shared = Arc<Mutex<Store>>;

struct Store {
    accounts: Option<accounts::Accounts>,
    shop: Shop,
    browsers: HashMap<Uuid, Session>,
    next_order: u64,
    database: Option<Arc<Database>>,
    views: pages::Views,
}

pub fn router(products: Vec<Product>) -> Router {
    configured(products, "Baskrel Supply", false, false, None, 1001)
}

pub fn headless(products: Vec<Product>) -> Router {
    configured(products, "Baskrel Supply", false, true, None, 1001)
}

pub fn dev_router(products: Vec<Product>) -> Router {
    configured(products, "Baskrel Supply", true, false, None, 1001)
}

pub fn configured(
    products: Vec<Product>,
    name: &str,
    dev: bool,
    headless: bool,
    database: Option<Database>,
    next_order: u64,
) -> Router {
    build(
        products,
        name,
        dev,
        headless,
        database.map(Arc::new),
        next_order,
        None,
    )
}

pub fn account_shop(
    products: Vec<Product>,
    name: &str,
    dev: bool,
    database: Database,
    next: u64,
    deliver: impl Fn(&str, Uuid) + Send + Sync + 'static,
) -> Result<Router, String> {
    account_shop_with_accounts(
        products,
        name,
        dev,
        database,
        next,
        accounts::Accounts::new(deliver),
    )
}

pub fn account_shop_with_accounts(
    products: Vec<Product>,
    name: &str,
    dev: bool,
    database: Database,
    next: u64,
    accounts: accounts::Accounts,
) -> Result<Router, String> {
    let db = Arc::new(database);
    let accounts = accounts.persistent(db.clone())?;
    Ok(build(
        products,
        name,
        dev,
        false,
        Some(db),
        next,
        Some(accounts),
    ))
}

pub fn account_demo(
    products: Vec<Product>,
    dev: bool,
    headless: bool,
    accounts: accounts::Accounts,
) -> Router {
    build(
        products,
        "Baskrel Supply",
        dev,
        headless,
        None,
        1001,
        Some(accounts),
    )
}

fn build(
    products: Vec<Product>,
    name: &str,
    dev: bool,
    headless: bool,
    database: Option<Arc<Database>>,
    next_order: u64,
    accounts: Option<accounts::Accounts>,
) -> Router {
    let enabled = accounts.is_some() && !headless;
    let views = pages::templates(dev, name, enabled);
    let store = Store {
        accounts,
        shop: Shop::new(products),
        browsers: HashMap::new(),
        next_order,
        database,
        views,
    };

    let mut app = Router::new()
        .route("/products.json", get(products_json))
        .route("/stock", get(stock));
    if !headless {
        if enabled {
            app = app.merge(accounts::routes());
        }
        app = app
            .merge(guest::routes())
            .route("/", get(catalogue))
            .route("/products/{sku}", get(product))
            .route("/cart", get(cart))
            .route("/cart/add", post(add))
            .route("/cart/update", post(update))
            .route("/checkout", get(checkout).post(confirm))
            .route("/orders/{number}", get(receipt));
        app = if dev {
            app.route("/assets/{file}", get(assets::dev_get))
                .route("/__dev/revision", get(crate::dev::revision))
        } else {
            app.route("/assets/{file}", get(assets::get))
        };
    }
    let persistent = enabled && store.database.is_some();
    let state = Arc::new(Mutex::new(store));
    if persistent {
        app = app.layer(middleware::from_fn_with_state(
            state.clone(),
            authenticated_buyer,
        ));
    }
    app.layer(middleware::from_fn(move |request, next| {
        local_only(request, next, dev && !headless, enabled)
    }))
    .with_state(state)
}

// Project only the server-side identity. `current` rechecks standing in the
// handler, and Core locks and verifies the same revision during acceptance.
async fn authenticated_buyer(
    State(state): State<Shared>,
    mut request: Request,
    next: Next,
) -> Response {
    use baskrel_orders_postgres::BuyerSession;
    request.extensions_mut().remove::<BuyerSession>();
    if let Some(id) = cookie(request.headers()) {
        let mut store = state.lock().unwrap();
        if let Some(buyer) = store.browsers.get(&id).and_then(|s| s.buyer) {
            if let Some(selected) = store.browsers[&id].company {
                let choices = match accounts::choices(store.database.as_ref().unwrap(), buyer) {
                    Ok(choices) => choices,
                    Err(code) => return code.into_response(),
                };
                let live = choices
                    .into_iter()
                    .find(|c| c.id == selected.id && c.member == selected.member);
                if live != Some(selected) {
                    store.browsers.get_mut(&id).unwrap().select(live);
                    if live.is_none() && request.uri().path().starts_with("/account/orders/") {
                        return StatusCode::NOT_FOUND.into_response();
                    }
                    if live.is_none() || request.method() == "POST" {
                        return Error::Stale.into_response();
                    }
                }
                if live.is_some_and(|c| c.purchase.is_none())
                    && !request.uri().path().starts_with("/account")
                    && !request.uri().path().starts_with("/assets/")
                {
                    return Redirect::to("/account").into_response();
                }
            }
            request.extensions_mut().insert(BuyerSession {
                store: store.database.as_ref().unwrap().core_store_id(),
                account: buyer.account,
                revision: buyer.revision,
            });
        }
    }
    next.run(request).await
}

async fn local_only(
    request: Request,
    next: Next,
    dev: bool,
    accounts: bool,
) -> Result<Response, StatusCode> {
    let headers = request.headers();
    let host = local_host(accounts);
    let origin = format!("http://{host}");
    if !headers.get(header::HOST).is_some_and(|value| value == host)
        || headers
            .get(header::ORIGIN)
            .is_some_and(|value| value != &origin)
        || (accounts && request.method() == "POST" && !headers.contains_key(header::ORIGIN))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let private = request.uri().path().starts_with("/guest/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    let base = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
    let policy = if private {
        // Keep the Origin header on same-site form submissions. The secret
        // lives only in the fragment and the POST body, never the referrer.
        headers.insert(header::REFERRER_POLICY, "same-origin".parse().unwrap());
        format!("{base}; script-src 'self'")
    } else if dev || accounts {
        format!("{base}; script-src 'self'; connect-src 'self'")
    } else {
        base.to_owned()
    };
    headers.insert(header::CONTENT_SECURITY_POLICY, policy.parse().unwrap());
    Ok(response)
}

fn local_host(accounts: bool) -> &'static str {
    if accounts { "localhost:4317" } else { ADDRESS }
}

async fn products_json(State(state): State<Shared>) -> Response {
    let store = state.lock().unwrap();
    Json(
        store
            .shop
            .products()
            .iter()
            .map(Product::stock)
            .collect::<Vec<_>>(),
    )
    .into_response()
}

#[derive(Deserialize)]
struct Lookup {
    sku: String,
}

async fn stock(
    State(state): State<Shared>,
    Query(query): Query<Lookup>,
) -> Result<Response, StatusCode> {
    let store = state.lock().unwrap();
    let stock = store
        .shop
        .stock(&query.sku)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(Json(stock).into_response())
}

fn cookie(headers: &HeaderMap) -> Option<Uuid> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies
        .split(';')
        .find_map(|part| part.trim().strip_prefix("baskrel_cart=")?.parse().ok())
}

fn current(headers: &HeaderMap, store: &Store) -> Result<Uuid, Error> {
    cookie(headers)
        .filter(|id| {
            store.browsers.get(id).is_some_and(|session| {
                session.buyer.is_none_or(|buyer| {
                    session
                        .signed_in_at
                        .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(8 * 3600))
                        && store
                            .accounts
                            .as_ref()
                            .is_some_and(|accounts| accounts.active(buyer))
                })
            })
        })
        .ok_or(Error::Stale)
}

fn visit(state: &Shared, headers: &HeaderMap, page: Page) -> Response {
    let mut store = state.lock().unwrap();
    let id = current(headers, &store).unwrap_or_else(|_| Uuid::new_v4());
    render(&mut store, id, page)
}

fn render(store: &mut Store, id: Uuid, page: Page) -> Response {
    let Store {
        browsers,
        views,
        shop,
        ..
    } = store;
    let session = browsers.entry(id).or_default();
    match pages::render(views, page, shop, session) {
        Ok((status, html)) => {
            let value = format!("baskrel_cart={id}; Path=/; HttpOnly; SameSite=Strict");
            (status, [(header::SET_COOKIE, value)], Html(html)).into_response()
        }
        Err(Error::EmptyCart) => Redirect::to("/cart").into_response(),
        Err(error) => error.into_response(),
    }
}

async fn catalogue(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(search): Query<Search>,
) -> Response {
    visit(&state, &headers, Page::Catalogue(search))
}

async fn product(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(sku): Path<String>,
) -> Response {
    visit(&state, &headers, Page::Product(sku))
}

async fn cart(State(state): State<Shared>, headers: HeaderMap) -> Response {
    visit(&state, &headers, Page::Cart)
}

async fn checkout(
    State(state): State<Shared>,
    headers: HeaderMap,
    buyer: Option<axum::Extension<baskrel_orders_postgres::BuyerSession>>,
    delivery: Option<axum::Extension<GuestDelivery>>,
) -> Response {
    let guest = buyer.is_none() && state.lock().unwrap().database.is_some();
    visit(
        &state,
        &headers,
        Page::Checkout {
            guest,
            tracking: delivery.is_some(),
        },
    )
}

async fn receipt(
    State(state): State<Shared>,
    headers: HeaderMap,
    buyer: Option<axum::Extension<baskrel_orders_postgres::BuyerSession>>,
    Path(number): Path<u64>,
) -> Response {
    visit(&state, &headers, Page::Receipt(number, buyer.map(|s| s.0)))
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::InvalidEmail => (
                StatusCode::BAD_REQUEST,
                "Enter a valid guest email address.",
            ),
            Self::InvalidQuantity | Self::Overflow => (
                StatusCode::BAD_REQUEST,
                "Choose a smaller, positive quantity.",
            ),
            Self::Storage => (
                StatusCode::SERVICE_UNAVAILABLE,
                "The demo could not save this order. Review your cart and try again.",
            ),
            Self::UnknownItem => (StatusCode::NOT_FOUND, "This page is unavailable."),
            Self::Stale => (
                StatusCode::CONFLICT,
                "Your cart changed. Review it before continuing.",
            ),
            Self::Unavailable => (
                StatusCode::CONFLICT,
                "There’s less stock available. Review your cart and try again.",
            ),
            Self::EmptyCart => (StatusCode::CONFLICT, "Your cart is empty."),
        };
        let page = include_str!("../templates/problem.html").replace("{{ message }}", message);
        (status, Html(page)).into_response()
    }
}

async fn add(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Change>,
) -> Result<Redirect, Error> {
    change(&state, &headers, form, Action::Add)
}

async fn update(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Change>,
) -> Result<Redirect, Error> {
    change(&state, &headers, form, Action::Set)
}

fn change(
    state: &Shared,
    headers: &HeaderMap,
    form: Change,
    action: Action,
) -> Result<Redirect, Error> {
    let mut store = state.lock().unwrap();
    let id = current(headers, &store)?;
    let Store { shop, browsers, .. } = &mut *store;
    browsers.get_mut(&id).unwrap().change(shop, form, action)?;
    Ok(Redirect::to("/cart"))
}

async fn confirm(
    State(state): State<Shared>,
    headers: HeaderMap,
    buyer: Option<axum::Extension<baskrel_orders_postgres::BuyerSession>>,
    delivery: Option<axum::Extension<GuestDelivery>>,
    Form(form): Form<Confirmation>,
) -> Result<Redirect, Error> {
    let mut store = state.lock().unwrap();
    let id = current(&headers, &store)?;
    let Store {
        shop,
        browsers,
        next_order,
        database,
        ..
    } = &mut *store;
    let expected = *next_order;
    let purchase = browsers[&id].cart.purchase;
    let buyer = buyer.map(|s| s.0);
    let lifetime = if form.tracking {
        Some(
            delivery
                .as_ref()
                .filter(|_| buyer.is_none() && database.is_some())
                .ok_or(Error::Stale)?
                .0
                .lifetime,
        )
    } else {
        None
    };
    let mut message = None;
    if lifetime.is_some() && !accounts::fictional(&form.email.trim().to_ascii_lowercase()) {
        return Err(Error::InvalidEmail);
    }
    let contact = if buyer.is_none() && database.is_some() {
        Some(
            baskrel_values::ContactDetails {
                email: form.email.clone(),
                name: None,
                phone: None,
            }
            .normalized()
            .map_err(|_| Error::InvalidEmail)?,
        )
    } else {
        None
    };
    let pickup = match form.pickup {
        crate::session::Pickup::Morning => "morning",
        crate::session::Pickup::Afternoon => "afternoon",
    };
    let number =
        browsers
            .get_mut(&id)
            .unwrap()
            .confirm(shop, form, next_order, buyer, |quote| {
                if let Some(db) = database {
                    message = match contact {
                        Some(contact) => {
                            db.record_guest(expected, pickup, quote, contact, lifetime)
                        }
                        None => crate::database::run_sql(|| {
                            db.accept(expected, pickup, quote, buyer, None, purchase)
                        }),
                    }
                    .map_err(|_| Error::Storage)?;
                }
                Ok(())
            })?;
    let host = local_host(store.accounts.is_some());
    drop(store);
    if let (Some(config), Some(link)) = (delivery, message) {
        config.send(host, number, "", link);
    }
    Ok(Redirect::to(&format!("/orders/{number}")))
}

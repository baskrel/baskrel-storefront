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
type Shared = Arc<Mutex<Store>>;

struct Store {
    shop: Shop,
    browsers: HashMap<Uuid, Session>,
    next_order: u64,
    database: Option<Database>,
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
    let views = pages::templates(dev, name);
    let store = Store {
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
        app = app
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
    app.layer(middleware::from_fn(move |request, next| {
        local_only(request, next, dev && !headless)
    }))
    .with_state(Arc::new(Mutex::new(store)))
}

async fn local_only(request: Request, next: Next, dev: bool) -> Result<Response, StatusCode> {
    let headers = request.headers();
    if !headers
        .get(header::HOST)
        .is_some_and(|value| value == ADDRESS)
        || headers
            .get(header::ORIGIN)
            .is_some_and(|value| value != "http://127.0.0.1:4317")
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    let base = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
    let policy = if dev {
        format!("{base}; script-src 'self'; connect-src 'self'")
    } else {
        base.to_owned()
    };
    headers.insert(header::CONTENT_SECURITY_POLICY, policy.parse().unwrap());
    Ok(response)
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
        .filter(|id| store.browsers.contains_key(id))
        .ok_or(Error::Stale)
}

fn visit(state: &Shared, headers: &HeaderMap, page: Page) -> Response {
    let mut store = state.lock().unwrap();
    let id = current(headers, &store).unwrap_or_else(|_| Uuid::new_v4());
    let Store {
        browsers,
        views,
        shop,
        ..
    } = &mut *store;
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

async fn checkout(State(state): State<Shared>, headers: HeaderMap) -> Response {
    visit(&state, &headers, Page::Checkout)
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
    let buyer = buyer.map(|s| s.0);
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
                    db.record_for(expected, pickup, quote, buyer)
                        .map_err(|error| {
                            eprintln!("Order storage failed: {error}");
                            Error::Storage
                        })?;
                }
                Ok(())
            })?;
    Ok(Redirect::to(&format!("/orders/{number}")))
}

use super::{Shared, local_host};
use axum::{
    Extension, Form, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use baskrel_orders_postgres::guest::{Delivery, Guest, Lifetime, Tracking};
use minijinja::context;
use serde::Deserialize;
use sqlx::Connection;
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

type SendLocal = dyn Fn(&str, &str) + Send + Sync;

/// Inject as an Axum extension in a local PostgreSQL shop. The callback
/// receives a fictional destination and a private URL. Never log either.
#[derive(Clone)]
pub struct GuestDelivery {
    pub(super) lifetime: Lifetime,
    send_local: Arc<SendLocal>,
}

impl GuestDelivery {
    /// Local account-shop double, using the same fictional inbox as sign-in.
    pub fn inbox(inbox: Arc<tempfile::TempDir>) -> Self {
        Self::new(Lifetime::default(), move |address, url| {
            use std::io::Write;
            if !super::accounts::fictional(address) {
                return;
            }
            let suffix = if url.contains("/replace#") {
                "verify"
            } else {
                "guest"
            };
            let save = || -> std::io::Result<()> {
                let mut file = tempfile::NamedTempFile::new_in(inbox.path())?;
                file.write_all(url.as_bytes())?;
                file.persist(inbox.path().join(format!("{address}.{suffix}")))?;
                Ok(())
            };
            if save().is_err() {
                eprintln!("Could not write the demo inbox.")
            }
        })
    }

    pub fn new(
        lifetime: Lifetime,
        send_local: impl Fn(&str, &str) + Send + Sync + 'static,
    ) -> Self {
        Self {
            lifetime,
            send_local: Arc::new(send_local),
        }
    }

    pub(super) fn send(&self, host: &str, number: u64, suffix: &str, message: Delivery) {
        let url = format!("http://{host}/guest/{number}{suffix}#{}", message.secret());
        (self.send_local)(message.destination(), &url)
    }
}

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/guest/{number}", get(open).post(submit))
        .route("/guest/{number}/recover", post(submit))
        .route("/guest/{number}/replace", get(open).post(submit))
        .route("/guest/read.js", get(script))
}

async fn script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript")],
        r#"
const secret = location.hash.slice(1);
history.replaceState(null, "", location.pathname);
if (/^[0-9a-f]{64}$/.test(secret)) document.querySelector("[name=secret]").value = secret;
"#,
    )
}

async fn open(
    config: Option<Extension<GuestDelivery>>,
    Path(number): Path<u64>,
    uri: axum::http::Uri,
) -> Response {
    if config.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let button = if uri.path().ends_with("/replace") {
        "Confirm replacement"
    } else {
        "View order"
    };
    Html(format!(r#"<!doctype html><html lang="en"><meta name="viewport" content="width=device-width">
<title>Private tracking</title><h1>Private tracking</h1>
<form method="post"><label>Private code <input type="password" name="secret" autocomplete="off" required></label>
<button>{button}</button></form>
<p>Without JavaScript, paste the part of your link after #.</p>
<form method="post" action="/guest/{number}/recover">
<label>Original email <input type="email" name="email" required></label><button>Request replacement</button>
</form><script src="/guest/read.js"></script></html>"#)).into_response()
}

#[derive(Deserialize)]
struct Input {
    #[serde(default)]
    secret: String,
    #[serde(default)]
    email: String,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(i64::MAX, |t| t.as_millis() as i64)
}

async fn submit(
    State(state): State<Shared>,
    config: Option<Extension<GuestDelivery>>,
    Path(number): Path<u64>,
    uri: axum::http::Uri,
    Form(input): Form<Input>,
) -> Result<Response, StatusCode> {
    let Extension(config) = config.ok_or(StatusCode::NOT_FOUND)?;
    let db = state
        .lock()
        .unwrap()
        .database
        .clone()
        .ok_or(StatusCode::NOT_FOUND)?;
    let guest = Guest {
        store: db.core_store_id(),
        id: number.try_into().map_err(|_| StatusCode::NOT_FOUND)?,
    };
    let unavailable = |_| StatusCode::SERVICE_UNAVAILABLE;
    let mut conn = db.connect().await.map_err(unavailable)?;
    let mut tx = conn.begin().await.map_err(unavailable)?;
    let (message, suffix) = if uri.path().ends_with("/recover") {
        (
            guest.challenge(&mut tx, &input.email, now).await,
            "/replace",
        )
    } else if uri.path().ends_with("/replace") {
        (
            guest
                .replace(&mut tx, &input.secret, config.lifetime, now)
                .await,
            "",
        )
    } else {
        let view = guest
            .track(&mut tx, &input.secret, now)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        tx.commit().await.map_err(unavailable)?;
        return render(view.ok_or(StatusCode::NOT_FOUND)?);
    };
    let message = message.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    tx.commit().await.map_err(unavailable)?;
    if let Some(message) = message {
        let host = local_host(state.lock().unwrap().accounts.is_some());
        config.send(host, number, suffix, message);
    }
    Ok((
        StatusCode::ACCEPTED,
        "If eligible, check the original mailbox.",
    )
        .into_response())
}

fn render(view: Tracking) -> Result<Response, StatusCode> {
    let items=view.items.iter().map(|item|context!{
        name=>item.name.as_deref().unwrap_or("Item"),quantity=>item.thousandths/1000, price=>item.unit_price_minor
    }).collect::<Vec<_>>();
    let html=crate::pages::environment().render_named_str("tracking.html",
        r#"<!doctype html><html lang="en"><meta name="viewport" content="width=device-width">
<title>Guest order</title><h1>Guest order · {{ status }}</h1>
<h2>Original items</h2><ul>{% for item in items %}<li>{{item.quantity}} × {{item.name}} at {{item.price|cad}}</li>{% endfor %}</ul>
<p>Total CAD {{total|cad}} including tax {{tax|cad}}</p>
<p>Paid {{paid|cad}} · Refunded {{refunded|cad}} · Balance {{balance|cad}}</p>
{% if pending %}<p>Payment update pending</p>{% endif %}
<p>Recorded shipments: {{shipments}}</p></html>"#,
        context!{items,status=>format!("{:?}",view.status),total=>view.gross_minor,tax=>view.tax_minor,
        paid=>view.captured_minor,refunded=>view.refunded_minor,balance=>view.balance_minor,
        pending=>view.pending_capture||view.pending_refund,shipments=>view.shipments})
        .map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Html(html).into_response())
}

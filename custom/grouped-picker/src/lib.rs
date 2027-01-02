//! Opt-in grouped product picker.

use axum::{
    Extension, Form, Router,
    extract::{OriginalUri, Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use std::{collections::BTreeMap, fmt::Write, sync::Arc};

/// A host-provided choice and its nested groups.
pub struct Choice {
    pub id: String,
    pub label: String,
    /// Units sharing one nested configuration. For independent copies use
    /// separate sibling choices with [`Choice::into_occurrence`].
    pub max: u32,
    /// Host-provided availability text. A zero maximum disables this control.
    pub availability: String,
    pub groups: Vec<Group>,
}

impl Choice {
    /// Project one independently configurable copy. Supply a stable, unique
    /// sibling ID bound to this placement by the host, and a shopper-facing
    /// copy label. The ID replaces the choice ID, adding no path components.
    /// Build one choice per allowed slot; validate the combined limit at quote.
    pub fn into_occurrence(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.id = id.into();
        self.label = label.into();
        self.max = self.max.min(1);
        for group in &mut self.groups {
            group.label = format!("{}: {}", self.label, group.label);
        }
        self
    }
}

/// A group in a host-provided product projection.
pub struct Group {
    pub id: String,
    pub label: String,
    /// Host-provided requirement and progress description.
    pub progress: String,
    pub choices: Vec<Choice>,
}

/// A host-provided product projection. Prices are display text, not amounts
/// accepted from the browser.
pub struct Product {
    pub name: String,
    pub price: String,
    /// Host-provided price breakdown, including any discounts and taxes.
    pub details: Vec<(String, String)>,
    pub groups: Vec<Group>,
}

/// One selected choice, identified by alternating group and choice IDs.
pub struct Selection {
    pub path: Vec<String>,
    pub quantity: u32,
}

/// An authoritative review and an opaque, host-issued commitment token.
pub struct Quote {
    pub product: Product,
    pub token: String,
    /// Labels for the exact selection bound to this quote.
    pub summary: Vec<String>,
}

/// The host's current editable entry projection.
pub struct Edit {
    pub product: Product,
    pub selections: Vec<Selection>,
}

/// A cart entry supplied by the host for the current session.
pub struct CartEntry {
    pub product: String,
    pub entry: String,
    pub summary: String,
}

/// Result of an atomic host cart operation.
pub enum CartResult {
    Applied {
        entry: String,
        summary: String,
    },
    Changed {
        previous: String,
        review: Quote,
        selections: Vec<Selection>,
        entry: Option<String>,
    },
    Conflict(String),
}

/// A trusted session identifier inserted by the host's authentication middleware.
/// Never construct this directly from an unverified request value.
#[derive(Clone)]
pub struct SessionContext(pub String);

/// The application remains responsible for all commerce decisions.
pub trait Host: Send + Sync + 'static {
    fn product(&self, session: &SessionContext, id: &str) -> Option<Product>;
    /// Validate all paths, quantities, availability and pricing on the server.
    fn quote(
        &self,
        session: &SessionContext,
        id: &str,
        entry: Option<&str>,
        selections: &[Selection],
    ) -> Result<Quote, String>;
    /// Return an entry only when it belongs to the given session.
    fn edit(&self, _session: &SessionContext, _id: &str, _entry: &str) -> Option<Edit> {
        None
    }
    /// Return only entries accessible to this session.
    fn cart(&self, _session: &SessionContext) -> Option<Vec<CartEntry>> {
        None
    }
    /// Atomically validate the reviewed token and apply or replay its cart operation.
    fn commit(&self, _session: &SessionContext, _id: &str, _token: &str) -> CartResult {
        CartResult::Conflict("Cart operation is not configured".into())
    }
}

/// Construct an opt-in router. Mount it under an application-owned path.
pub fn router(host: Arc<dyn Host>) -> Router {
    Router::new()
        .route("/cart", get(cart))
        .route("/{id}", get(product))
        .route("/{id}/quote", post(quote))
        .route("/{id}/add", post(add))
        .route("/{id}/edit/{entry}", get(edit))
        .with_state(host)
}

async fn cart(
    State(host): State<Arc<dyn Host>>,
    session: Option<Extension<SessionContext>>,
) -> Result<Html<String>, StatusCode> {
    let Extension(session) = session.ok_or(StatusCode::UNAUTHORIZED)?;
    let entries = host.cart(&session).ok_or(StatusCode::NOT_FOUND)?;
    let mut html = String::from("<!doctype html><html lang=\"en\"><body><main><h1>Cart</h1><ul>");
    for entry in entries {
        html.push_str(&format!("<li>{}", escape(&entry.summary)));
        if let (Some(product), Some(id)) =
            (path_segment(&entry.product), path_segment(&entry.entry))
        {
            html.push_str(&format!(" <a href=\"./{product}/edit/{id}\">Edit</a>"));
        }
        html.push_str("</li>");
    }
    html.push_str("</ul></main></body></html>");
    Ok(Html(html))
}

fn path_segment(value: &str) -> Option<String> {
    if value.is_empty() || value == "." || value == ".." {
        return None;
    }
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'~') {
            result.push(char::from(byte));
        } else {
            write!(result, "%{byte:02X}").unwrap();
        }
    }
    Some(result)
}

async fn product(
    State(host): State<Arc<dyn Host>>,
    Path(id): Path<String>,
    OriginalUri(uri): OriginalUri,
    session: Option<Extension<SessionContext>>,
) -> Result<Html<String>, StatusCode> {
    let Extension(session) = session.ok_or(StatusCode::UNAUTHORIZED)?;
    let product = host.product(&session, &id).ok_or(StatusCode::NOT_FOUND)?;
    let segment = uri
        .path()
        .rsplit('/')
        .next()
        .ok_or(StatusCode::BAD_REQUEST)?;
    Ok(Html(render(
        &product,
        &[],
        &format!("./{segment}/quote"),
        None,
        None,
        None,
    )))
}

async fn edit(
    State(host): State<Arc<dyn Host>>,
    Path((id, entry)): Path<(String, String)>,
    session: Option<Extension<SessionContext>>,
) -> Result<Html<String>, StatusCode> {
    let Extension(session) = session.ok_or(StatusCode::UNAUTHORIZED)?;
    let edit = host
        .edit(&session, &id, &entry)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Html(render(
        &edit.product,
        &edit.selections,
        "../quote",
        None,
        None,
        Some(&entry),
    )))
}

async fn quote(
    State(host): State<Arc<dyn Host>>,
    Path(id): Path<String>,
    session: Option<Extension<SessionContext>>,
    Form(fields): Form<BTreeMap<String, String>>,
) -> Result<Response, StatusCode> {
    let Extension(session) = session.ok_or(StatusCode::UNAUTHORIZED)?;
    let entry = fields.get("entry").map(String::as_str);
    let mut selections = Vec::new();
    for (key, value) in &fields {
        let Some(encoded) = key.strip_prefix("q.") else {
            continue;
        };
        let quantity: u32 = value.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
        let path = decode_path(encoded).ok_or(StatusCode::BAD_REQUEST)?;
        if quantity > 0 {
            selections.push(Selection { path, quantity });
        }
    }
    match host.quote(&session, &id, entry, &selections) {
        Ok(review) => Ok(Html(render(
            &review.product,
            &selections,
            "quote",
            None,
            Some(&review),
            entry,
        ))
        .into_response()),
        Err(error) => {
            let product = if let Some(entry) = entry {
                host.edit(&session, &id, entry).map(|edit| edit.product)
            } else {
                host.product(&session, &id)
            }
            .ok_or(StatusCode::NOT_FOUND)?;
            Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Html(render(
                    &product,
                    &selections,
                    "quote",
                    Some(&error),
                    None,
                    entry,
                )),
            )
                .into_response())
        }
    }
}

async fn add(
    State(host): State<Arc<dyn Host>>,
    Path(id): Path<String>,
    session: Option<Extension<SessionContext>>,
    Form(fields): Form<BTreeMap<String, String>>,
) -> Result<Response, StatusCode> {
    let Extension(session) = session.ok_or(StatusCode::UNAUTHORIZED)?;
    let token = fields.get("token").ok_or(StatusCode::BAD_REQUEST)?;
    match host.commit(&session, &id, token) {
        CartResult::Applied { entry, summary } => {
            let mut html = format!("<!doctype html><html lang=\"en\"><body><main><p>{}</p><a href=\"../cart\">View cart</a>", escape(&summary));
            if let Some(entry) = path_segment(&entry) {
                write!(html, " <a href=\"edit/{entry}\">Edit entry</a>").unwrap();
            }
            html.push_str("</main></body></html>");
            Ok(Html(html).into_response())
        }
        CartResult::Changed { previous, review, selections, entry } => {
            let message = format!("Terms changed from {previous}. Review the new terms and accept again.");
            Ok((StatusCode::CONFLICT, Html(render(&review.product, &selections, "quote", Some(&message), Some(&review), entry.as_deref()))).into_response())
        }
        CartResult::Conflict(error) => Ok((StatusCode::CONFLICT, Html(format!("<!doctype html><html lang=\"en\"><body><main><p role=\"alert\">{}</p></main></body></html>", escape(&error)))).into_response()),
    }
}

fn decode_path(encoded: &str) -> Option<Vec<String>> {
    if encoded.len() > 4096 {
        return None;
    }
    let mut path = Vec::new();
    for part in encoded.split('.') {
        if part.is_empty() || part.len() % 2 != 0 || path.len() >= 64 {
            return None;
        }
        let bytes: Option<Vec<_>> = part
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let hex = std::str::from_utf8(pair).ok()?;
                u8::from_str_radix(hex, 16).ok()
            })
            .collect();
        path.push(String::from_utf8(bytes?).ok()?);
    }
    (path.len() % 2 == 0).then_some(path)
}

fn render(
    product: &Product,
    selections: &[Selection],
    action: &str,
    error: Option<&str>,
    review: Option<&Quote>,
    entry: Option<&str>,
) -> String {
    let mut html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title></head><body><main><h1>{}</h1><p>{}</p><form method=\"post\" action=\"{}\">",
        escape(&product.name),
        escape(&product.name),
        escape(&product.price),
        escape(action)
    );
    if let Some(error) = error {
        html.push_str(&format!("<p role=\"alert\">{}</p>", escape(error)));
    }
    if !product.details.is_empty() {
        html.push_str("<dl>");
        for (label, value) in &product.details {
            write!(html, "<dt>{}</dt><dd>{}</dd>", escape(label), escape(value)).unwrap();
        }
        html.push_str("</dl>");
    }
    if let Some(entry) = entry {
        html.push_str(&format!(
            "<input type=\"hidden\" name=\"entry\" value=\"{}\">",
            escape(entry)
        ));
    }
    let mut next_id = 0;
    render_groups(
        &mut html,
        &product.groups,
        &mut next_id,
        &mut Vec::new(),
        selections,
    );
    html.push_str("<button type=\"submit\">Update quote</button></form>");
    if let Some(review) = review {
        html.push_str("<section aria-labelledby=\"review-title\"><h2 id=\"review-title\">Reviewed selection</h2><ul>");
        for label in &review.summary {
            write!(html, "<li>{}</li>", escape(label)).unwrap();
        }
        html.push_str("</ul><p>Only the last reviewed choices will be saved. Update the quote to review changes.</p>");
        html.push_str(&format!("<form method=\"post\" action=\"add\"><input type=\"hidden\" name=\"token\" value=\"{}\"><button type=\"submit\">Accept reviewed choices</button></form></section>", escape(&review.token)));
    }
    html.push_str("</main></body></html>");
    html
}

fn render_groups(
    html: &mut String,
    groups: &[Group],
    next_id: &mut usize,
    path: &mut Vec<String>,
    selections: &[Selection],
) {
    for group in groups {
        path.push(group.id.clone());
        html.push_str(&format!(
            "<fieldset><legend>{}</legend><p>{}</p>",
            escape(&group.label),
            escape(&group.progress)
        ));
        for choice in &group.choices {
            path.push(choice.id.clone());
            let id = *next_id;
            *next_id += 1;
            let mut name = String::from("q");
            for component in path.iter() {
                name.push('.');
                for byte in component.as_bytes() {
                    write!(name, "{byte:02x}").unwrap();
                }
            }
            let value = selections
                .iter()
                .find(|selection| selection.path == *path)
                .map_or(0, |selection| selection.quantity);
            html.push_str(&format!(
                "<div><label for=\"choice-{id}\">{}</label> <input id=\"choice-{id}\" name=\"{name}\" type=\"number\" min=\"0\" max=\"{}\" value=\"{value}\" aria-describedby=\"choice-info-{id}\"{}><span id=\"choice-info-{id}\">{}</span></div>",
                escape(&choice.label),
                choice.max,
                if choice.max == 0 { " disabled" } else { "" },
                escape(&choice.availability)
            ));
            render_groups(html, &choice.groups, next_id, path, selections);
            path.pop();
        }
        html.push_str("</fieldset>");
        path.pop();
    }
}

fn escape(value: &str) -> String {
    let mut result = String::new();
    for c in value.chars() {
        match c {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\'' => result.push_str("&#39;"),
            _ => result.push(c),
        }
    }
    result
}

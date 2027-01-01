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
    pub max: u32,
    pub groups: Vec<Group>,
}

/// A group in a host-provided product projection.
pub struct Group {
    pub id: String,
    pub label: String,
    pub choices: Vec<Choice>,
}

/// A host-provided product projection. Prices are display text, not amounts
/// accepted from the browser.
pub struct Product {
    pub name: String,
    pub price: String,
    pub groups: Vec<Group>,
}

/// One selected choice, identified by alternating group and choice IDs.
pub struct Selection {
    pub path: Vec<String>,
    pub quantity: u32,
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
        selections: &[Selection],
    ) -> Result<Product, String>;
}

/// Construct an opt-in router. Mount it under an application-owned path.
pub fn router(host: Arc<dyn Host>) -> Router {
    Router::new()
        .route("/{id}", get(product))
        .route("/{id}/quote", post(quote))
        .with_state(host)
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
    )))
}

async fn quote(
    State(host): State<Arc<dyn Host>>,
    Path(id): Path<String>,
    session: Option<Extension<SessionContext>>,
    Form(fields): Form<BTreeMap<String, String>>,
) -> Result<Response, StatusCode> {
    let Extension(session) = session.ok_or(StatusCode::UNAUTHORIZED)?;
    let mut selections = Vec::new();
    for (key, value) in fields {
        let Some(encoded) = key.strip_prefix("q.") else {
            continue;
        };
        let quantity: u32 = value.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
        let path = decode_path(encoded).ok_or(StatusCode::BAD_REQUEST)?;
        if quantity > 0 {
            selections.push(Selection { path, quantity });
        }
    }
    match host.quote(&session, &id, &selections) {
        Ok(product) => Ok(Html(render(&product, &selections, "quote", None)).into_response()),
        Err(error) => {
            let product = host.product(&session, &id).ok_or(StatusCode::NOT_FOUND)?;
            Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Html(render(&product, &selections, "quote", Some(&error))),
            )
                .into_response())
        }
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
    let mut next_id = 0;
    render_groups(
        &mut html,
        &product.groups,
        &mut next_id,
        &mut Vec::new(),
        selections,
    );
    html.push_str("<button type=\"submit\">Update quote</button></form></main></body></html>");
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
            "<fieldset><legend>{}</legend>",
            escape(&group.label)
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
                "<div><label for=\"choice-{id}\">{}</label> <input id=\"choice-{id}\" name=\"{name}\" type=\"number\" min=\"0\" max=\"{}\" value=\"{value}\"></div>",
                escape(&choice.label),
                choice.max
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

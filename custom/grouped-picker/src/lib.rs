//! Opt-in grouped product picker.

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::Html,
    routing::get,
};
use std::sync::Arc;

/// A host-provided choice label.
pub struct Choice {
    pub label: String,
}

/// A host-provided product projection. Prices are display text, not amounts
/// accepted from the browser.
pub struct Product {
    pub name: String,
    pub price: String,
    pub choices: Vec<Choice>,
}

/// The application remains responsible for all commerce decisions.
pub trait Host: Send + Sync + 'static {
    fn product(&self, id: &str) -> Option<Product>;
}

/// Construct an opt-in router. Mount it under an application-owned path.
pub fn router(host: Arc<dyn Host>) -> Router {
    Router::new().route("/{id}", get(product)).with_state(host)
}

async fn product(
    State(host): State<Arc<dyn Host>>,
    Path(id): Path<String>,
) -> Result<Html<String>, StatusCode> {
    let product = host.product(&id).ok_or(StatusCode::NOT_FOUND)?;
    let mut html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title></head><body><main><h1>{}</h1><p>{}</p><ul>",
        escape(&product.name),
        escape(&product.name),
        escape(&product.price)
    );
    for choice in product.choices {
        html.push_str(&format!("<li>{}</li>", escape(&choice.label)));
    }
    html.push_str("</ul></main></body></html>");
    Ok(Html(html))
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

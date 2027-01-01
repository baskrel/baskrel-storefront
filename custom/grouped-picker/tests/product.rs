use axum::{Extension, Router, body::Body, http::Request};
use baskrel_grouped_picker::{Choice, Group, Host, Product, SessionContext, router};
use std::sync::Arc;
use tower::ServiceExt;

struct FakeHost;

impl Host for FakeHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Gift box".into(),
            price: "$12.34".into(),
            details: vec![],
            groups: vec![Group {
                id: "gift".into(),
                label: "Gift".into(),
                progress: String::new(),
                choices: vec![Choice {
                    id: "choice".into(),
                    label: "<script>alert('choice')</script>".into(),
                    max: 1,
                    availability: String::new(),
                    groups: vec![],
                }],
            }],
        })
    }
    fn quote(
        &self,
        _session: &SessionContext,
        _id: &str,
        _entry: Option<&str>,
        _selections: &[baskrel_grouped_picker::Selection],
    ) -> Result<baskrel_grouped_picker::Quote, String> {
        Err("Not configured".into())
    }
}

#[tokio::test]
async fn product_route_escapes_choices_and_shows_host_price() {
    let app = Router::new()
        .nest("/picker", router(Arc::new(FakeHost)))
        .layer(Extension(SessionContext("test".into())));
    let response = app
        .oneshot(
            Request::builder()
                .uri("/picker/box")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains("$12.34"), "{html}");
    assert!(
        html.contains("&lt;script&gt;alert(&#39;choice&#39;)&lt;/script&gt;"),
        "{html}"
    );
    assert!(!html.contains("<script>"), "{html}");
}

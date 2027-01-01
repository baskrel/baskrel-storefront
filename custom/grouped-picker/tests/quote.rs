use axum::{
    Extension, Router,
    body::Body,
    http::{Request, header},
};
use baskrel_grouped_picker::{
    Choice, Group, Host, Product, Quote, Selection, SessionContext, router,
};
use std::sync::Arc;
use tower::ServiceExt;

struct QuoteHost;

impl Host for QuoteHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: "$10.00".into(),
            details: vec![],
            groups: vec![Group {
                id: "fruit".into(),
                label: "Fruit".into(),
                progress: String::new(),
                choices: vec![Choice {
                    id: "apple".into(),
                    label: "Apple".into(),
                    max: 2,
                    availability: String::new(),
                    groups: vec![Group {
                        id: "finish".into(),
                        label: "Finish".into(),
                        progress: String::new(),
                        choices: vec![Choice {
                            id: "spice".into(),
                            label: "Spice".into(),
                            max: 1,
                            availability: String::new(),
                            groups: vec![],
                        }],
                    }],
                }],
            }],
        })
    }

    fn quote(
        &self,
        session: &SessionContext,
        id: &str,
        _entry: Option<&str>,
        selections: &[Selection],
    ) -> Result<Quote, String> {
        assert_eq!(id, "box");
        assert_eq!(selections.len(), 1);
        assert_eq!(selections[0].path, ["fruit", "apple", "finish", "spice"]);
        assert_eq!(selections[0].quantity, 1);
        let mut product = self.product(session, id).unwrap();
        product.price = "$12.75".into();
        Ok(Quote {
            product,
            token: "test".into(),
            summary: vec!["Apple with Spice".into()],
        })
    }
}

#[tokio::test]
async fn re_quote_uses_nested_path_and_server_price_not_posted_amount() {
    let app = Router::new()
        .nest("/picker", router(Arc::new(QuoteHost)))
        .layer(Extension(SessionContext("test".into())));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/picker/box/quote")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(
                    "q.6672756974.6170706c65.66696e697368.7370696365=1&price=%240.01",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains("$12.75"), "{html}");
    assert!(html.contains("Reviewed selection"), "{html}");
    assert!(html.contains("Apple with Spice"), "{html}");
    assert!(!html.contains("$0.01"), "{html}");
}

struct RejectHost;

impl Host for RejectHost {
    fn product(&self, session: &SessionContext, id: &str) -> Option<Product> {
        QuoteHost.product(session, id)
    }

    fn quote(
        &self,
        _session: &SessionContext,
        _id: &str,
        _entry: Option<&str>,
        _selections: &[Selection],
    ) -> Result<Quote, String> {
        Err("Unavailable <now>".into())
    }
}

#[tokio::test]
async fn rejected_quote_returns_an_escaped_error_and_retryable_form() {
    let app = Router::new()
        .nest("/picker", router(Arc::new(RejectHost)))
        .layer(Extension(SessionContext("test".into())));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/picker/box/quote")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from("q.6672756974.6170706c65=2"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 422);
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains("Unavailable &lt;now&gt;"), "{html}");
    assert!(html.contains("value=\"2\""), "{html}");
    assert!(html.contains("<form"), "{html}");
}

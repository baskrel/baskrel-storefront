use axum::{Extension, Router, body::Body, http::Request};
use baskrel_grouped_picker::{Host, Product, Quote, Selection, SessionContext, router};
use std::sync::Arc;
use tower::ServiceExt;

struct SessionHost;

impl Host for SessionHost {
    fn product(&self, session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: format!("basket {}", session.0),
            details: vec![],
            groups: vec![],
        })
    }

    fn quote(
        &self,
        session: &SessionContext,
        id: &str,
        _entry: Option<&str>,
        _selections: &[Selection],
    ) -> Result<Quote, String> {
        Ok(Quote {
            product: self.product(session, id).ok_or("Not found")?,
            token: "test".into(),
            summary: vec![],
        })
    }
}

#[tokio::test]
async fn product_and_quote_use_the_trusted_session_and_require_one() {
    let host = Arc::new(SessionHost);
    for session in ["alice", "bob"] {
        for (method, uri) in [("GET", "/picker/box"), ("POST", "/picker/box/quote")] {
            let app = Router::new()
                .nest("/picker", router(host.clone()))
                .layer(Extension(SessionContext(session.into())));
            let response = app
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            let body = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            assert!(
                std::str::from_utf8(&body)
                    .unwrap()
                    .contains(&format!("basket {session}"))
            );
        }
    }
    for (method, uri) in [("GET", "/picker/box"), ("POST", "/picker/box/quote")] {
        let app = Router::new().nest("/picker", router(host.clone()));
        let response = app
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
    }
}

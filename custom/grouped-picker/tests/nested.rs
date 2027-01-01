use axum::{Extension, Router, body::Body, http::Request};
use baskrel_grouped_picker::{Choice, Group, Host, Product, SessionContext, router};
use std::sync::Arc;
use tower::ServiceExt;

struct NestedHost;

impl Host for NestedHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: "$15.00".into(),
            details: vec![],
            groups: vec![Group {
                id: "fruit".into(),
                label: "Choose fruit".into(),
                progress: "Required: 0 of 1 selected".into(),
                choices: vec![Choice {
                    id: "apple".into(),
                    label: "Apple".into(),
                    max: 2,
                    availability: String::new(),
                    groups: vec![Group {
                        id: "finish".into(),
                        label: "Choose a finish".into(),
                        progress: "Optional: 0 of 1 selected".into(),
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
        _session: &SessionContext,
        _id: &str,
        _entry: Option<&str>,
        _selections: &[baskrel_grouped_picker::Selection],
    ) -> Result<baskrel_grouped_picker::Quote, String> {
        Err("Not configured".into())
    }
}

#[tokio::test]
async fn nested_choices_have_labelled_quantity_controls() {
    let app = Router::new()
        .nest("/picker", router(Arc::new(NestedHost)))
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
    assert!(html.contains("Choose fruit"), "{html}");
    assert!(html.contains("Choose a finish"), "{html}");
    assert!(html.contains("Required: 0 of 1 selected"), "{html}");
    assert!(html.contains("Optional: 0 of 1 selected"), "{html}");
    assert!(html.contains("Apple"), "{html}");
    assert!(html.contains("Spice"), "{html}");
    assert_eq!(html.matches("type=\"number\"").count(), 2, "{html}");
    assert!(html.contains("<label"), "{html}");
    assert!(html.contains("max=\"2\""), "{html}");
    assert!(html.contains("max=\"1\""), "{html}");
}

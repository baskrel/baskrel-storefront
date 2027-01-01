use axum::{Extension, Router, body::Body, http::Request};
use baskrel_grouped_picker::{
    Choice, Group, Host, Product, Quote, Selection, SessionContext, router,
};
use std::sync::Arc;
use tower::ServiceExt;

struct DetailsHost;
impl Host for DetailsHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: "$12.00".into(),
            details: vec![
                ("Base".into(), "$10.00".into()),
                ("Discount".into(), "-$1.00".into()),
                ("Tax".into(), "$3.00".into()),
            ],
            groups: vec![Group {
                id: "fruit".into(),
                label: "Fruit".into(),
                progress: "Required: 0 of 1 selected".into(),
                choices: vec![Choice {
                    id: "apple".into(),
                    label: "Apple".into(),
                    max: 0,
                    availability: "Sold <out>".into(),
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
        _selections: &[Selection],
    ) -> Result<Quote, String> {
        Err("Unavailable".into())
    }
}

#[tokio::test]
async fn host_progress_availability_and_price_breakdown_are_visible_and_escaped() {
    let app = Router::new()
        .nest("/picker", router(Arc::new(DetailsHost)))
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
    let html = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    let html = std::str::from_utf8(&html).unwrap();
    for expected in [
        "Required: 0 of 1 selected",
        "Sold &lt;out&gt;",
        "Base",
        "$10.00",
        "Discount",
        "-$1.00",
        "Tax",
        "$3.00",
    ] {
        assert!(html.contains(expected), "{expected}: {html}");
    }
    assert!(html.contains("disabled"), "{html}");
    assert!(
        html.contains("aria-describedby=\"choice-info-0\""),
        "{html}"
    );
}

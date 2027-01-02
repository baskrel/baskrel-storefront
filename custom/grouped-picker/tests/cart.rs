use axum::{Extension, Router, body::Body, http::Request};
use baskrel_grouped_picker::{CartResult, Host, Product, Quote, Selection, SessionContext, router};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

#[derive(Default)]
struct CartHost {
    entries: Mutex<Vec<String>>,
}

impl Host for CartHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: "$12.00".into(),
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
            product: self.product(session, id).unwrap(),
            token: "review-1".into(),
            summary: vec![],
        })
    }

    fn commit(&self, session: &SessionContext, id: &str, token: &str) -> CartResult {
        if session.0 != "alice" || id != "box" || token != "review-1" {
            return CartResult::Conflict("Invalid review".into());
        }
        let mut entries = self.entries.lock().unwrap();
        if entries.is_empty() {
            entries.push("entry-1".into());
        }
        CartResult::Applied {
            entry: "entry-1".into(),
            summary: "Box $12.00".into(),
        }
    }

    fn cart(&self, session: &SessionContext) -> Option<Vec<baskrel_grouped_picker::CartEntry>> {
        Some(if session.0 == "alice" {
            self.entries
                .lock()
                .unwrap()
                .iter()
                .map(|id| baskrel_grouped_picker::CartEntry {
                    product: "box".into(),
                    entry: id.clone(),
                    summary: "Box $12.00".into(),
                })
                .collect()
        } else {
            vec![]
        })
    }
}

async fn post(app: Router, path: &str, body: &str) -> (u16, String) {
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn shopper_can_add_a_reviewed_quote_and_retry_without_a_duplicate() {
    let host = Arc::new(CartHost::default());
    let app = Router::new()
        .nest("/picker", router(host.clone()))
        .layer(Extension(SessionContext("alice".into())));
    let (status, review) = post(app.clone(), "/picker/box/quote", "").await;
    assert_eq!(status, 200);
    assert!(
        review.contains("name=\"token\" value=\"review-1\""),
        "{review}"
    );
    assert!(review.contains("$12.00"), "{review}");
    let (status, result) = post(app.clone(), "/picker/box/add", "token=review-1").await;
    assert_eq!(status, 200);
    assert!(result.contains("Box $12.00"), "{result}");
    let (status, result) = post(app, "/picker/box/add", "token=review-1").await;
    assert_eq!(status, 200);
    assert!(result.contains("Box $12.00"), "{result}");
    let app = Router::new()
        .nest("/picker", router(host.clone()))
        .layer(Extension(SessionContext("alice".into())));
    let response = app
        .oneshot(
            Request::builder()
                .uri("/picker/cart")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert_eq!(html.matches("Box $12.00").count(), 1, "{html}");
    assert!(html.contains("box/edit/entry-1"), "{html}");
    let wrong = Router::new()
        .nest("/picker", router(host.clone()))
        .layer(Extension(SessionContext("alice".into())));
    assert_eq!(
        post(wrong, "/picker/other/add", "token=review-1").await.0,
        409
    );
    let bob = Router::new()
        .nest("/picker", router(host))
        .layer(Extension(SessionContext("bob".into())));
    let response = bob
        .oneshot(
            Request::builder()
                .uri("/picker/cart")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    assert!(!std::str::from_utf8(&body).unwrap().contains("Box $12.00"));
}

struct EditHost {
    entries: Mutex<Vec<String>>,
}

impl Host for EditHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: "$12.00".into(),
            details: vec![],
            groups: vec![],
        })
    }

    fn edit(
        &self,
        session: &SessionContext,
        id: &str,
        entry: &str,
    ) -> Option<baskrel_grouped_picker::Edit> {
        if session.0 != "alice" || id != "box" || entry != "entry-1" {
            return None;
        }
        Some(baskrel_grouped_picker::Edit {
            product: self.product(session, id)?,
            selections: vec![],
        })
    }

    fn quote(
        &self,
        session: &SessionContext,
        id: &str,
        entry: Option<&str>,
        _selections: &[Selection],
    ) -> Result<Quote, String> {
        if session.0 != "alice" || entry != Some("entry-1") {
            return Err("Not found".into());
        }
        Ok(Quote {
            product: self.product(session, id).unwrap(),
            token: "review-edit-1".into(),
            summary: vec![],
        })
    }

    fn commit(&self, session: &SessionContext, id: &str, token: &str) -> CartResult {
        if session.0 != "alice" || id != "box" || token != "review-edit-1" {
            return CartResult::Conflict("Invalid review".into());
        }
        self.entries.lock().unwrap()[0] = "edited".into();
        CartResult::Applied {
            entry: "entry-1".into(),
            summary: "Edited Box".into(),
        }
    }

    fn cart(&self, session: &SessionContext) -> Option<Vec<baskrel_grouped_picker::CartEntry>> {
        Some(if session.0 == "alice" {
            self.entries
                .lock()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, text)| baskrel_grouped_picker::CartEntry {
                    product: "box".into(),
                    entry: format!("entry-{}", i + 1),
                    summary: text.clone(),
                })
                .collect()
        } else {
            vec![]
        })
    }
}

#[tokio::test]
async fn shopper_can_edit_one_entry_without_changing_another_or_exposing_it_to_another_session() {
    let host = Arc::new(EditHost {
        entries: Mutex::new(vec!["original".into(), "second".into()]),
    });
    let app = Router::new()
        .nest("/picker", router(host.clone()))
        .layer(Extension(SessionContext("alice".into())));
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/picker/box/edit/entry-1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let html = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    assert!(
        std::str::from_utf8(&html)
            .unwrap()
            .contains("name=\"entry\" value=\"entry-1\"")
    );
    let (status, review) = post(app.clone(), "/picker/box/quote", "entry=entry-1").await;
    assert_eq!(status, 200);
    assert!(review.contains("review-edit-1"), "{review}");
    let (status, result) = post(app, "/picker/box/add", "token=review-edit-1").await;
    assert_eq!(status, 200);
    assert!(result.contains("Edited Box"), "{result}");
    let cart = Router::new()
        .nest("/picker", router(host.clone()))
        .layer(Extension(SessionContext("alice".into())));
    let response = cart
        .oneshot(
            Request::builder()
                .uri("/picker/cart")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let html = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    let html = std::str::from_utf8(&html).unwrap();
    assert!(html.contains("edited"), "{html}");
    assert!(html.contains("second"), "{html}");
    assert!(!html.contains("original"), "{html}");
    let bob = Router::new()
        .nest("/picker", router(host))
        .layer(Extension(SessionContext("bob".into())));
    let response = bob
        .oneshot(
            Request::builder()
                .uri("/picker/box/edit/entry-1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

struct ChangedHost;

impl Host for ChangedHost {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| Product {
            name: "Box".into(),
            price: "$15.00".into(),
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
            product: self.product(session, id).unwrap(),
            token: "old".into(),
            summary: vec![],
        })
    }

    fn commit(&self, session: &SessionContext, id: &str, token: &str) -> CartResult {
        if session.0 != "alice" || id != "box" {
            return CartResult::Conflict("Invalid review".into());
        }
        match token {
            "old" => CartResult::Changed {
                previous: "$12.00".into(),
                review: Quote {
                    product: self.product(session, id).unwrap(),
                    token: "new".into(),
                    summary: vec![],
                },
                selections: vec![],
                entry: None,
            },
            "new" => CartResult::Applied {
                entry: "entry-1".into(),
                summary: "Box $15.00".into(),
            },
            _ => CartResult::Conflict("Invalid review".into()),
        }
    }
}

#[tokio::test]
async fn changed_terms_require_a_separate_acceptance_and_cannot_be_used_by_another_session() {
    let host = Arc::new(ChangedHost);
    let app = Router::new()
        .nest("/picker", router(host.clone()))
        .layer(Extension(SessionContext("alice".into())));
    let (status, changed) = post(app.clone(), "/picker/box/add", "token=old").await;
    assert_eq!(status, 409);
    assert!(changed.contains("$12.00"), "{changed}");
    assert!(changed.contains("$15.00"), "{changed}");
    assert!(
        changed.contains("name=\"token\" value=\"new\""),
        "{changed}"
    );
    let bob = Router::new()
        .nest("/picker", router(host))
        .layer(Extension(SessionContext("bob".into())));
    assert_eq!(post(bob, "/picker/box/add", "token=new").await.0, 409);
    let (status, result) = post(app, "/picker/box/add", "token=new").await;
    assert_eq!(status, 200);
    assert!(result.contains("Box $15.00"), "{result}");
}

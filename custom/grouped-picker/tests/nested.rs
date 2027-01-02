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

mod pairing {
    use axum::{Extension, Router, body::Body, http::Request};
    use baskrel_grouped_picker::{
        CartResult, Choice, Edit, Group, Host, Product, Quote, Selection, SessionContext, router,
    };
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    #[derive(Default)]
    struct PairHost {
        pending: Mutex<Vec<Selection>>,
        saved: Mutex<Vec<Vec<Selection>>>,
    }

    fn copy(rows: &[Selection]) -> Vec<Selection> {
        rows.iter()
            .map(|s| Selection {
                path: s.path.clone(),
                quantity: s.quantity,
            })
            .collect()
    }

    fn group(id: &str, choices: Vec<Choice>) -> Group {
        Group {
            id: id.into(),
            label: id.into(),
            progress: String::new(),
            choices,
        }
    }

    fn leaf(id: &str) -> Choice {
        Choice {
            id: id.into(),
            label: id.into(),
            max: 1,
            availability: String::new(),
            groups: vec![],
        }
    }

    impl Host for PairHost {
        fn product(&self, _: &SessionContext, _: &str) -> Option<Product> {
            let child = || Choice {
                max: 2,
                groups: vec![
                    group("2", vec![leaf("30"), leaf("40")]),
                    group("3", vec![leaf("50"), leaf("60")]),
                ],
                ..leaf("20")
            };
            Some(Product {
                name: "Pair".into(),
                price: String::new(),
                details: vec![],
                groups: vec![group(
                    "1",
                    vec![
                        child().into_occurrence("a", "Box 1"),
                        child().into_occurrence("b", "Box 2"),
                    ],
                )],
            })
        }

        fn quote(
            &self,
            s: &SessionContext,
            id: &str,
            entry: Option<&str>,
            rows: &[Selection],
        ) -> Result<Quote, String> {
            // This fixture accepts only the two recipes under test, in sequence.
            let (left, right, token) = match entry {
                None => ("50", "60", "first"),
                Some("line") => ("60", "50", "swap"),
                _ => return Err("Unknown line".into()),
            };
            let expected = [
                vec!["1", "a"],
                vec!["1", "a", "2", "30"],
                vec!["1", "a", "3", left],
                vec!["1", "b"],
                vec!["1", "b", "2", "40"],
                vec!["1", "b", "3", right],
            ];
            if rows.len() != expected.len()
                || !expected
                    .iter()
                    .all(|path| rows.iter().any(|r| r.quantity == 1 && r.path == *path))
            {
                return Err("Invalid placement".into());
            }
            *self.pending.lock().unwrap() = copy(rows);
            Ok(Quote {
                product: self.product(s, id).unwrap(),
                token: token.into(),
                summary: vec![format!("20(30,{left}) + 20(40,{right})")],
            })
        }

        fn commit(&self, s: &SessionContext, id: &str, token: &str) -> CartResult {
            let rows = copy(&self.pending.lock().unwrap());
            if token == "swap" {
                let mut review = self.quote(s, id, Some("line"), &rows).unwrap();
                review.token = "again".into();
                return CartResult::Changed {
                    previous: "old".into(),
                    review,
                    selections: rows,
                    entry: Some("line".into()),
                };
            }
            let mut versions = self.saved.lock().unwrap();
            match (token, versions.len()) {
                ("first", 0) | ("again", 1) => versions.push(rows),
                ("first", 1) | ("again", 2) => (), // exact retry
                _ => panic!("unexpected acceptance"),
            }
            CartResult::Applied {
                entry: "line".into(),
                summary: "Saved".into(),
            }
        }

        fn edit(&self, s: &SessionContext, id: &str, entry: &str) -> Option<Edit> {
            assert_eq!(entry, "line");
            Some(Edit {
                product: self.product(s, id)?,
                selections: copy(self.saved.lock().unwrap().last()?),
            })
        }
    }

    async fn page(app: &Router, path: &str, data: Option<&str>) -> (u16, String) {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(if data.is_some() { "POST" } else { "GET" })
                    .uri(path)
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(data.unwrap_or_default().to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        (
            response.status().as_u16(),
            String::from_utf8(
                axum::body::to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap(),
        )
    }

    #[tokio::test]
    async fn independent_nested_pairings() {
        let app =
            router(Arc::new(PairHost::default())).layer(Extension(SessionContext("test".into())));
        let (status, html) = page(&app, "/10", None).await;
        assert_eq!(status, 200);
        let names: Vec<_> = html
            .split("name=\"q.")
            .skip(1)
            .map(|part| part.split('"').next().unwrap())
            .collect();
        assert_eq!(
            names.len(),
            10,
            "two children with four options each: {names:?}"
        );
        assert!(html.contains("Box 1: 2") && html.contains("Box 2: 3"));
        let form = |selected: &[usize]| {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| format!("q.{n}={}", u8::from(selected.contains(&i))))
                .collect::<Vec<_>>()
                .join("&")
        };
        // Each five-field block is the child followed by 30, 40, 50, 60.
        let original = [0, 1, 3, 5, 7, 9];
        let swapped = [0, 1, 4, 5, 7, 8];
        let check = |html: &str, selected: &[usize]| {
            for (i, n) in names.iter().enumerate() {
                let value = u8::from(selected.contains(&i));
                assert!(html.contains(&format!(
                    r#"name="q.{n}" type="number" min="0" max="1" value="{value}""#
                )));
            }
        };
        for bad in [
            form(&original).replace("31.61", "31.63"),
            form(&original[3..]),
            form(&original[1..]),
            form(&original).replacen("=1", "=2", 1),
        ] {
            let (status, error) = page(&app, "/10/quote", Some(&bad)).await;
            assert_eq!(status, 422);
            assert!(error.contains("Invalid placement"));
        }
        for (selected, entry, summary, token) in [
            (original, "", "20(30,50) + 20(40,60)", "first"),
            (swapped, "&entry=line", "20(30,60) + 20(40,50)", "swap"),
        ] {
            let (status, review) = page(&app, "/10/quote", Some(&(form(&selected) + entry))).await;
            assert_eq!(status, 200);
            check(&review, &selected);
            assert!(review.contains(summary));
            assert!(review.contains(&format!(r#"name="token" value="{token}""#)));
            let accept = if token == "swap" {
                let (status, changed) = page(&app, "/10/add", Some("token=swap")).await;
                assert_eq!(status, 409);
                check(&changed, &selected);
                let (_, unchanged) = page(&app, "/10/edit/line", None).await;
                check(&unchanged, &original);
                assert!(changed.contains(summary));
                assert!(changed.contains(r#"name="token" value="again""#));
                "token=again"
            } else {
                "token=first"
            };
            for _ in 0..2 {
                assert_eq!(page(&app, "/10/add", Some(accept)).await.0, 200);
            }
            let (status, edit) = page(&app, "/10/edit/line", None).await;
            assert_eq!(status, 200);
            check(&edit, &selected);
            assert!(edit.contains(r#"name="entry" value="line""#));
        }
    }
}

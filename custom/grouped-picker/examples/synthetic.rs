//! Disposable loopback example. Never connect this in-memory host to real orders.
use axum::{
    Router,
    extract::{Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use baskrel_grouped_picker::{
    CartEntry, CartResult, Choice, Edit, Group, Host, Product, Quote, Selection, SessionContext,
    router,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Clone)]
struct Item {
    id: String,
    choice: String,
    price: u32,
}

#[derive(Clone)]
struct Review {
    session: String,
    choice: String,
    entry: Option<String>,
    price: u32,
    revision: u64,
    applied: Option<Item>,
    changed_token: Option<String>,
}

struct Data {
    sessions: HashSet<String>,
    carts: HashMap<String, Vec<Item>>,
    revisions: HashMap<String, u64>,
    reviews: HashMap<String, Review>,
    apple_available: bool,
    price: u32,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            sessions: HashSet::new(),
            carts: HashMap::new(),
            revisions: HashMap::new(),
            reviews: HashMap::new(),
            apple_available: true,
            price: 1200,
        }
    }
}

#[derive(Default)]
struct Sample {
    data: Mutex<Data>,
}

impl Data {
    fn available(&self, choice: &str) -> bool {
        choice == "pear" || (choice == "apple" && self.apple_available)
    }
}

fn projection(data: &Data, selected: bool) -> Product {
    let price = data.price;
    Product {
        name: "Sample box".into(),
        price: format!("Total: ${}.{:02}", price / 100, price % 100),
        details: vec![
            (
                "Base".into(),
                if price == 1200 { "$10.00" } else { "$13.00" }.into(),
            ),
            ("Discount".into(), "-$1.00".into()),
            ("Tax".into(), "$3.00".into()),
        ],
        groups: vec![Group {
            id: "fruit".into(),
            label: "Choose one fruit".into(),
            progress: if selected {
                "Required: 1 of 1 selected"
            } else {
                "Required: 0 of 1 selected"
            }
            .into(),
            choices: ["Apple", "Pear"]
                .into_iter()
                .map(|label| {
                    let id = label.to_lowercase();
                    let available = data.available(&id);
                    Choice {
                        id,
                        label: label.into(),
                        max: if available { 1 } else { 0 },
                        availability: if available {
                            "Available"
                        } else {
                            "Unavailable"
                        }
                        .into(),
                        groups: vec![],
                    }
                })
                .collect(),
        }],
    }
}

fn selection(choice: &str) -> Vec<Selection> {
    vec![Selection {
        path: vec!["fruit".into(), choice.into()],
        quantity: 1,
    }]
}

fn selection_summary(choice: &str) -> Vec<String> {
    vec![if choice == "apple" { "Apple" } else { "Pear" }.into()]
}

fn summary(item: &Item) -> String {
    let label = if item.choice == "apple" {
        "Apple"
    } else {
        "Pear"
    };
    format!("{label} — ${}.{:02}", item.price / 100, item.price % 100)
}

impl Host for Sample {
    fn product(&self, _session: &SessionContext, id: &str) -> Option<Product> {
        (id == "box").then(|| projection(&self.data.lock().unwrap(), false))
    }

    fn quote(
        &self,
        session: &SessionContext,
        id: &str,
        entry: Option<&str>,
        selections: &[Selection],
    ) -> Result<Quote, String> {
        if id != "box" || selections.len() != 1 || selections[0].quantity != 1 {
            return Err("Choose exactly one fruit.".into());
        }
        let path = &selections[0].path;
        let mut data = self.data.lock().unwrap();
        if path.len() != 2 || path[0] != "fruit" || !data.available(&path[1]) {
            return Err("That choice is unavailable.".into());
        }
        if let Some(entry) = entry
            && !data
                .carts
                .get(&session.0)
                .is_some_and(|cart| cart.iter().any(|item| item.id == entry))
        {
            return Err("Entry not found.".into());
        }
        let token = Uuid::new_v4().to_string();
        let revision = *data.revisions.get(&session.0).unwrap_or(&0);
        let price = data.price;
        data.reviews.insert(
            token.clone(),
            Review {
                session: session.0.clone(),
                choice: path[1].clone(),
                entry: entry.map(str::to_owned),
                price,
                revision,
                applied: None,
                changed_token: None,
            },
        );
        Ok(Quote {
            product: projection(&data, true),
            token,
            summary: selection_summary(&path[1]),
        })
    }

    fn cart(&self, session: &SessionContext) -> Option<Vec<CartEntry>> {
        let data = self.data.lock().unwrap();
        Some(
            data.carts
                .get(&session.0)
                .into_iter()
                .flatten()
                .map(|item| CartEntry {
                    product: "box".into(),
                    entry: item.id.clone(),
                    summary: summary(item),
                })
                .collect(),
        )
    }

    fn edit(&self, session: &SessionContext, id: &str, entry: &str) -> Option<Edit> {
        if id != "box" {
            return None;
        }
        let data = self.data.lock().unwrap();
        let item = data
            .carts
            .get(&session.0)?
            .iter()
            .find(|item| item.id == entry)?;
        Some(Edit {
            product: projection(&data, true),
            selections: selection(&item.choice),
        })
    }

    fn commit(&self, session: &SessionContext, id: &str, token: &str) -> CartResult {
        let mut data = self.data.lock().unwrap();
        let Some(review) = data.reviews.get(token).cloned() else {
            return CartResult::Conflict("Unknown review.".into());
        };
        if id != "box" || review.session != session.0 {
            return CartResult::Conflict("Review does not belong to this cart.".into());
        }
        if let Some(item) = &review.applied {
            return CartResult::Applied {
                entry: item.id.clone(),
                summary: summary(item),
            };
        }
        if !data.available(&review.choice) {
            return CartResult::Conflict(
                "That choice is unavailable. Review your choices again.".into(),
            );
        }
        if let Some(new_token) = &review.changed_token {
            let changed = data.reviews.get(new_token).unwrap();
            return CartResult::Changed {
                previous: format!("${}.{:02}", review.price / 100, review.price % 100),
                review: Quote {
                    product: projection(&data, true),
                    token: new_token.clone(),
                    summary: selection_summary(&changed.choice),
                },
                selections: selection(&changed.choice),
                entry: changed.entry.clone(),
            };
        }
        if *data.revisions.get(&session.0).unwrap_or(&0) != review.revision {
            return CartResult::Conflict("Cart changed; review your choices again.".into());
        }
        if data.price != review.price {
            let new_token = Uuid::new_v4().to_string();
            let mut changed = review.clone();
            changed.price = data.price;
            data.reviews.insert(new_token.clone(), changed.clone());
            data.reviews.get_mut(token).unwrap().changed_token = Some(new_token.clone());
            return CartResult::Changed {
                previous: format!("${}.{:02}", review.price / 100, review.price % 100),
                review: Quote {
                    product: projection(&data, true),
                    token: new_token,
                    summary: selection_summary(&changed.choice),
                },
                selections: selection(&changed.choice),
                entry: changed.entry,
            };
        }
        let item = Item {
            id: review
                .entry
                .clone()
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            choice: review.choice,
            price: review.price,
        };
        let cart = data.carts.entry(session.0.clone()).or_default();
        if review.entry.is_some() {
            let Some(existing) = cart.iter_mut().find(|existing| existing.id == item.id) else {
                return CartResult::Conflict("Entry no longer exists.".into());
            };
            *existing = item.clone();
        } else {
            cart.push(item.clone());
        }
        *data.revisions.entry(session.0.clone()).or_default() += 1;
        data.reviews.get_mut(token).unwrap().applied = Some(item.clone());
        CartResult::Applied {
            entry: item.id.clone(),
            summary: summary(&item),
        }
    }
}

#[derive(Clone)]
struct Web {
    sample: Arc<Sample>,
    authority: String,
}

async fn local_session(State(web): State<Web>, mut request: Request, next: Next) -> Response {
    let expected_origin = format!("http://{}", web.authority);
    if request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        != Some(web.authority.as_str())
        || (request.method() != Method::GET
            && request
                .headers()
                .get(header::ORIGIN)
                .and_then(|v| v.to_str().ok())
                != Some(expected_origin.as_str()))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let cookie = request
        .headers()
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value
                .split(';')
                .find_map(|part| part.trim().strip_prefix("sample_session="))
        });
    let (session, fresh) = {
        let mut data = web.sample.data.lock().unwrap();
        match cookie.filter(|value| data.sessions.contains(*value)) {
            Some(session) => (session.to_owned(), false),
            None => {
                let session = Uuid::new_v4().to_string();
                data.sessions.insert(session.clone());
                (session, true)
            }
        }
    };
    request
        .extensions_mut()
        .insert(SessionContext(session.clone()));
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if fresh {
        response.headers_mut().insert(
            header::SET_COOKIE,
            format!("sample_session={session}; HttpOnly; SameSite=Strict; Path=/")
                .parse()
                .unwrap(),
        );
    }
    response
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let sample = Arc::new(Sample::default());
    let web = Web {
        sample: sample.clone(),
        authority: address.to_string(),
    };
    let control = sample.clone();
    let availability = sample.clone();
    let app = Router::new()
        .route("/", get(|| async { Redirect::to("/picker/box") }))
        .route(
            "/control/price",
            post(move || {
                let sample = control.clone();
                async move {
                    sample.data.lock().unwrap().price = 1500;
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/control/availability",
            post(move || async move {
                availability.data.lock().unwrap().apple_available = false;
                StatusCode::OK
            }),
        )
        .nest("/picker", router(sample))
        .layer(middleware::from_fn_with_state(web, local_session));
    println!("Open http://{address}");
    axum::serve(listener, app).await.unwrap();
}

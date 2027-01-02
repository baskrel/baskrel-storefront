use super::*;
use baskrel_orders_postgres::{BuyerQuery, BuyerSession, OrderStatus, list_buyer_orders};
use minijinja::context;
use sqlx::Connection;

pub(crate) struct Continuation {
    token: Uuid,
    cursor: baskrel_orders_postgres::BuyerCursor,
    filters: Filters,
}

#[derive(Default, Deserialize, serde::Serialize, Clone, PartialEq)]
#[serde(default)]
pub(super) struct Filters {
    pub(super) after: Option<Uuid>,
    pub(super) q: String,
    pub(super) channel: String,
    pub(super) status: String,
    pub(super) from: String,
    pub(super) to: String,
}

fn midnight(raw: &str) -> Option<i64> {
    let date = raw.parse::<chrono::NaiveDate>().ok()?;
    Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

impl Filters {
    pub(super) fn query(&self) -> Option<BuyerQuery> {
        let search = self.q.trim();
        if search.len() > 256 || search.chars().any(char::is_control) {
            return None;
        }
        let from = if self.from.is_empty() {
            0
        } else {
            midnight(&self.from)?
        };
        let to = if self.to.is_empty() {
            None
        } else {
            Some(midnight(&self.to)? + 86_400_000)
        };
        if from < 0 || to.is_some_and(|end| end <= from) {
            return None;
        }
        Some(BuyerQuery {
            search: (!search.is_empty()).then(|| search.to_owned()),
            channel: match self.channel.as_str() {
                "" => None,
                "online" | "counter" => Some(self.channel.clone()),
                _ => return None,
            },
            status: match self.status.as_str() {
                "" => None,
                "open" => Some(OrderStatus::Open),
                "completed" => Some(OrderStatus::Completed),
                "cancelled" => Some(OrderStatus::Cancelled),
                _ => return None,
            },
            accepted_from_ms: Some(from),
            accepted_to_ms: to,
            limit: 5,
        })
    }
}

pub(super) async fn overview(State(state): State<Shared>, headers: HeaderMap) -> Response {
    account(&state, &headers, None)
}

pub(super) async fn orders(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Response {
    account(&state, &headers, Some(filters))
}

fn account(state: &Shared, headers: &HeaderMap, mut filters: Option<Filters>) -> Response {
    let orders = filters.is_some();
    let mut store = state.lock().unwrap();
    if orders && store.database.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let id = current(headers, &store).unwrap_or_else(|_| Uuid::new_v4());
    let buyer = store.browsers.get(&id).and_then(|s| s.buyer);
    if orders && buyer.is_none() {
        return Redirect::to("/account").into_response();
    }
    let email = buyer.and_then(|b| store.accounts.as_ref()?.email(b));
    let mut items = Vec::new();
    let mut next = None;
    let mut companies = Vec::new();
    if let (Some(db), Some(buyer)) = (&store.database, buyer) {
        match choices(db, buyer) {
            Ok(choices) => companies = choices.into_iter().map(|c| c.id).collect(),
            Err(code) => return code.into_response(),
        }
        let mut after = None;
        if let Some(f) = &mut filters
            && let Some(token) = f.after.take()
        {
            let Some(saved) = store.browsers[&id]
                .continuation
                .as_ref()
                .filter(|c| c.token == token && *f == Filters::default())
            else {
                return Redirect::to("/account/orders").into_response();
            };
            *f = saved.filters.clone();
            after = Some(&saved.cursor);
        }
        let session = BuyerSession {
            store: db.core_store_id(),
            account: buyer.account,
            revision: buyer.revision,
        };
        let query = match &filters {
            Some(filters) => match filters.query() {
                Some(query) => query,
                None => {
                    return (StatusCode::BAD_REQUEST, "Check the filters and date range.")
                        .into_response();
                }
            },
            None => BuyerQuery {
                status: Some(OrderStatus::Open),
                limit: 5,
                ..Default::default()
            },
        };
        let session = store.browsers[&id].context(session);
        let result = crate::database::run_sql(|| async {
            let mut conn = db.connect().await.map_err(|e| e.to_string())?;
            let mut tx = conn.begin().await.map_err(|e| e.to_string())?;
            let page = list_buyer_orders(&mut tx, session, &query, after)
                .await
                .map_err(|e| format!("{e:?}"))?;
            tx.commit().await.map_err(|e| e.to_string())?;
            Ok(page)
        });
        let Ok(page) = result else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        // Keep one outstanding continuation per browser, never a client-supplied cursor.
        if let Some(filters) = &filters {
            let continuation = page.next_cursor.map(|cursor| Continuation {
                token: Uuid::new_v4(),
                cursor,
                filters: filters.clone(),
            });
            next = continuation.as_ref().map(|c| c.token);
            store.browsers.get_mut(&id).unwrap().continuation = continuation;
        }
        for row in page.items {
            let date = chrono::DateTime::from_timestamp_millis(row.accepted_ms)
                .map(|t| t.date_naive().to_string());
            items.push(context! {
                id => row.order_id,
                number => row.order_number.unwrap_or_else(||row.order_id.to_string()),
                date,
                channel => row.channel,
                status => format!("{:?}",row.status),
                total => row.gross_minor,
                currency => row.currency,
            });
        }
    }
    let connections = match (
        store.accounts.as_ref().and_then(|a| a.assistants.as_ref()),
        store.database.as_ref(),
        buyer,
    ) {
        (Some(client), Some(db), Some(buyer)) if !orders => match client.active(db, buyer) {
            Ok(rows) => Some(rows),
            Err(code) => return code.into_response(),
        },
        _ => None,
    };
    let history = store.database.is_some();
    let reviewer = store
        .browsers
        .get(&id)
        .and_then(|s| s.company)
        .is_some_and(|c| c.reviewer);
    let counter = store
        .accounts
        .as_ref()
        .is_some_and(Accounts::counter_enabled);
    render(
        &mut store,
        id,
        Page::Account(
            context! {email,counter,connections,history,orders,filters,items,next,companies,reviewer},
        ),
    )
}

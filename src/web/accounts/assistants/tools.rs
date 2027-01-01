use super::*;
use crate::database::Cad;
use baskrel_orders_postgres::{BuyerOrder, PurchaseRef};

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Tool {
    Discover {},
    List {},
    Search {
        q: String,
        #[serde(default)]
        channel: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        from: String,
        #[serde(default)]
        to: String,
    },
    Status {
        id: i64,
    },
    Detail {
        id: i64,
    },
}

fn summary(order: BuyerOrder) -> Value {
    context! {
        id => order.order_id, number => order.order_number, accepted_ms => order.accepted_ms,
        channel => order.channel, lifecycle => format!("{:?}",order.status),
        currency => order.currency, total => order.gross_minor, balance => order.balance_minor,
    }
}

pub(super) async fn read(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(tool): Json<Tool>,
) -> Result<Json<Value>, StatusCode> {
    let store = state.lock().unwrap();
    let client = store
        .accounts
        .as_ref()
        .and_then(|a| a.assistants.as_ref())
        .ok_or(OFF)?;
    let db = store.database.as_ref().ok_or(OFF)?;
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or(DENIED)?;
    let history = DelegatedHistory::new(db.core_store_id(), &client.server, token);
    let result = run_sql(|| async {
        let mut conn = db.connect().await.map_err(unavailable)?;
        let mut tx = conn.begin().await.map_err(unavailable)?;
        let result = match tool {
            Tool::Discover {} => {
                history.discover(&mut tx).await.map_err(unavailable)?;
                Some(context! { available => true })
            }
            Tool::List {} | Tool::Search { .. } => {
                let mut query = match tool {
                    Tool::Search {
                        q,
                        channel,
                        status,
                        from,
                        to,
                    } => history::Filters {
                        q,
                        channel,
                        status,
                        from,
                        to,
                        ..Default::default()
                    }
                    .query()
                    .ok_or_else(|| unavailable(()))?,
                    _ => BuyerQuery::default(),
                };
                query.limit = 50;
                let page = history
                    .list(&mut tx, &query, None)
                    .await
                    .map_err(unavailable)?;
                let orders = page.items.into_iter().map(summary).collect::<Vec<_>>();
                Some(context! {total => page.total, orders})
            }
            Tool::Status { id } => history
                .status(&mut tx, PurchaseRef::Id(id))
                .await
                .map_err(unavailable)?
                .map(status),
            Tool::Detail { id } => history
                .detail(&mut tx, PurchaseRef::Id(id), Cad)
                .await
                .map_err(unavailable)?
                .map(purchase::receipt),
        };
        tx.commit().await.map_err(unavailable)?;
        Ok(result)
    })
    .map_err(|_| DENIED)?;
    result.map(Json).ok_or(OFF)
}

fn status(s: baskrel_orders_postgres::BuyerStatus) -> Value {
    let parcels = s.parcels.into_iter().map(|p| {
        context! {shipped_ms => p.shipped_ms, carrier => p.carrier, tracking => p.tracking_number}
    }).collect::<Vec<_>>();
    context! {
        order => summary(s.order), paid => s.captured_minor, refunded => s.refunded_minor,
        pending_capture => s.pending_capture, pending_refund => s.pending_refund,
        parcels, notes => s.notes,
    }
}

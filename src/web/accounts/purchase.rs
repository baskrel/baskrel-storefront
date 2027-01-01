use super::*;
use crate::database::{Cad, run_sql};
use baskrel_orders_postgres::{
    BuyerDetail, BuyerItem, BuyerQuote, BuyerSession, PurchaseRef, buyer_detail,
};
use minijinja::{Value, context};
use sqlx::Connection;

pub(super) async fn show(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(order): Path<i64>,
) -> Result<Response, StatusCode> {
    let mut store = state.lock().unwrap();
    let missing = StatusCode::NOT_FOUND;
    let id = current(&headers, &store).map_err(|_| missing)?;
    let buyer = store.browsers[&id].buyer.ok_or(missing)?;
    let db = store.database.as_ref().ok_or(missing)?;
    let session = BuyerSession {
        store: db.core_store_id(),
        account: buyer.account,
        revision: buyer.revision,
    };
    let session = store.browsers[&id].context(session);
    let detail = run_sql(|| async {
        let mut conn = db.connect().await.map_err(|e| e.to_string())?;
        let mut tx = conn.begin().await.map_err(|e| e.to_string())?;
        let result = buyer_detail(&mut tx, session, PurchaseRef::Id(order), Cad).await;
        let purchase = match result {
            Err(baskrel_orders_postgres::Error::Unauthorized) => None,
            other => other.map_err(|e| format!("{e:?}"))?,
        };
        tx.commit().await.map_err(|e| e.to_string())?;
        Ok(purchase)
    })
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .ok_or(missing)?;
    Ok(render(&mut store, id, Page::Purchase(receipt(detail))))
}

fn units(n: i64) -> String {
    if n % 1000 == 0 {
        return (n / 1000).to_string();
    }
    format!("{}.{:03}", n / 1000, n % 1000)
        .trim_end_matches('0')
        .to_string()
}

fn quote(q: &BuyerQuote<Cad>) -> Value {
    let lines = q
        .lines
        .iter()
        .map(|line| {
            let (name, quantity, price) = match line.item {
                BuyerItem::Merchandise {
                    unit_price,
                    quantity,
                } => (
                    line.label.as_ref().map_or("Item", |l| l.name.as_str()),
                    Some(units(quantity.thousandths)),
                    unit_price.minor,
                ),
                BuyerItem::Shipping(value) => ("Delivery", None, value.minor),
                BuyerItem::Fee(value) => ("Fee", None, value.minor),
            };
            context! {
                id => line.id, name, quantity, price,
                variant => line.label.as_ref().and_then(|l| l.variant.as_ref()),
                choices => &line.choices, discount => line.discount.minor,
                tax => line.assessment.tax.minor, gross => line.assessment.gross.minor,
            }
        })
        .collect::<Vec<_>>();
    context! {
        lines, coupon => q.fixed_coupon.map(|m| m.minor), discount => q.totals.discount.minor,
        merchandise => q.totals.merchandise.minor, delivery => q.totals.shipping.minor,
        fees => q.totals.fees.minor, tax => q.totals.tax.minor, gross => q.totals.gross.minor,
    }
}

fn timestamp(ms: i64) -> Option<String> {
    chrono::DateTime::from_timestamp_millis(ms).map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
}

pub(super) fn receipt(detail: BuyerDetail<Cad>) -> Value {
    use baskrel_orders_postgres::BuyerChange::*;
    let status = detail.status;
    let order = status.order;
    let mut events = Vec::new();
    for revision in detail.changes {
        let (title, amount, addition) = match revision.change {
            Added(q) => ("Added", None, Some(quote(&q))),
            Substituted(q) => ("Substituted", None, Some(quote(&q))),
            Reduced => ("Quantity reduced", None, None),
            ChargeCredited => ("Charge credited", None, None),
            Returned => ("Returned", None, None),
            Completed => ("Completed", None, None),
            Cancelled => ("Cancelled", None, None),
            CaptureRequested(m) => ("Payment requested", Some(m.minor), None),
            RefundRequested(m) => ("Refund requested", Some(m.minor), None),
            CaptureDeclined => ("Payment declined", None, None),
            RefundDeclined => ("Refund declined", None, None),
            Paid(m) => ("Paid", Some(m.minor), None),
            Refunded(m) => ("Refunded", Some(m.minor), None),
        };
        let credits = revision
            .credits
            .iter()
            .map(|c| {
                context! {
                    line => c.line_id, quantity => c.quantity.map(|q| units(q.thousandths)),
                    gross => c.amount.gross.minor, tax => c.amount.tax.minor
                }
            })
            .collect::<Vec<_>>();
        events.push((
            revision.at_ms,
            context! {
                title, amount, addition, credits, total => revision.totals.gross.minor,
                tax => revision.totals.tax.minor,
            },
        ));
    }
    for parcel in &status.parcels {
        let items = parcel
            .items
            .iter()
            .map(|(id, q)| (*id, units(q.thousandths)))
            .collect::<Vec<_>>();
        events.push((parcel.shipped_ms, context! {
            title => "Shipped", carrier => &parcel.carrier, tracking => &parcel.tracking_number, items
        }));
    }
    for (ms, message) in status.notes {
        events.push((ms, context! {title => "Store note", message}));
    }
    // Keep committed revision order for changes recorded in the same millisecond.
    events.sort_by_key(|(ms, _)| *ms);
    let events = events
        .into_iter()
        .map(|(ms, data)| {
            context! {
                time => timestamp(ms), ..data
            }
        })
        .collect::<Vec<_>>();
    context! {
        events,
        number => order.order_number.unwrap_or_else(|| order.order_id.to_string()),
        lifecycle => format!("{:?}", order.status), original => quote(&detail.original),
        accepted => timestamp(order.accepted_ms), total => order.gross_minor, tax => order.tax_minor,
        paid => status.captured_minor, refunded => status.refunded_minor,
        pending_capture => status.pending_capture, pending_refund => status.pending_refund,
        refund_due => order.balance_minor < 0, balance => order.balance_minor.abs(),
        shipments => status.parcels.len(),
    }
}

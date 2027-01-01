use super::Database;
use crate::shop::Quote;
use baskrel_cart::{Kind, Line, Promotion};
use baskrel_orders::{Order, Stamp};
use baskrel_orders_postgres::guest::{Delivery, Guest, Lifetime};
use baskrel_orders_postgres::{Currency, LineChoices, OrderMeta, PurchaseLabel};
use baskrel_tax::{RoundAt, Treatment};
use baskrel_values::{Money, Quantity};
use sqlx::Connection;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cad;

impl Currency for Cad {
    fn code(self) -> &'static str {
        "CAD"
    }
}

impl Database {
    pub(crate) async fn accept(
        &self,
        number: u64,
        pickup: &str,
        quote: &Quote,
        buyer: Option<baskrel_orders_postgres::BuyerSession>,
        guest: Option<(baskrel_values::ContactDetails, Option<Lifetime>)>,
        company: Option<baskrel_companies::Purchase>,
    ) -> Result<Option<Delivery>, String> {
        let id = i64::try_from(number).map_err(|_| "Invalid order number")?;
        let mut lines = Vec::new();
        let mut choices = LineChoices::new();
        let mut labels = Vec::new();
        for (index, line) in quote.lines.iter().enumerate() {
            let line_id = index as u64 + 1;
            let qty = i64::from(line.quantity);
            if qty == 0 || line.subtotal_cents % qty != 0 {
                return Err("Invalid pickup quantity or price".into());
            }
            lines.push(Line {
                id: line_id,
                kind: Kind::Product {
                    unit_price: Money::from_minor(line.subtotal_cents / qty, Cad).per(1_i64),
                    quantity: Quantity::from_thousandths(qty * 1000, 1),
                    eligible: false,
                },
                treatment: Treatment::Exempt,
            });
            choices.insert(line_id, None);
            labels.push(PurchaseLabel {
                line_id,
                name: line.name.clone(),
                variant: None,
            });
        }
        let terms = baskrel_cart::quote(&lines, Promotion::None, RoundAt::Line)
            .map_err(|_| "Invalid pickup terms")?;
        if terms.totals.gross.minor != quote.total_cents {
            return Err("Pickup total changed".into());
        }
        let stamp = Stamp {
            actor: 1, // Storefront, not a customer identity
            at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_millis() as i64,
        };
        let order = Order::new(terms, stamp).map_err(|_| "Invalid order")?;
        let meta = OrderMeta {
            order_number: Some(number.to_string()),
            channel: Some("online".into()),
            ..OrderMeta::for_store(self.core_store_id())
        };
        let mut conn = self.connect().await.map_err(|e| e.to_string())?;
        let mut tx = conn.begin().await.map_err(|e| e.to_string())?;
        let created = match buyer {
            Some(session) => {
                if let Some(reviewed) = company {
                    let account = baskrel_customer_accounts_postgres::verify_session_revision(
                        &mut tx,
                        session.store,
                        session.account,
                        session.revision,
                    )
                    .await
                    .map_err(|_| "Account changed")?;
                    let baskrel_companies::Choice::Company(id) = reviewed.scope().choice else {
                        return Err("Select a company".into());
                    };
                    let current = baskrel_companies_postgres::current_purchase(
                        &mut tx,
                        baskrel_companies::Buyer {
                            store: session.store,
                            person: account.customer_id,
                        },
                        id,
                    )
                    .await
                    .map_err(|_| "Company unavailable")?;
                    if !self.companies || current != reviewed {
                        return Err("Company terms changed".into());
                    }
                }
                baskrel_orders_postgres::accept_for_buyer(
                    &mut tx, id, &meta, &order, &choices, &labels, session, company,
                )
                .await
            }
            None => {
                baskrel_orders_postgres::accept_described(
                    &mut tx, id, &meta, &order, &choices, &labels,
                )
                .await
            }
        }
        .map_err(|e| format!("Order acceptance: {e:?}"))?;
        if !created {
            return Err("Order number already used".into());
        }
        let mut delivery = None;
        if let Some((contact, lifetime)) = guest {
            let snapshot = baskrel_orders_postgres::OrderContact {
                contact,
                billing: None,
                shipping: None,
            };
            baskrel_orders_postgres::save_order_contact(
                &mut tx,
                id,
                1,
                &snapshot,
                stamp.actor,
                stamp.at_ms,
            )
            .await
            .map_err(|_| "Guest contact could not be saved")?;
            if let Some(lifetime) = lifetime {
                delivery = Guest {
                    store: meta.store_id,
                    id,
                }
                .issue(&mut tx, lifetime, || stamp.at_ms)
                .await
                .map_err(|_| "Tracking unavailable")?;
                if delivery.is_none() {
                    return Err("Tracking unavailable".into());
                }
            }
        }
        // The journal remains the sole stock projection, including legacy rows.
        sqlx::query(
            "INSERT INTO pickup_orders (store_id,catalogue,number,pickup,receipt)
                     VALUES ($1::text::uuid,$2,$3,$4,$5::text::jsonb)",
        )
        .bind(self.store_id.to_string())
        .bind(&self.catalogue)
        .bind(id)
        .bind(pickup)
        .bind(serde_json::to_string(quote).map_err(|e| e.to_string())?)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        tx.commit().await.map_err(|e| e.to_string())?;
        Ok(delivery)
    }
}

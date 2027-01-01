use super::*;
use baskrel_companies::{Choice, Purchase, Standing};
use baskrel_companies_postgres as companies;
use sqlx::Connection;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Selection {
    pub id: u64,
    pub member: u64,
    pub reviewer: bool,
    pub purchase: Option<Purchase>,
}

pub(crate) fn choices(db: &Database, buyer: Buyer) -> Result<Vec<Selection>, StatusCode> {
    if !db.companies {
        return Ok(Vec::new());
    }
    crate::database::run_sql(|| async {
        let mut conn = db.connect().await.map_err(|e| e.to_string())?;
        let mut tx = conn.begin().await.map_err(|e| e.to_string())?;
        let store = db.core_store_id();
        let account = baskrel_customer_accounts_postgres::verify_session_revision(
            &mut tx,
            store,
            buyer.account,
            buyer.revision,
        )
        .await
        .map_err(|e| e.to_string())?;
        let person = account.customer_id;
        let memberships = companies::list_memberships_for_buyer(&mut tx, store, person)
            .await
            .map_err(|e| e.to_string())?;
        let mut choices = Vec::new();
        for membership in memberships {
            let id = membership.company_id;
            let Some(snapshot) = companies::lock_company_snapshot(&mut tx, store, id)
                .await
                .map_err(|e| e.to_string())?
            else {
                continue;
            };
            let now = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            if snapshot.company.company.standing != Standing::Active {
                continue;
            }
            let Some(active) = snapshot.memberships.iter().find(|m| {
                m.membership_id == membership.membership_id
                    && m.buyer_person == person
                    && companies::membership_active(m, now)
            }) else {
                continue;
            };
            let purchase = snapshot
                .with_directory(now, |d| {
                    d.purchase(
                        baskrel_companies::Buyer { store, person },
                        Choice::Company(id),
                    )
                })
                .ok();
            choices.push(Selection {
                id,
                member: membership.membership_id,
                reviewer: active
                    .permissions
                    .contains(&baskrel_companies::Permission::ViewCompanyOrders),
                purchase,
            });
        }
        tx.commit().await.map_err(|e| e.to_string())?;
        Ok(choices)
    })
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

#[derive(Deserialize)]
pub(super) struct Switch {
    company: u64,
    revision: Uuid,
}

pub(super) async fn switch(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Switch>,
) -> Result<Redirect, StatusCode> {
    let mut store = state.lock().unwrap();
    let db = store
        .database
        .as_ref()
        .filter(|db| db.companies)
        .ok_or(StatusCode::NOT_FOUND)?;
    let id = current(&headers, &store).map_err(|_| StatusCode::FORBIDDEN)?;
    let browser = &store.browsers[&id];
    let buyer = browser.buyer.ok_or(StatusCode::FORBIDDEN)?;
    if browser.revision != form.revision {
        return Err(StatusCode::CONFLICT);
    }
    let selected = if form.company == 0 {
        None
    } else {
        Some(
            choices(db, buyer)?
                .into_iter()
                .find(|c| c.id == form.company)
                .ok_or(StatusCode::FORBIDDEN)?,
        )
    };
    store.browsers.get_mut(&id).unwrap().select(selected);
    Ok(Redirect::to("/account"))
}

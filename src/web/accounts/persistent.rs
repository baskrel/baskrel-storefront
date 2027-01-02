//! One private cluster per local shop. Never infer an existing customer from email.
use super::*;
use crate::database::run_sql;
use baskrel_customer_accounts_postgres as core;
use sqlx::Connection;
use std::time::{SystemTime, UNIX_EPOCH};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> Result<i64, String> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(err)?
        .as_millis() as i64)
}
impl From<core::CustomerAccount> for Buyer {
    fn from(a: core::CustomerAccount) -> Self {
        Self {
            account: a.account_id,
            customer: a.customer_id,
            revision: a.revision,
        }
    }
}

impl Accounts {
    pub(crate) fn persistent(mut self, db: Arc<Database>) -> Result<Self, String> {
        let store = db.core_store_id();
        let keys = run_sql(|| async {
            let mut conn = db.connect().await.map_err(err)?;
            let mut tx = conn.begin().await.map_err(err)?;
            let first: bool =
                sqlx::query_scalar("SELECT to_regclass('public.local_logins') IS NULL")
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(err)?;
            if first {
                sqlx::query("CREATE TABLE local_logins(email text PRIMARY KEY, account bigint UNIQUE NOT NULL, passkeys text NOT NULL DEFAULT '[]')").execute(&mut *tx).await.map_err(err)?;
                core::upsert_tier_def(
                    &mut tx,
                    store,
                    core::TierDefInput {
                        tier_key: "local".into(),
                        active: true,
                        approval_required: false,
                    },
                    None,
                    1,
                    now()?,
                )
                .await
                .map_err(err)?;
            }
            let rows: Vec<(i64, String)> =
                sqlx::query_as("SELECT account,passkeys FROM local_logins")
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(err)?;
            tx.commit().await.map_err(err)?;
            Ok(rows)
        })?;
        for (account, keys) in keys {
            self.keys
                .registered
                .insert(account as u64, serde_json::from_str(&keys).map_err(err)?);
        }
        self.database = Some(db.clone());
        self.standing = Box::new(move |buyer| {
            run_sql(|| async {
                let mut conn = db.connect().await.map_err(err)?;
                let mut tx = conn.begin().await.map_err(err)?;
                let current =
                    core::verify_session_revision(&mut tx, store, buyer.account, buyer.revision)
                        .await
                        .map_err(err)?;
                tx.commit().await.map_err(err)?;
                Ok(Buyer::from(current) == buyer)
            })
            .unwrap_or(false)
        });
        Ok(self)
    }

    pub(super) fn refresh(&mut self, email: &str) -> Result<(), StatusCode> {
        let Some(db) = &self.database else {
            return Ok(());
        };
        let found = run_sql(|| async {
            let mut conn = db.connect().await.map_err(err)?;
            let mut tx = conn.begin().await.map_err(err)?;
            let row: Option<i64> =
                sqlx::query_scalar("SELECT account FROM local_logins WHERE email=$1")
                    .bind(email)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(err)?;
            let Some(account) = row else { return Ok(None) };
            let current = core::load_account(&mut tx, db.core_store_id(), account as u64)
                .await
                .map_err(err)?
                .ok_or("Missing account")?;
            tx.commit().await.map_err(err)?;
            Ok(Some(Buyer::from(current)))
        })
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if let Some(buyer) = found {
            self.users.insert(email.to_owned(), buyer);
        }
        Ok(())
    }
}

pub(super) fn verify(
    db: &Database,
    challenge: &Challenge,
    login: &str,
    counter: Option<u64>,
) -> Result<Buyer, String> {
    run_sql(|| async {
        let mut conn = db.connect().await.map_err(err)?;
        let mut tx = conn.begin().await.map_err(err)?;
        let store = db.core_store_id();
        let mut account = if let Some(buyer) = challenge.expected {
            core::verify_session_revision(&mut tx, store, buyer.account, buyer.revision)
                .await
                .map_err(err)?
        } else {
            let input = core::RegistrationInput {
                account_id: new_id(),
                customer_id: counter.unwrap_or_else(new_id),
                request_key: Uuid::new_v4().to_string(),
                tier_key: "local".into(),
                profile: Default::default(),
            };
            let created = if let Some(customer) = counter {
                sqlx::query("SELECT FROM baskrel_customer_accounts.counter_directory WHERE store=$1 AND customer_id=$2 AND contact=$3 FOR SHARE")
                    .bind(store as i64).bind(customer as i64).bind(&challenge.email)
                    .fetch_one(&mut *tx).await.map_err(err)?;
                core::register_verified_account(&mut tx, store, &input, 1, now()?).await
            } else {
                core::register_account(&mut tx, store, &input, 1, now()?).await
            }
                .map_err(err)?
                .account;
            sqlx::query("INSERT INTO local_logins(email,account) VALUES ($1,$2)")
                .bind(login)
                .bind(created.account_id as i64)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
            core::enforce_login_standing(&mut tx, store, created.account_id, now()?)
                .await
                .map_err(err)?
        };
        if challenge.recover {
            account = core::update_profile(
                &mut tx,
                store,
                account.account_id,
                account.revision,
                &account.profile,
                1,
                now()?,
            )
            .await
            .map_err(err)?;
            sqlx::query("UPDATE local_logins SET passkeys='[]' WHERE account=$1")
                .bind(account.account_id as i64)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
        }
        tx.commit().await.map_err(err)?;
        Ok(account.into())
    })
}

impl Accounts {
    pub(super) fn save_keys(
        &mut self,
        buyer: Buyer,
        keys: Vec<webauthn_rs::prelude::Passkey>,
    ) -> Result<(), StatusCode> {
        if let Some(db) = &self.database {
            run_sql(|| async {
                let mut conn = db.connect().await.map_err(err)?;
                let mut tx = conn.begin().await.map_err(err)?;
                let id = buyer.account;
                core::verify_session_revision(&mut tx, db.core_store_id(), id, buyer.revision)
                    .await
                    .map_err(err)?;
                sqlx::query(
                    "UPDATE local_logins SET passkeys=$1 WHERE account=$2 RETURNING account",
                )
                .bind(serde_json::to_string(&keys).map_err(err)?)
                .bind(id as i64)
                .fetch_one(&mut *tx)
                .await
                .map_err(err)?;
                tx.commit().await.map_err(err)
            })
            .map_err(|_| StatusCode::FORBIDDEN)?;
        }
        self.keys.registered.insert(buyer.account, keys);
        Ok(())
    }
}

//! Your shop's features. A newer starter never changes this file.
use axum::Router;
use sqlx::{PgConnection, PgPool, migrate::MigrateError};

/// Call each feature's `migrate` here, such as `gift_notes::migrate(db).await?`.
pub async fn migrate(_db: &mut PgConnection) -> Result<(), MigrateError> {
    Ok(())
}

/// Nest each feature's routes here, such as
/// `.nest("/gift-notes", gift_notes::routes(pool.clone()))`.
pub fn routes(_pool: PgPool) -> Router {
    Router::new()
}

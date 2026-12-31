use axum::{
    Router,
    body::Body,
    http::{Request, header},
    routing::get,
};
use baskrel_storefront::{database::Database, features, web};
use tower::ServiceExt;

fn shop(routes: Router) -> Router {
    web::configured(vec![], "Example", false, true, None, 1001, routes)
}

#[tokio::test]
async fn feature_routes_keep_the_loopback_checks() {
    let app = shop(Router::new().route("/example", get(|| async { "hello" })));
    for (host, status) in [(web::ADDRESS, 200), ("example.org", 403)] {
        let request = Request::get("/example")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status);
        if status == 200 {
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            assert!(
                response
                    .headers()
                    .contains_key(header::CONTENT_SECURITY_POLICY)
            );
        }
    }
}

// Covers every feature registered in src/features.rs.
#[tokio::test]
#[ignore = "uses the installed PostgreSQL server tools in a private temporary directory"]
async fn registered_features_start_on_a_new_and_an_existing_database() {
    let root = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        let db = Database::open(root.path(), b"").unwrap();
        let pool = db.migrate_features().await.unwrap();
        let schema: bool = sqlx::query_scalar("SELECT to_regnamespace('store') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(schema);
        let _ = shop(features::routes(pool));
    }
}

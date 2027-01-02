use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use baskrel_storefront::{catalogue, web};
use serde_json::{Value, json};
use tower::ServiceExt;

fn demo() -> Router {
    let source = include_bytes!("legacy.csv");
    let mut items = catalogue::import(source).unwrap();
    items[0].reserve_one = true;
    web::router(items)
}

async fn request(app: &Router, path: &str, cookie: &str, form: Option<&str>) -> Response {
    let mut req = Request::builder()
        .uri(path)
        .header(header::HOST, "127.0.0.1:4317")
        .header(header::COOKIE, cookie);
    if form.is_some() {
        req = req
            .method(Method::POST)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ORIGIN, "http://127.0.0.1:4317");
    }
    app.clone()
        .oneshot(
            req.body(Body::from(form.unwrap_or_default().to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn read_json(app: &Router, path: &str) -> Value {
    let response = request(app, path, "", None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn published_stock_covers_the_import_and_preserves_the_counter_hold() {
    let app = demo();
    let products = read_json(&app, "/products.json").await;
    assert_eq!(products.as_array().unwrap().len(), 6);
    let mug = read_json(&app, "/stock?sku=mug").await;
    assert_eq!(
        mug,
        json!({
            "sku":"mug", "product":"Travel mug", "currency":"CAD", "unit_price_cents":1800,
            "on_hand":3, "online":2, "walk_ins":1,
        })
    );
    assert_eq!(read_json(&app, "/stock?sku=socks").await["online"], 0);
    assert_eq!(
        request(&app, "/stock?sku=missing", "", None).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn other_hosts_and_foreign_origins_cannot_access_the_loopback_demo() {
    let app = demo();
    for (host, origin) in [
        ("outside.invalid", "http://127.0.0.1:4317"),
        ("127.0.0.1:4317", "https://outside.invalid"),
    ] {
        let req = Request::builder()
            .uri("/products.json")
            .header(header::HOST, host)
            .header(header::ORIGIN, origin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }
}

fn session_cookie(page: &Response) -> String {
    page.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn revision(page: Response) -> String {
    assert_eq!(page.status(), StatusCode::OK);
    let bytes = to_bytes(page.into_body(), 64 * 1024).await.unwrap();
    let html = std::str::from_utf8(&bytes).unwrap();
    html.split_once(r#"name="revision" value=""#)
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0
        .to_owned()
}

async fn visit(app: &Router) -> (String, String) {
    let page = request(app, "/", "", None).await;
    (session_cookie(&page), revision(page).await)
}

#[tokio::test]
#[ignore = "uses disposable PostgreSQL"]
async fn guest_checkout_needs_email_and_tracking_is_optional() {
    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
    let app = web::configured(
        catalogue::import(csv).unwrap(),
        "Local",
        false,
        false,
        Some(db),
        1001,
        axum::Router::new(),
    );
    let (cookie, start) = visit(&app).await;
    let add = format!("revision={start}&sku=mug&quantity=1");
    request(&app, "/cart/add", &cookie, Some(&add)).await;
    let token = revision(request(&app, "/checkout", &cookie, None).await).await;
    let form = format!("revision={token}&pickup=morning");
    assert_eq!(
        request(&app, "/checkout", &cookie, Some(&form))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    let form = format!("{form}&email=guest%40example.org");
    assert_eq!(
        request(&app, "/checkout", &cookie, Some(&form))
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        request(&app, "/orders/1001", &cookie, None).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        request(&app, "/orders/1001", "", None).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
#[ignore = "uses disposable PostgreSQL"]
async fn private_links_use_fragments_and_do_not_transfer_the_browser_receipt() {
    use baskrel_orders_postgres::guest::{Guest, Lifetime};
    use sqlx::Connection;
    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
    let (send, mail) = std::sync::mpsc::channel();
    let mut conn = db.connect().await.unwrap();
    let store = db.core_store_id();
    let delivery = web::GuestDelivery::new(Lifetime(1.try_into().unwrap()), move |address, url| {
        assert_eq!(address, "guest@example.test");
        send.send(url.to_owned()).unwrap();
    });
    let app = web::configured(
        catalogue::import(csv).unwrap(),
        "Local",
        false,
        false,
        Some(db),
        1001,
        axum::Router::new(),
    )
    .layer(axum::Extension(delivery));
    let (cookie, start) = visit(&app).await;
    request(
        &app,
        "/cart/add",
        &cookie,
        Some(&format!("revision={start}&sku=mug&quantity=1")),
    )
    .await;
    let token = revision(request(&app, "/checkout", &cookie, None).await).await;
    let form = format!("revision={token}&pickup=morning&email=guest%40example.test&tracking=true");
    for _ in 0..2 {
        assert_eq!(
            request(&app, "/checkout", &cookie, Some(&form))
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
    }
    let url = mail.try_recv().unwrap();
    for changed in [
        form.replace("guest%40", "other%40"),
        form.replace("tracking=true", "tracking=false"),
    ] {
        assert_eq!(
            request(&app, "/checkout", &cookie, Some(&changed))
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }
    assert!(mail.try_recv().is_err());
    let (path, secret) = url.split_once('#').unwrap();
    assert_eq!(path, "http://127.0.0.1:4317/guest/1001");
    let landing = request(&app, "/guest/1001", "", None).await;
    assert_eq!(landing.headers()[header::REFERRER_POLICY], "same-origin");
    let landing =
        String::from_utf8(to_bytes(landing.into_body(), 65536).await.unwrap().to_vec()).unwrap();
    assert!(!landing.contains(secret) && !landing.contains("Travel mug"));
    assert_eq!(
        request(&app, "/orders/1001", "", None).await.status(),
        StatusCode::NOT_FOUND
    );
    let track = format!("secret={secret}");
    let guest = Guest { store, id: 1001 };
    let mut tx = conn.begin().await.unwrap();
    let order = baskrel_orders_postgres::get_order_summary(&mut tx, store, 1001)
        .await
        .unwrap()
        .unwrap();
    let deadline = order.accepted_ms + 86_400_000;
    assert!(
        guest
            .track(&mut tx, secret, || deadline - 1)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        guest
            .track(&mut tx, secret, || deadline)
            .await
            .unwrap()
            .is_none()
    );
    tx.commit().await.unwrap();
    assert_eq!(
        request(&app, "/guest/1002", "", Some(&track))
            .await
            .status(),
        404
    );
    // Model a fractional line from a Core checkout outside the integer-only shop.
    sqlx::query("UPDATE baskrel_orders.quote_lines SET thousandths=505 WHERE order_id=1001 AND thousandths IS NOT NULL")
        .execute(&mut conn).await.unwrap();
    let response = request(&app, "/guest/1001", "", Some(&track)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let html = String::from_utf8(
        to_bytes(response.into_body(), 65536)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(html.contains("0.505 × Travel mug") && html.contains("$18.00"));
    assert!(!html.contains(secret) && !html.contains("example.test"));
    let recovery = "/guest/1001/recover";
    for address in ["other", "guest"] {
        assert_eq!(
            request(
                &app,
                recovery,
                "",
                Some(&format!("email={address}%40example.test"))
            )
            .await
            .status(),
            StatusCode::ACCEPTED
        );
    }
    let proof = mail.try_recv().unwrap();
    assert!(mail.try_recv().is_err());
    let (path, proof) = proof.split_once('#').unwrap();
    assert!(path.ends_with("/guest/1001/replace"));
    assert_eq!(
        request(
            &app,
            "/guest/1001/replace",
            "",
            Some(&format!("secret={proof}"))
        )
        .await
        .status(),
        StatusCode::ACCEPTED
    );
    let replacement = mail.try_recv().unwrap();
    let replacement = replacement.split_once('#').unwrap().1;
    assert_eq!(
        request(&app, "/guest/1001", "", Some(&track))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as i64;
    let mut tx = conn.begin().await.unwrap();
    assert!(
        guest
            .track(&mut tx, replacement, || now + 86_400_000)
            .await
            .unwrap()
            .is_none()
    );
    tx.commit().await.unwrap();
    let track = format!("secret={replacement}");
    assert_eq!(
        request(&app, "/guest/1001", "", Some(&track))
            .await
            .status(),
        200
    );
    let mut tx = conn.begin().await.unwrap();
    baskrel_orders_postgres::erase_order_personal_data(
        &mut tx,
        store,
        None,
        Some("guest@example.test"),
        now,
        now,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        request(&app, "/guest/1001", "", Some(&track))
            .await
            .status(),
        404
    );
}

#[tokio::test]
async fn checkout_from_a_previous_run_cannot_confirm_an_unrelated_new_cart() {
    let old = demo();
    let (first, start) = visit(&old).await;
    let mug = format!("sku=mug&quantity=1&revision={start}");
    request(&old, "/cart/add", &first, Some(&mug)).await;
    let stale = revision(request(&old, "/checkout", &first, None).await).await;

    let new = demo();
    let (second, start) = visit(&new).await;
    let pack = format!("sku=pack&quantity=1&revision={start}");
    request(&new, "/cart/add", &second, Some(&pack)).await;
    let old_tab = format!("revision={stale}&pickup=morning");
    assert_eq!(
        request(&new, "/checkout", &second, Some(&old_tab))
            .await
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(read_json(&new, "/stock?sku=pack").await["online"], 6);
}

#[tokio::test]
async fn changing_buyer_invalidates_immediate_receipt_and_duplicate_confirmation() {
    let app = demo();
    let (cookie, start) = visit(&app).await;
    let add = format!("sku=mug&quantity=1&revision={start}");
    request(&app, "/cart/add", &cookie, Some(&add)).await;
    let revision = revision(request(&app, "/checkout", &cookie, None).await).await;
    let confirm = format!("revision={revision}&pickup=morning");
    let signed_in = app
        .clone()
        .layer(axum::Extension(baskrel_orders_postgres::BuyerSession {
            store: 1,
            account: 2,
            revision: 1,
        }));
    for _ in 0..2 {
        assert_eq!(
            request(&signed_in, "/checkout", &cookie, Some(&confirm))
                .await
                .status(),
            StatusCode::SEE_OTHER
        );
    }
    assert_eq!(
        request(&signed_in, "/orders/1001", &cookie, None)
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        request(&app, "/orders/1001", &cookie, None).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "/checkout", &cookie, Some(&confirm))
            .await
            .status(),
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn old_forms_do_not_buy_a_changed_cart_and_receipts_belong_to_one_browser() {
    let app = demo();
    let (a, start) = visit(&app).await;
    let (b, other) = visit(&app).await;
    let add_form = format!("sku=mug&quantity=1&revision={start}");
    let add = Some(add_form.as_str());
    assert_eq!(
        request(&app, "/cart/add", &a, add).await.status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        request(&app, "/cart/add", &a, add).await.status(),
        StatusCode::CONFLICT
    );
    let first_rev = revision(request(&app, "/checkout", &a, None).await).await;
    let initial = format!("revision={first_rev}&pickup=morning");
    let first = Some(initial.as_str());
    assert_eq!(
        request(&app, "/checkout", &b, first).await.status(),
        StatusCode::CONFLICT
    );
    let edit_form = format!("sku=mug&quantity=2&revision={first_rev}");
    let edit = Some(edit_form.as_str());
    assert_eq!(
        request(&app, "/cart/update", &a, edit).await.status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        request(&app, "/checkout", &a, first).await.status(),
        StatusCode::CONFLICT
    );
    assert_eq!(read_json(&app, "/stock?sku=mug").await["online"], 2);
    let latest = revision(request(&app, "/checkout", &a, None).await).await;
    let updated = format!("revision={latest}&pickup=morning");
    let buy = Some(updated.as_str());
    let order = request(&app, "/checkout", &a, buy).await;
    assert_eq!(order.status(), StatusCode::SEE_OTHER);
    let path = order.headers()[header::LOCATION].to_str().unwrap();
    let retry = request(&app, "/checkout", &a, buy).await;
    assert_eq!(retry.headers()[header::LOCATION], path);
    assert_eq!(request(&app, path, &a, None).await.status(), StatusCode::OK);
    assert_eq!(
        request(&app, path, &b, None).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(read_json(&app, "/stock?sku=mug").await["on_hand"], 1);
    assert_eq!(
        request(
            &app,
            "/cart/add",
            &b,
            Some(&format!("sku=mug&quantity=1&revision={other}"))
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn direct_product_visits_can_start_a_cart_and_a_conflict_allows_recovery() {
    let app = demo();
    let page = request(&app, "/products/mug", "", None).await;
    assert_eq!(page.status(), StatusCode::OK);
    let id = session_cookie(&page);
    let cookie = id.as_str();
    let start = revision(page).await;
    let added = request(
        &app,
        "/cart/add",
        cookie,
        Some(&format!("sku=mug&quantity=2&revision={start}")),
    )
    .await;
    assert_eq!(added.headers()[header::LOCATION], "/cart");
    for path in ["/cart", "/checkout"] {
        assert_eq!(
            request(&app, path, cookie, None).await.status(),
            StatusCode::OK
        );
    }
    let latest = revision(request(&app, "/cart", cookie, None).await).await;
    let blocked = request(
        &app,
        "/cart/update",
        cookie,
        Some(&format!("sku=mug&quantity=3&revision={latest}")),
    )
    .await;
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    let remove = request(
        &app,
        "/cart/update",
        cookie,
        Some(&format!("sku=mug&quantity=0&revision={latest}")),
    )
    .await;
    assert_eq!(remove.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        request(&app, "/checkout", cookie, None).await.status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(read_json(&app, "/stock?sku=mug").await["online"], 2);
}

#[tokio::test]
async fn imported_text_is_escaped_in_both_views_and_unpublished_products_cannot_be_ordered() {
    let input = b"Type,SKU,Name,Published,Visibility in catalog,Short description,In stock?,Stock,Regular price,Categories\nsimple,abc,<svg/onload=alert()>,1,visible,<script>unsafe()</script>,1,2,0.05,Test\nsimple,private,Personal,-1,visible,private,1,2,1.00,Test\n";
    let app = web::router(catalogue::import(input).unwrap());
    for path in ["/", "/products/abc"] {
        let response = request(&app, path, "", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = String::from_utf8(
            to_bytes(response.into_body(), 64 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!body.contains("<svg/onload") && !body.contains("<script>"));
        assert!(body.contains("&lt;svg"));
    }
    let (cookie, start) = visit(&app).await;
    assert_eq!(
        request(&app, "/products/private", &cookie, None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            "/cart/add",
            &cookie,
            Some(&format!("revision={start}&sku=private&quantity=1"))
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn headless_omits_the_html_and_development_endpoints() {
    let app = web::headless(
        catalogue::import(include_bytes!("../fixtures/woocommerce-products.csv")).unwrap(),
    );
    for path in ["/", "/cart", "/assets/shop.css", "/__dev/revision"] {
        assert_eq!(
            request(&app, path, "", None).await.status(),
            StatusCode::NOT_FOUND
        );
    }
    assert!(
        !read_json(&app, "/products.json")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn imported_woo_offers_can_be_ordered_without_consuming_walk_in_stock() {
    let app = web::router(
        catalogue::import(include_bytes!("../fixtures/woocommerce-products.csv")).unwrap(),
    );
    assert_eq!(read_json(&app, "/stock?sku=woo-beanie").await["online"], 2);
    let page = request(&app, "/products/woo-beanie", "", None).await;
    let cookie = session_cookie(&page);
    let token = revision(page).await;
    let result = request(
        &app,
        "/cart/add",
        &cookie,
        Some(&format!("sku=woo-beanie&quantity=2&revision={token}")),
    )
    .await;
    assert_eq!(result.status(), StatusCode::SEE_OTHER);
    let token = revision(request(&app, "/checkout", &cookie, None).await).await;
    let order = request(
        &app,
        "/checkout",
        &cookie,
        Some(&format!("pickup=morning&revision={token}")),
    )
    .await;
    assert_eq!(order.status(), StatusCode::SEE_OTHER);
    assert_eq!(read_json(&app, "/stock?sku=woo-beanie").await["online"], 0);
    assert_eq!(read_json(&app, "/stock?sku=woo-beanie").await["on_hand"], 1);
}

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
    response::Response,
};
use baskrel_storefront::{accounts::Accounts, web};
use std::sync::mpsc;
use tower::ServiceExt;

fn revision(html: &str) -> &str {
    html.split_once(r#"name="revision" value=""#)
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn counter_sms_requires_independent_staff_approval_for_one_record() {
    use baskrel_customer_accounts_postgres::{list_accounts, record_customer};
    use baskrel_orders_postgres::{BuyerSession, PurchaseRef, buyer_order};
    use baskrel_storefront::shop::{Line, Quote};
    use sqlx::Connection;
    let root = tempfile::tempdir().unwrap();
    let db = baskrel_storefront::database::Database::open(root.path(), b"").unwrap();
    let store = db.core_store_id();
    let mut conn = db.connect().await.unwrap();
    let (send, inbox) = mpsc::channel();
    let mut accounts = Accounts::new(move |to, code| send.send((to.to_owned(), code)).unwrap());
    let staff = accounts.enable_counter_access(&db);
    let quote = Quote {
        lines: vec![Line {
            sku: "cup".into(),
            name: "Cup".into(),
            quantity: 1,
            online: 3,
            subtotal_cents: 100,
        }],
        units: 1,
        available: true,
        total_cents: 100,
    };
    for id in [1, 2, 3, 4] {
        db.record(id, "morning", &quote).unwrap();
    }
    let mut tx = conn.begin().await.unwrap();
    for customer in [77, 78] {
        record_customer(&mut tx, store, customer).await.unwrap();
        sqlx::query(
            "INSERT INTO baskrel_customer_accounts.counter_directory
            (store, customer_id, display_name, contact, receipt_print, receipt_email)
            VALUES ($1,$2,'Alex','+12025550123',true,false)",
        )
        .bind(store as i64)
        .bind(customer as i64)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    // Order 3 remains a guest checkout; order 4 has not settled.
    sqlx::query("UPDATE baskrel_orders.orders SET channel='counter' WHERE order_id IN (1,2,4)")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE baskrel_orders.purchase_labels SET variant='Blue' WHERE order_id=2")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO baskrel_orders.purchase_buyers(order_id,customer_id,pending_counter)
         VALUES (1,77,false),(2,78,false),(4,78,true)",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let app = web::account_shop_with_accounts(vec![], "Local", false, db, 1001, accounts).unwrap();
    assert!(inbox.try_recv().is_err());
    let guest = visit(&app, "/account", "", None).await;
    let guest_id = cookie(&guest).to_owned();
    assert!(html(guest).await.contains("Staff approval"));
    let guest = guest_id.as_str();
    let proof = staff.approve(78, "+12025550123");
    visit(
        &app,
        "/account/email",
        guest,
        Some("action=counter&email=%2B12025550123"),
    )
    .await;
    let (to, code) = inbox.try_recv().unwrap();
    assert_eq!(to, "+12025550123");
    let response = visit(
        &app,
        "/account/verify",
        guest,
        Some(&format!("code={code}&proof={proof}")),
    )
    .await;
    assert_eq!(response.status(), 303);
    let detail = visit(&app, "/account/orders/2", cookie(&response), None).await;
    assert_eq!(detail.status(), 200);
    let detail = html(detail).await;
    assert!(detail.contains("Cup") && detail.contains("Blue"));
    let pending = visit(&app, "/account/orders/4", cookie(&response), None).await;
    assert_eq!(pending.status(), 404);
    assert!(html(pending).await.is_empty());
    let profile = html(visit(&app, "/account", cookie(&response), None).await).await;
    assert!(profile.contains("Add a passkey"));
    assert!(profile.contains("Passkey sign-in name: counter-"));
    let alias = profile
        .split_once("Passkey sign-in name: ")
        .unwrap()
        .1
        .split_once('<')
        .unwrap()
        .0;
    use serde_json::json;
    use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};
    let origin = Url::parse("http://localhost:4317").unwrap();
    let mut key = SoftPasskey::new(true);
    let signed = cookie(&response);
    let challenge = html(ceremony(&app, signed, "enroll", json!({})).await).await;
    let registration = key
        .do_registration(origin.clone(), serde_json::from_str(&challenge).unwrap())
        .unwrap();
    assert_eq!(
        ceremony(&app, signed, "save", json!(registration))
            .await
            .status(),
        204
    );
    visit(&app, "/account/logout", signed, Some("")).await;
    let page = visit(&app, "/account", "", None).await;
    let guest = cookie(&page);
    for action in ["login", "recover"] {
        for name in ["%2B12025550123", alias] {
            let response = visit(
                &app,
                "/account/email",
                guest,
                Some(&format!("action={action}&email={name}")),
            )
            .await;
            assert_eq!(response.status(), 400);
        }
    }
    assert!(inbox.try_recv().is_err());
    let challenge = html(ceremony(&app, guest, "login", json!({"email":alias})).await).await;
    let assertion = key
        .do_authentication(origin, serde_json::from_str(&challenge).unwrap())
        .unwrap();
    let signed = ceremony(&app, guest, "finish", json!(assertion)).await;
    assert!(
        html(visit(&app, "/account", cookie(&signed), None).await)
            .await
            .contains(alias)
    );
    let mut tx = conn.begin().await.unwrap();
    let buyers = list_accounts(&mut tx, store, None, None, None, 10)
        .await
        .unwrap();
    assert_eq!(buyers.len(), 1);
    assert_eq!(buyers[0].customer_id, 78);
    let session = BuyerSession {
        store,
        account: buyers[0].account_id,
        revision: buyers[0].revision,
    };
    let sale = buyer_order(&mut tx, session, PurchaseRef::Id(2))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sale.channel.as_deref(), Some("counter"));
    for id in [1, 3, 4] {
        assert!(
            buyer_order(&mut tx, session, PurchaseRef::Id(id))
                .await
                .unwrap()
                .is_none()
        );
    }
    tx.commit().await.unwrap();
    let expired = staff.approve(78, "+12025550123");
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(600)).await;
    tokio::time::resume();
    for (number, approval) in [
        ("23", String::new()), // reassigned contact, no independent evidence
        ("23", expired.to_string()),
        ("23", proof.to_string()), // replay with a fresh code
        ("24", staff.approve(78, "+12025550123").to_string()),
        ("24", staff.approve(78, "+12025550124").to_string()), // staff typo
    ] {
        let page = visit(&app, "/account", "", None).await;
        let guest = cookie(&page);
        visit(
            &app,
            "/account/email",
            guest,
            Some(&format!("action=counter&email=%2B120255501{number}")),
        )
        .await;
        let (_, code) = inbox.try_recv().unwrap();
        let response = visit(
            &app,
            "/account/verify",
            guest,
            Some(&format!("code={code}&proof={approval}")),
        )
        .await;
        assert_eq!(response.status(), 403);
    }
    // A second assisted enrollment gives the same person a separate account.
    let page = visit(&app, "/account", "", None).await;
    let guest = cookie(&page);
    let proof = staff.approve(78, "+12025550123");
    visit(
        &app,
        "/account/email",
        guest,
        Some("action=counter&email=%2B12025550123"),
    )
    .await;
    let (_, code) = inbox.try_recv().unwrap();
    let second = visit(
        &app,
        "/account/verify",
        guest,
        Some(&format!("code={code}&proof={proof}")),
    )
    .await;
    assert_eq!(second.status(), 303);
    assert!(
        html(visit(&app, "/account", cookie(&signed), None).await)
            .await
            .contains(alias)
    );
    let mut tx = conn.begin().await.unwrap();
    let buyers = list_accounts(&mut tx, store, None, None, None, 10)
        .await
        .unwrap();
    assert_eq!(buyers.len(), 2);
    assert!(buyers.iter().all(|a| a.customer_id == 78));
    let proof = staff.approve(78, "+12025550123");
    baskrel_customer_accounts_postgres::erase_counter_data(&mut tx, store, 78)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let page = visit(&app, "/account", "", None).await;
    let guest = cookie(&page);
    visit(
        &app,
        "/account/email",
        guest,
        Some("action=counter&email=%2B12025550123"),
    )
    .await;
    let (_, code) = inbox.try_recv().unwrap();
    let denied = visit(
        &app,
        "/account/verify",
        guest,
        Some(&format!("code={code}&proof={proof}")),
    )
    .await;
    assert_eq!(denied.status(), 403);
}

#[tokio::test]
async fn both_themes_offer_registration_without_claiming_guest_receipts() {
    for live in [false, true] {
        let (tx, rx) = mpsc::channel();
        let products = baskrel_storefront::catalogue::import(include_bytes!("legacy.csv")).unwrap();
        let app = web::account_demo(
            products,
            live,
            false,
            Accounts::new(move |_, code| tx.send(code).unwrap()),
        );
        let page = visit(&app, "/", "", None).await;
        let id = cookie(&page).to_owned();
        let page = html(page).await;
        assert!(page.contains("My account"));
        let add = format!("sku=mug&quantity=1&revision={}", revision(&page));
        visit(&app, "/cart/add", &id, Some(&add)).await;
        let checkout = html(visit(&app, "/checkout", &id, None).await).await;
        let confirm = format!("revision={}&pickup=morning", revision(&checkout));
        let order = visit(&app, "/checkout", &id, Some(&confirm)).await;
        let path = order.headers()[header::LOCATION].to_str().unwrap();
        assert!(
            html(visit(&app, path, &id, None).await)
                .await
                .contains("Register")
        );
        visit(
            &app,
            "/account/email",
            &id,
            Some("email=ali@example.test&action=register"),
        )
        .await;
        let signed = visit(
            &app,
            "/account/verify",
            &id,
            Some(&format!("code={}", rx.try_recv().unwrap())),
        )
        .await;
        assert!(signed_in(&app, cookie(&signed)).await);
        assert_eq!(
            visit(&app, "/account/orders", cookie(&signed), None)
                .await
                .status(),
            404
        );
        assert_eq!(visit(&app, path, cookie(&signed), None).await.status(), 404);
        let other = web::account_demo(vec![], live, false, Accounts::new(|_, _| {}));
        assert!(!signed_in(&other, cookie(&signed)).await);
    }
}
#[tokio::test]
async fn disabled_and_headless_shops_have_no_account_routes() {
    let headless = web::account_demo(vec![], false, true, Accounts::new(|_, _| {}));
    for app in [web::router(vec![]), headless] {
        for path in ["/account", "/account/orders"] {
            let r = app
                .clone()
                .oneshot(
                    Request::get(path)
                        .header(header::HOST, web::ADDRESS)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(r.status(), 404);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_signed_in_browser_must_reauthenticate_after_eight_hours() {
    let (tx, rx) = mpsc::channel();
    let app = web::account_demo(
        vec![],
        false,
        false,
        Accounts::new(move |_, code| tx.send(code).unwrap()),
    );
    let signed = login(&app, &rx, "register").await;
    tokio::time::advance(std::time::Duration::from_secs(8 * 3600)).await;
    assert!(!signed_in(&app, &signed).await);
}

#[tokio::test(start_paused = true)]
async fn expired_codes_and_blocked_buyers_fail_closed() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let allowed = Arc::new(AtomicBool::new(true));
    let standing = allowed.clone();
    let (tx, rx) = mpsc::channel();
    let accounts = Accounts::new(move |_, code| tx.send(code).unwrap())
        .with_standing(move |_| standing.load(Ordering::SeqCst));
    let app = web::account_demo(vec![], false, false, accounts);
    let guest = visit(&app, "/account", "", None).await;
    visit(
        &app,
        "/account/email",
        cookie(&guest),
        Some("email=ali@example.test&action=register"),
    )
    .await;
    let code = rx.try_recv().unwrap();
    tokio::time::advance(std::time::Duration::from_secs(600)).await;
    assert_eq!(
        visit(
            &app,
            "/account/verify",
            cookie(&guest),
            Some(&format!("code={code}"))
        )
        .await
        .status(),
        403
    );
    let signed = login(&app, &rx, "register").await;
    allowed.store(false, Ordering::SeqCst);
    assert!(!signed_in(&app, &signed).await);
    assert_eq!(
        ceremony(&app, &signed, "enroll", serde_json::json!({}))
            .await
            .status(),
        403
    );
}

async fn ceremony(app: &Router, id: &str, step: &str, body: serde_json::Value) -> Response {
    app.clone()
        .oneshot(
            Request::post(format!("/account/passkey/{step}"))
                .header(header::HOST, "localhost:4317")
                .header(header::ORIGIN, "http://localhost:4317")
                .header(header::COOKIE, id)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn passkey_requires_verified_enrollment_and_a_fresh_assertion() {
    use serde_json::json;
    use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};
    let (tx, rx) = mpsc::channel();
    let app = web::account_demo(
        vec![],
        false,
        false,
        Accounts::new(move |_, code| tx.send(code).unwrap()),
    );
    let origin = Url::parse("http://localhost:4317").unwrap();
    let mut key = SoftPasskey::new(true);
    let guest = visit(&app, "/account", "", None).await;
    let guest = cookie(&guest);
    assert_eq!(
        ceremony(&app, guest, "enroll", json!({})).await.status(),
        403
    );
    let one = login(&app, &rx, "register").await;
    let abandoned = html(ceremony(&app, &one, "enroll", json!({})).await).await;
    let expired = SoftPasskey::new(true)
        .do_registration(origin.clone(), serde_json::from_str(&abandoned).unwrap())
        .unwrap();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    assert_eq!(
        ceremony(&app, &one, "save", json!(expired)).await.status(),
        403
    );
    let challenge = html(ceremony(&app, &one, "enroll", json!({})).await).await;
    let response = key
        .do_registration(origin.clone(), serde_json::from_str(&challenge).unwrap())
        .unwrap();
    assert_eq!(
        ceremony(&app, &one, "save", json!(response)).await.status(),
        204
    );
    let challenge =
        html(ceremony(&app, guest, "login", json!({"email":"ali@example.test"})).await).await;
    let expired = key
        .do_authentication(origin.clone(), serde_json::from_str(&challenge).unwrap())
        .unwrap();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    assert_eq!(
        ceremony(&app, guest, "finish", json!(expired))
            .await
            .status(),
        403
    );
    let challenge =
        html(ceremony(&app, guest, "login", json!({"email":"ali@example.test"})).await).await;
    let assertion = key
        .do_authentication(origin, serde_json::from_str(&challenge).unwrap())
        .unwrap();
    let signed = ceremony(&app, guest, "finish", json!(assertion)).await;
    assert!(signed_in(&app, cookie(&signed)).await);
    assert_eq!(
        ceremony(&app, guest, "finish", json!(assertion))
            .await
            .status(),
        403
    );
}

async fn login(app: &Router, rx: &mpsc::Receiver<uuid::Uuid>, action: &str) -> String {
    login_as(app, rx, action, "ali").await
}
async fn login_as(
    app: &Router,
    rx: &mpsc::Receiver<uuid::Uuid>,
    action: &str,
    name: &str,
) -> String {
    let page = visit(app, "/account", "", None).await;
    let guest = cookie(&page);
    visit(
        app,
        "/account/email",
        guest,
        Some(&format!("email={name}@example.test&action={action}")),
    )
    .await;
    let code = rx.try_recv().unwrap();
    let result = visit(app, "/account/verify", guest, Some(&format!("code={code}"))).await;
    cookie(&result).to_owned()
}
async fn purchase(app: &Router, id: &str, sku: &str) {
    let page = html(visit(app, "/", id, None).await).await;
    let add = format!("sku={sku}&quantity=1&revision={}", revision(&page));
    visit(app, "/cart/add", id, Some(&add)).await;
    let checkout = html(visit(app, "/checkout", id, None).await).await;
    let confirm = format!("revision={}&pickup=morning&account=1", revision(&checkout));
    assert_eq!(
        visit(app, "/checkout", id, Some(&confirm)).await.status(),
        303
    );
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn personal_history_survives_restart_in_both_themes() {
    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let mut stale = String::new();
    for live in [false, true] {
        let db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut products = baskrel_storefront::catalogue::import(csv).unwrap();
        let next = db.restore(&mut products).unwrap();
        let app = web::account_shop(products, "Shop", live, db, next, move |_, code| {
            tx.send(code).unwrap()
        })
        .unwrap();
        assert_eq!(
            tool(&app, "invalid", serde_json::json!({"tool":"discover"}))
                .await
                .status(),
            404
        );
        let action = if live { "login" } else { "register" };
        let ali = login(&app, &rx, action).await;
        let sam = login_as(&app, &rx, action, "sam").await;
        assert_eq!(
            visit(
                &app,
                "/account/context",
                &ali,
                Some(&format!("company=1&revision={}", uuid::Uuid::new_v4()))
            )
            .await
            .status(),
            404
        );
        if !live {
            purchase(&app, &ali, "mug").await;
            purchase(&app, &sam, "pack").await;
            stale.clone_from(&ali);
        } else {
            assert_eq!(
                visit(&app, "/account/orders", &stale, None).await.status(),
                303
            );
        }
        for (id, own, foreign, total) in [
            (&ali, "#1001", "#1002", "18.00"),
            (&sam, "#1002", "#1001", "68.00"),
        ] {
            for path in ["/account", "/account/orders"] {
                let response = visit(&app, path, id, None).await;
                assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
                let page = html(response).await;
                assert!(page.contains(own) && !page.contains(foreign), "{page}");
                assert!(!page.contains("Connected assistants"));
                assert!(page.contains(&format!("href=\"/account/orders/{}\"", &own[1..])));
                for text in [total, "online", "Open", "<time", "Profile", "Sign out"] {
                    assert!(page.contains(text), "{text}");
                }
            }
        }
        let detail = "/account/orders/1001";
        let response = visit(&app, detail, &ali, None).await;
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let receipt = html(response).await;
        for text in [
            "Travel mug",
            "1 ×",
            "18.00",
            "Lifecycle",
            "Balance",
            "Fulfilment",
            "Timeline",
            "Order accepted",
        ] {
            assert!(receipt.contains(text), "{text}");
        }
        assert!(!receipt.contains("Shipped") && !receipt.contains("ali@example.test"));
        for viewer in [&sam, ""] {
            for path in [detail, "/account/orders/9999"] {
                let r = visit(&app, path, viewer, None).await;
                assert_eq!(r.status(), 404);
                assert_eq!(html(r).await, "");
            }
        }
        let search = async |query: &str| {
            html(visit(&app, &format!("/account/orders?{query}"), &ali, None).await).await
        };
        let page =
            search("q=Travel+mug&status=open&channel=online&from=2001-01-01&to=2100-01-01").await;
        for text in [
            "#1001",
            "<label>Search",
            "<label>Status",
            "<label>Channel",
            "<label>From",
            "<label>Through",
        ] {
            assert!(page.contains(text), "{text}");
        }
        for query in [
            "q=1002",
            "q=9999",
            "q=Daypack",
            "status=completed",
            "channel=counter",
            "from=2100-01-01",
            "to=2001-01-01",
        ] {
            let page = search(query).await;
            assert!(
                page.contains("No matching purchases.") && !page.contains("#1001"),
                "{query}"
            );
        }
        assert_eq!(
            search("q=1002").await.replace("1002", "9999"),
            search("q=9999").await
        );
        assert_eq!(
            visit(&app, "/account/orders?from=invalid", &ali, None)
                .await
                .status(),
            400
        );
        if live {
            for _ in 0..6 {
                purchase(&app, &ali, "cap").await;
            }
            let first = search("q=Field+cap").await;
            assert!(first.find("#1008").unwrap() < first.find("#1007").unwrap());
            assert!(!first.contains("#1003"));
            let next = first
                .split_once("href=\"/account/orders?after=")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            let path = format!("/account/orders?after={next}");
            assert_eq!(visit(&app, &path, &sam, None).await.status(), 303);
            let last = html(visit(&app, &path, &ali, None).await).await;
            assert!(last.contains("#1003") && !last.contains("#1001") && !last.contains("#1008"));
            visit(&app, "/account/logout", &ali, Some("")).await;
            for path in [detail, "/account/orders/9999"] {
                assert_eq!(visit(&app, path, &ali, None).await.status(), 404);
            }
            assert_eq!(visit(&app, &path, &ali, None).await.status(), 303);
        }
    }
}
#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn purchase_timeline_separates_recorded_dispatch_changes_and_balance() {
    use baskrel_cart::{Kind, Line, Promotion, quote};
    use baskrel_orders::{Action, NoteVisibility::*, OrderNote, Reason, Stamp, payments};
    use baskrel_orders_postgres as pg;
    use baskrel_tax::{RoundAt, Treatment};
    use baskrel_values::{Money, Quantity};
    use sqlx::Connection;

    #[derive(Clone, Copy, Eq, PartialEq)]
    struct Cad;
    impl pg::Currency for Cad {
        fn code(self) -> &'static str {
            "CAD"
        }
    }
    let root = tempfile::tempdir().unwrap();
    let csv = include_str!("legacy.csv").replace("Travel mug", "Travel <em>mug");
    let db = baskrel_storefront::database::Database::open(root.path(), csv.as_bytes()).unwrap();
    let mut conn = db.connect().await.unwrap();
    baskrel_payments_postgres::migrate(&mut conn).await.unwrap();
    let (tx, rx) = mpsc::channel();
    let products = baskrel_storefront::catalogue::import(csv.as_bytes()).unwrap();
    let app = web::account_shop(products, "Shop", false, db, 1001, move |_, code| {
        tx.send(code).unwrap()
    })
    .unwrap();
    let ali = login(&app, &rx, "register").await;
    purchase(&app, &ali, "mug").await;
    purchase(&app, &ali, "pack").await;

    let mut tx = conn.begin().await.unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as i64;
    let stamp = |n| Stamp {
        actor: 987654321,
        at_ms: now + n,
    };
    let qty = |n| Quantity::from_thousandths(n, 1_i64);
    let money = |n| Money::from_minor(n, Cad);
    let command = |id, expected, action| pg::Command {
        id,
        expected,
        stamp: stamp(id),
        action,
    };
    for (n, visibility, text) in [
        (1, Internal, "private supplier margin"),
        (2, CustomerVisible, "Collect <here>"),
    ] {
        pg::append_note(
            &mut tx,
            1001,
            &OrderNote::new(n, visibility, stamp(2), text).unwrap(),
        )
        .await
        .unwrap();
    }
    pg::record_shipment(
        &mut tx,
        1001,
        Cad,
        &pg::Shipment {
            id: 1,
            expected: 0,
            stamp: stamp(1),
            carrier: "Parcel".into(),
            tracking_number: "TRACK123".into(),
            items: [(1, qty(500))].into(),
        },
    )
    .await
    .unwrap();
    for (n, action) in [
        (
            3,
            Action::Payment(payments::Payment {
                id: 1,
                kind: payments::Kind::Capture,
                amount: money(1800),
            }),
        ),
        (4, Action::Complete),
        (
            5,
            Action::Return {
                line_id: 1,
                quantity: qty(500),
            },
        ),
    ] {
        pg::apply(&mut tx, 1001, Cad, command(n, (n - 3) as usize, action))
            .await
            .unwrap();
    }
    let line = Line {
        id: 2,
        kind: Kind::Product {
            unit_price: money(3500).per(1_i64),
            quantity: qty(1000),
            eligible: true,
        },
        treatment: Treatment::Exempt,
    };
    let change = Action::Add {
        quote: Box::new(quote(&[line], Promotion::Fixed(money(100)), RoundAt::Line).unwrap()),
        replace: Some((1, qty(1000))),
        reason: Reason::OutOfStock,
    };
    pg::apply_described(
        &mut tx,
        1002,
        Cad,
        command(6, 0, change),
        &[(2, None)].into(),
        &[pg::PurchaseLabel {
            line_id: 2,
            name: "Satchel".into(),
            variant: Some("Blue".into()),
        }],
    )
    .await
    .unwrap();
    pg::apply(
        &mut tx,
        1002,
        Cad,
        command(7, 1, Action::Cancel(Reason::CustomerRequest)),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let page = html(visit(&app, "/account/orders/1001", &ali, None).await).await;
    for text in [
        "Travel &lt;em&gt;mug",
        "Completed",
        "Refund due $9.00",
        "Shipped",
        "Parcel",
        "TRACK123",
        "0.5",
        "Collect &lt;here&gt;",
        "Returned",
    ] {
        assert!(page.contains(text), "{text}");
    }
    for text in [
        "private supplier",
        "987654321",
        "<em>",
        "Delivered",
        "Cancelled",
        "ali@example.test",
    ] {
        assert!(!page.contains(text), "{text}");
    }
    assert!(page.find("Shipped").unwrap() < page.find("Collect").unwrap());
    let page = html(visit(&app, "/account/orders/1002", &ali, None).await).await;
    for text in [
        "Daypack",
        "Substituted",
        "Satchel",
        "Blue",
        "coupon $1.00",
        "Cancelled",
        "Total $0.00",
    ] {
        assert!(page.contains(text), "{text}");
    }
    assert!(!page.contains("TRACK123"));
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn company_switch_partitions_history_prices_and_stale_tabs() {
    use baskrel_companies::{Agreement, Period, Permission, Standing};
    use baskrel_companies_postgres as companies;
    use sqlx::Connection;
    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let mut db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
    db.enable_companies().unwrap();
    let store = db.core_store_id();
    let mut conn = db.connect().await.unwrap();
    let (send, inbox) = mpsc::channel();
    let files = std::sync::Arc::new(tempfile::tempdir().unwrap());
    let mut accounts = Accounts::new(move |_, code| send.send(code).unwrap());
    accounts.enable_assistants(&db, files.clone()).unwrap();
    let app = web::account_shop_with_accounts(
        baskrel_storefront::catalogue::import(csv).unwrap(),
        "Shop",
        false,
        db,
        1001,
        accounts,
    )
    .unwrap();
    let ali = login(&app, &inbox, "register").await;
    let mut tx = conn.begin().await.unwrap();
    let customer =
        baskrel_customer_accounts_postgres::list_accounts(&mut tx, store, None, None, None, 2)
            .await
            .unwrap()[0]
            .customer_id;
    let validity = Period {
        from_ms: 1,
        until_ms: None,
    };
    for id in [1, 2] {
        companies::upsert_company(
            &mut tx,
            store,
            companies::CompanyInput {
                company_id: id,
                standing: Standing::Active,
                terms: Some(Agreement {
                    id,
                    revision: 1,
                    validity,
                }),
            },
            None,
            7,
            1,
        )
        .await
        .unwrap();
        companies::bootstrap_initial_manager(
            &mut tx,
            store,
            companies::BootstrapManagerInput {
                company_id: id,
                membership_id: id + 10,
                buyer_person: customer,
                validity,
                permissions: vec![Permission::Buy, Permission::ManageMembers],
            },
            7,
            id,
            1,
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let switch = async |company: u64| {
        let page = html(visit(&app, "/account", &ali, None).await).await;
        let form = format!("company={company}&revision={}", revision(&page));
        assert_eq!(
            visit(&app, "/account/context", &ali, Some(&form))
                .await
                .status(),
            303
        );
    };
    purchase(&app, &ali, "mug").await;
    let page = html(visit(&app, "/", &ali, None).await).await;
    let add = format!("sku=pack&quantity=1&revision={}", revision(&page));
    visit(&app, "/cart/add", &ali, Some(&add)).await;
    let checkout = html(visit(&app, "/checkout", &ali, None).await).await;
    let stale = format!("revision={}&pickup=morning", revision(&checkout));
    switch(1).await;
    assert_eq!(
        visit(&app, "/checkout", &ali, Some(&stale)).await.status(),
        409
    );
    assert!(
        !html(visit(&app, "/cart", &ali, None).await)
            .await
            .contains("Daypack")
    );
    purchase(&app, &ali, "cap").await;
    switch(2).await;
    purchase(&app, &ali, "cap").await;
    let sam = login_as(&app, &inbox, "register", "sam").await;
    let mut tx = conn.begin().await.unwrap();
    let colleague =
        baskrel_customer_accounts_postgres::list_accounts(&mut tx, store, None, None, None, 2)
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.customer_id != customer)
            .unwrap()
            .customer_id;
    tx.commit().await.unwrap();
    struct Approval(u64);
    impl baskrel_companies::HumanVerifier for Approval {
        fn consume(&mut self, _: &baskrel_companies::Challenge<'_>) -> Option<u64> {
            Some(self.0)
        }
    }
    let join = async |conn: &mut sqlx::PgConnection, request_id: u64, at: i64| {
        let mut tx = conn.begin().await.unwrap();
        companies::create_request(
            &mut tx,
            store,
            companies::CreateRequestInput {
                request_id,
                company_id: 1,
                buyer_person: colleague,
                channel: baskrel_companies::Channel::PrivateInvite,
                validity: Period {
                    from_ms: at,
                    until_ms: None,
                },
                expires_ms: 99,
                permissions: vec![Permission::Buy],
            },
            customer,
            at,
        )
        .await
        .unwrap();
        companies::approve_request(
            &mut tx,
            store,
            request_id,
            1,
            1,
            customer,
            &mut Approval(request_id + 100),
            at,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    };
    let sam_switch = async || {
        let page = html(visit(&app, "/account", &sam, None).await).await;
        let form = format!("company=1&revision={}", revision(&page));
        assert_eq!(
            visit(&app, "/account/context", &sam, Some(&form))
                .await
                .status(),
            303
        );
    };
    join(&mut conn, 21, 2).await;
    sam_switch().await;
    purchase(&app, &sam, "cap").await;
    let history = html(visit(&app, "/account/orders", &sam, None).await).await;
    assert!(history.contains("#1004") && !history.contains("#1002"));
    let mut tx = conn.begin().await.unwrap();
    companies::revoke_membership(&mut tx, store, 21, 1, customer, 3)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    join(&mut conn, 22, 4).await;
    assert_eq!(
        visit(&app, "/account/orders", &sam, None).await.status(),
        409
    );
    sam_switch().await;
    assert!(
        !html(visit(&app, "/account/orders", &sam, None).await)
            .await
            .contains("#1004")
    );
    // Sam's first membership has ended. Only a reviewer can still find that sale.
    let review = async |conn: &mut sqlx::PgConnection, revision, permissions: &[Permission]| {
        let mut tx = conn.begin().await.unwrap();
        companies::update_membership(
            &mut tx,
            store,
            11,
            revision,
            permissions,
            validity,
            7,
            10 + revision as i64,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    };
    review(&mut conn, 1, &[Permission::ViewCompanyOrders]).await;
    switch(1).await;
    let page = html(visit(&app, "/account/orders", &ali, None).await).await;
    assert!(page.contains("All company orders"));
    assert!(page.contains("#1002") && page.contains("#1004"));
    assert!(!page.contains("#1001") && !page.contains("#1003"));
    let former = "/account/orders/1004";
    assert_eq!(visit(&app, former, &ali, None).await.status(), 200);
    for path in [
        "/account/orders/1001",
        "/account/orders/1003",
        "/account/orders/9999",
    ] {
        let response = visit(&app, path, &ali, None).await;
        assert_eq!(response.status(), 404);
        assert_eq!(html(response).await, "");
    }
    let search = "/account/orders?q=1004";
    assert!(
        html(visit(&app, search, &ali, None).await)
            .await
            .contains("#1004")
    );
    use serde_json::json;
    use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};
    let mut key = SoftPasskey::new(true);
    let origin = Url::parse("http://localhost:4317").unwrap();
    let challenge = html(ceremony(&app, &ali, "enroll", json!({})).await).await;
    let registration = key
        .do_registration(origin.clone(), serde_json::from_str(&challenge).unwrap())
        .unwrap();
    assert_eq!(
        ceremony(&app, &ali, "save", json!(registration))
            .await
            .status(),
        204
    );
    let page = html(visit(&app, "/account", &ali, None).await).await;
    assert!(page.contains("company.orders.read"));
    let mut authorize = async |scope: &str, page: &str| {
        let challenge = html(
            ceremony(
                &app,
                &ali,
                "assistant",
                json!({"scope":scope,"revision":revision(page)}),
            )
            .await,
        )
        .await;
        let assertion = key
            .do_authentication(origin.clone(), serde_json::from_str(&challenge).unwrap())
            .unwrap();
        let grant = html(ceremony(&app, &ali, "approve", json!(assertion)).await).await;
        std::fs::read_to_string(files.path().join(format!("assistant-{grant}"))).unwrap()
    };
    let mut tokens = vec![];
    for scope in ["orders.read", "company.orders.read"] {
        let token = authorize(scope, &page).await;
        let data = html(tool(&app, &token, json!({"tool":"list"})).await).await;
        let page: serde_json::Value = serde_json::from_str(&data).unwrap();
        let ids: Vec<_> = page["orders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_i64().unwrap())
            .collect();
        if scope == "company.orders.read" {
            assert_eq!(ids, [1004, 1002]);
        } else {
            assert_eq!(ids, [1002]);
        }
        tokens.push(token);
    }
    review(&mut conn, 2, &[Permission::Buy, Permission::ManageMembers]).await;
    assert_eq!(
        tool(&app, &tokens[1], json!({"tool":"discover"}))
            .await
            .status(),
        403
    );
    assert_eq!(
        tool(&app, &tokens[0], json!({"tool":"discover"}))
            .await
            .status(),
        200
    );
    let revoked = visit(&app, former, &ali, None).await;
    assert_eq!(revoked.status(), 404);
    assert_eq!(html(revoked).await, "");
    assert!(
        !html(visit(&app, search, &ali, None).await)
            .await
            .contains("#1004")
    );
    for (company, number, total) in [(0, 1001, "18.00"), (1, 1002, "23.40"), (2, 1003, "20.80")] {
        switch(company).await;
        let page = html(visit(&app, "/account/orders", &ali, None).await).await;
        for id in 1001..=1004 {
            assert_eq!(page.contains(&format!("#{id}")), id == number);
            let r = visit(&app, &format!("/account/orders/{id}"), &ali, None).await;
            if id == number {
                assert_eq!(r.status(), 200);
                assert!(html(r).await.contains(total));
            } else {
                assert_eq!(r.status(), 404);
                assert_eq!(html(r).await, "");
            }
        }
        assert!(page.contains(total));
        if company == 0 {
            assert!(
                html(visit(&app, "/cart", &ali, None).await)
                    .await
                    .contains("Daypack")
            );
        }
    }
    let page = html(visit(&app, "/", &ali, None).await).await;
    let add = format!("sku=cap&quantity=1&revision={}", revision(&page));
    visit(&app, "/cart/add", &ali, Some(&add)).await;
    let page = html(visit(&app, "/checkout", &ali, None).await).await;
    let stale = format!("revision={}&pickup=morning", revision(&page));
    let mut tx = conn.begin().await.unwrap();
    companies::upsert_company(
        &mut tx,
        store,
        companies::CompanyInput {
            company_id: 2,
            standing: Standing::Active,
            terms: None,
        },
        Some(1),
        7,
        2,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        visit(&app, "/checkout", &ali, Some(&stale)).await.status(),
        409
    );
    assert!(
        html(visit(&app, "/account/orders", &ali, None).await)
            .await
            .contains("#1003")
    );
    let mut tx = conn.begin().await.unwrap();
    assert_eq!(
        visit(&app, "/account/orders/1003", &ali, None)
            .await
            .status(),
        200
    );
    let page = html(visit(&app, "/account", &ali, None).await).await;
    let token = authorize("orders.read", &page).await;
    assert_eq!(
        tool(&app, &token, json!({"tool":"list"})).await.status(),
        200
    );
    companies::revoke_membership(&mut tx, store, 12, 1, 7, 3)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        tool(&app, &token, json!({"tool":"list"})).await.status(),
        403
    );
    assert_eq!(
        visit(&app, "/account/orders/1003", &ali, None)
            .await
            .status(),
        404
    );
    assert!(
        !html(visit(&app, "/account/orders", &ali, None).await)
            .await
            .contains("#1003")
    );
    review(&mut conn, 3, &[Permission::ViewCompanyOrders]).await;
    switch(1).await;
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(8 * 3600)).await;
    tokio::time::resume();
    assert_signed_out(&app, &ali, &stale).await;

    let select = async |id: &str| {
        let page = html(visit(&app, "/account", id, None).await).await;
        let form = format!("company=1&revision={}", revision(&page));
        assert_eq!(
            visit(&app, "/account/context", id, Some(&form))
                .await
                .status(),
            303
        );
        assert_eq!(visit(&app, former, id, None).await.status(), 200);
    };
    let old = login(&app, &inbox, "login").await;
    select(&old).await;
    let fresh = login(&app, &inbox, "recover").await;
    assert_signed_out(&app, &old, &stale).await;
    select(&fresh).await;
    // A temporary database failure must not silently discard the buyer.
    sqlx::query("ALTER SCHEMA baskrel_customer_accounts RENAME TO unavailable")
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(visit(&app, former, &fresh, None).await.status(), 503);
    sqlx::query("ALTER SCHEMA unavailable RENAME TO baskrel_customer_accounts")
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(visit(&app, former, &fresh, None).await.status(), 200);
    let mut tx = conn.begin().await.unwrap();
    use baskrel_customer_accounts_postgres::{block_account, list_accounts};
    let account = list_accounts(&mut tx, store, None, None, None, 10)
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.customer_id == customer)
        .unwrap();
    block_account(
        &mut tx,
        store,
        account.account_id,
        account.revision,
        None,
        1,
        account.updated_at_ms + 1,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_signed_out(&app, &fresh, &stale).await;
}

async fn assert_signed_out(app: &Router, id: &str, stale: &str) {
    for (path, form, status) in [
        ("/", None, 200),
        ("/account", None, 200),
        ("/account/orders", None, 303),
        ("/account/orders/1004", None, 404),
        ("/checkout", Some(stale), 409),
        ("/account/logout", Some(""), 303),
    ] {
        let response = visit(app, path, id, form).await;
        assert_eq!(response.status(), status, "{path}");
        let page = html(response).await;
        assert!(!page.contains("Verified email:") && !page.contains("#1004"));
        if status == 404 {
            assert!(page.is_empty());
        }
    }
}

async fn signed_in(app: &Router, id: &str) -> bool {
    html(visit(app, "/account", id, None).await)
        .await
        .contains("Verified email: ali@example.test")
}
#[tokio::test]
async fn recovery_revokes_devices_and_logout_ends_the_new_session() {
    let (tx, rx) = mpsc::channel();
    let app = web::account_demo(
        vec![],
        false,
        false,
        Accounts::new(move |_, code| tx.send(code).unwrap()),
    );
    let one = login(&app, &rx, "register").await;
    let two = login(&app, &rx, "login").await;
    assert!(signed_in(&app, &one).await && signed_in(&app, &two).await);
    let recovered = login(&app, &rx, "recover").await;
    assert!(!signed_in(&app, &one).await && !signed_in(&app, &two).await);
    assert!(signed_in(&app, &recovered).await);
    assert_eq!(
        visit(&app, "/account/logout", &recovered, Some(""))
            .await
            .status(),
        303
    );
    assert!(!signed_in(&app, &recovered).await);
}

async fn visit(app: &Router, path: &str, cookie: &str, form: Option<&str>) -> Response {
    let mut req = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:4317")
        .header(header::COOKIE, cookie);
    if form.is_some() {
        req = req
            .method("POST")
            .header(header::ORIGIN, "http://localhost:4317")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    }
    app.clone()
        .oneshot(
            req.body(Body::from(form.unwrap_or_default().to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}
fn cookie(r: &Response) -> &str {
    r.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
}
async fn html(r: Response) -> String {
    String::from_utf8(to_bytes(r.into_body(), 65536).await.unwrap().to_vec()).unwrap()
}
#[tokio::test]
async fn another_buyer_cannot_select_a_profile_or_repeat_a_registration() {
    let (tx, rx) = mpsc::channel();
    let app = web::account_demo(
        vec![],
        false,
        false,
        Accounts::new(move |_, code| tx.send(code).unwrap()),
    );
    let first = login(&app, &rx, "register").await;
    let page = visit(&app, "/account", "", None).await;
    let guest = cookie(&page);
    visit(
        &app,
        "/account/email",
        guest,
        Some("email=ali@example.test&action=register"),
    )
    .await;
    assert!(rx.try_recv().is_err());
    visit(
        &app,
        "/account/email",
        guest,
        Some("email=sam@example.test&action=register"),
    )
    .await;
    let code = rx.try_recv().unwrap();
    let second = visit(
        &app,
        "/account/verify",
        guest,
        Some(&format!("code={code}")),
    )
    .await;
    let profile = html(
        visit(
            &app,
            "/account?email=ali@example.test",
            cookie(&second),
            None,
        )
        .await,
    )
    .await;
    assert!(profile.contains("Verified email: sam@example.test"));
    assert!(!profile.contains("ali@example.test"));
    assert!(signed_in(&app, &first).await);
}

#[tokio::test]
async fn registration_verifies_once_and_rotates_the_session() {
    let (tx, rx) = mpsc::channel();
    let app = web::account_demo(
        vec![],
        false,
        false,
        Accounts::new(move |email, code| tx.send((email.to_owned(), code)).unwrap()),
    );
    let page = visit(&app, "/account", "", None).await;
    let guest = cookie(&page);
    let send = visit(
        &app,
        "/account/email",
        guest,
        Some("email=ali@example.test&action=register"),
    )
    .await;
    assert_eq!(send.status(), 303);
    let (email, code) = rx.try_recv().unwrap();
    assert_eq!(email, "ali@example.test");
    let form = format!("code={code}");
    let signed = visit(&app, "/account/verify", guest, Some(&form)).await;
    assert_eq!(signed.status(), 303);
    assert_ne!(cookie(&signed), guest);
    assert!(
        html(visit(&app, "/account?customer=other", cookie(&signed), None).await)
            .await
            .contains("Verified email: ali@example.test")
    );
    assert_eq!(
        visit(&app, "/account/verify", guest, Some(&form))
            .await
            .status(),
        403
    );
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn persistent_login_survives_restart_but_browser_sessions_do_not() {
    let root = tempfile::tempdir().unwrap();
    let open = || {
        let db = baskrel_storefront::database::Database::open(root.path(), b"").unwrap();
        let (tx, rx) = mpsc::channel();
        let app = web::account_shop(vec![], "Local", false, db, 1001, move |_, code| {
            tx.send(code).unwrap()
        })
        .unwrap();
        (app, rx)
    };
    let (app, rx) = open();
    let old = login(&app, &rx, "register").await;
    assert!(signed_in(&app, &old).await);
    use serde_json::json;
    use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};
    let origin = Url::parse("http://localhost:4317").unwrap();
    let mut key = SoftPasskey::new(true);
    let challenge = html(ceremony(&app, &old, "enroll", json!({})).await).await;
    let response = key
        .do_registration(origin.clone(), serde_json::from_str(&challenge).unwrap())
        .unwrap();
    assert_eq!(
        ceremony(&app, &old, "save", json!(response)).await.status(),
        204
    );
    drop(app);
    let (app, rx) = open();
    let guest = visit(&app, "/account", "", None).await;
    let guest = cookie(&guest);
    let challenge =
        html(ceremony(&app, guest, "login", json!({"email":"ali@example.test"})).await).await;
    let assertion = key
        .do_authentication(origin, serde_json::from_str(&challenge).unwrap())
        .unwrap();
    let signed = ceremony(&app, guest, "finish", json!(assertion)).await;
    assert!(signed_in(&app, cookie(&signed)).await);

    assert!(!signed_in(&app, &old).await);
    let fresh = login(&app, &rx, "login").await;
    assert!(signed_in(&app, &fresh).await);
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn the_original_guest_email_can_register_without_claiming_a_tracked_order() {
    use baskrel_customer_accounts_postgres::list_accounts;
    use baskrel_orders_postgres::{BuyerSession, PurchaseRef, buyer_order};
    use sqlx::Connection;
    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
    let store = db.core_store_id();
    let mut conn = db.connect().await.unwrap();
    let (tx, rx) = mpsc::channel();
    let inbox = std::sync::Arc::new(tempfile::tempdir().unwrap());
    let app = web::account_shop(
        baskrel_storefront::catalogue::import(csv).unwrap(),
        "Local",
        true,
        db,
        1001,
        move |_, code| tx.send(code).unwrap(),
    )
    .unwrap()
    .layer(axum::Extension(web::GuestDelivery::inbox(inbox.clone())));
    let page = visit(&app, "/", "", None).await;
    let guest = cookie(&page).to_owned();
    let add = format!(
        "sku=mug&quantity=1&revision={}",
        revision(&html(page).await)
    );
    visit(&app, "/cart/add", &guest, Some(&add)).await;
    let checkout = html(visit(&app, "/checkout", &guest, None).await).await;
    assert!(checkout.contains("name=\"tracking\""));
    let confirm = format!(
        "revision={}&pickup=morning&email=ali%40example.test&tracking=true",
        revision(&checkout)
    );
    assert_eq!(
        visit(&app, "/checkout", &guest, Some(&confirm))
            .await
            .status(),
        303
    );
    let message = std::fs::read_to_string(inbox.path().join("ali@example.test.guest")).unwrap();
    assert!(message.starts_with("http://localhost:4317/guest/1001#"));
    assert!(
        html(visit(&app, "/orders/1001", &guest, None).await)
            .await
            .contains("Register")
    );
    let user = login(&app, &rx, "register").await;
    assert_eq!(visit(&app, "/orders/1001", &user, None).await.status(), 404);
    let mut tx = conn.begin().await.unwrap();
    let account = list_accounts(&mut tx, store, None, None, None, 2)
        .await
        .unwrap()
        .pop()
        .unwrap();
    let buyer = BuyerSession {
        store,
        account: account.account_id,
        revision: 1,
    };
    assert!(
        buyer_order(&mut tx, buyer, PurchaseRef::Id(1001))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn core_accepts_the_session_buyer_and_blocks_stale_devices() {
    use baskrel_customer_accounts_postgres::{block_account, list_accounts};
    use baskrel_orders_postgres::{BuyerSession, PurchaseRef, buyer_order};
    use sqlx::Connection;
    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
    let store = db.core_store_id();
    let mut conn = db.connect().await.unwrap();
    let (tx, rx) = mpsc::channel();
    let app = web::account_shop(
        baskrel_storefront::catalogue::import(csv).unwrap(),
        "Local",
        true,
        db,
        1001,
        move |_, code| tx.send(code).unwrap(),
    )
    .unwrap();
    let first = login(&app, &rx, "register").await;
    let page = html(visit(&app, "/", &first, None).await).await;
    let add = format!("sku=mug&quantity=1&revision={}", revision(&page));
    visit(&app, "/cart/add", &first, Some(&add)).await;
    let checkout = html(visit(&app, "/checkout", &first, None).await).await;
    let confirm = format!("revision={}&pickup=morning&account=1", revision(&checkout));
    let order = visit(&app, "/checkout", &first, Some(&confirm)).await;
    assert_eq!(order.status(), 303);
    let path = order.headers()[header::LOCATION].to_str().unwrap();
    assert_eq!(visit(&app, path, &first, None).await.status(), 200);
    let mut tx = conn.begin().await.unwrap();
    let account = list_accounts(&mut tx, store, None, None, None, 2)
        .await
        .unwrap()
        .pop()
        .unwrap();
    let buyer = BuyerSession {
        store,
        account: account.account_id,
        revision: 1,
    };
    assert!(
        buyer_order(&mut tx, buyer, PurchaseRef::Id(1001))
            .await
            .unwrap()
            .is_some()
    );
    tx.commit().await.unwrap();
    let recovered = login(&app, &rx, "recover").await;
    assert!(!signed_in(&app, &first).await);
    assert!(signed_in(&app, &recovered).await);
    let mut tx = conn.begin().await.unwrap();
    block_account(
        &mut tx,
        store,
        buyer.account,
        2,
        None,
        1,
        account.created_at_ms + 60000,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(!signed_in(&app, &recovered).await);
    assert_eq!(
        visit(&app, "/account/orders", &recovered, None)
            .await
            .status(),
        303
    );
    assert_eq!(
        visit(&app, "/checkout", &recovered, Some(&confirm))
            .await
            .status(),
        409
    );
}

async fn tool(app: &Router, token: &str, command: serde_json::Value) -> Response {
    app.clone()
        .oneshot(
            Request::post("/assistant/history")
                .header(header::HOST, "localhost:4317")
                .header(header::ORIGIN, "http://localhost:4317")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(command.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "uses a disposable PostgreSQL cluster"]
async fn history_tools_require_passkey_consent_and_revoke_one_connection() {
    use serde_json::json;
    use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};
    let root = tempfile::tempdir().unwrap();
    let files = std::sync::Arc::new(tempfile::tempdir().unwrap());
    let csv = include_bytes!("legacy.csv");
    let db = baskrel_storefront::database::Database::open(root.path(), csv).unwrap();
    use sqlx::Connection;
    let mut conn = db.connect().await.unwrap();
    let store = db.core_store_id();
    let (tx, rx) = mpsc::channel();
    let mut accounts = Accounts::new(move |_, code| tx.send(code).unwrap());
    accounts.enable_assistants(&db, files.clone()).unwrap();
    let app = web::account_shop_with_accounts(
        baskrel_storefront::catalogue::import(csv).unwrap(),
        "Local",
        false,
        db,
        1001,
        accounts,
    )
    .unwrap();
    let ali = login(&app, &rx, "register").await;
    let mut tx = conn.begin().await.unwrap();
    let account =
        baskrel_customer_accounts_postgres::list_accounts(&mut tx, store, None, None, None, 1)
            .await
            .unwrap()
            .pop()
            .unwrap();
    tx.commit().await.unwrap();
    let sam = login_as(&app, &rx, "register", "sam").await;
    purchase(&app, &ali, "mug").await;
    purchase(&app, &sam, "pack").await;
    let page = html(visit(&app, "/account", &ali, None).await).await;
    assert!(page.contains("Connected assistants") && !page.contains("company.orders.read"));
    let origin = Url::parse("http://localhost:4317").unwrap();
    let mut key = SoftPasskey::new(true);
    let challenge = html(ceremony(&app, &ali, "enroll", json!({})).await).await;
    let response = key
        .do_registration(origin.clone(), serde_json::from_str(&challenge).unwrap())
        .unwrap();
    assert_eq!(
        ceremony(&app, &ali, "save", json!(response)).await.status(),
        204
    );
    let start = async |scope: &str| {
        ceremony(
            &app,
            &ali,
            "assistant",
            json!({"scope":scope,"revision":page.split_once("data-revision=\"").unwrap().1.split('"').next().unwrap()}),
        )
        .await
    };
    assert_eq!(start("company.orders.read").await.status(), 403);
    let mut tokens = vec![];
    for _ in 0..3 {
        let challenge = html(start("orders.read").await).await;
        let assertion = key
            .do_authentication(origin.clone(), serde_json::from_str(&challenge).unwrap())
            .unwrap();
        let issued = ceremony(&app, &ali, "approve", json!(assertion)).await;
        assert_eq!(issued.status(), 200);
        let grant = html(issued).await;
        assert_eq!(
            ceremony(&app, &ali, "approve", json!(assertion))
                .await
                .status(),
            403
        );
        let path = files.path().join(format!("assistant-{grant}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        let token = std::fs::read_to_string(path).unwrap();
        let active = html(visit(&app, "/account", &ali, None).await).await;
        assert!(active.contains(&format!("assistant-{grant}")) && !active.contains(&token));
        tokens.push((grant, token));
    }
    let (grant, token) = &tokens[0];
    let list = json!({"tool":"list"});
    let data = html(tool(&app, token, list.clone()).await).await;
    let page: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["orders"][0]["id"], 1001);
    let data = html(tool(&app, token, json!({"tool":"search","q":"Daypack"})).await).await;
    assert!(data.contains("\"total\":0"));
    for tool_name in ["status", "detail"] {
        for id in [1002, 9999] {
            assert_eq!(
                tool(&app, token, json!({"tool":tool_name,"id":id}))
                    .await
                    .status(),
                404
            );
        }
        let data = html(tool(&app, token, json!({"tool":tool_name,"id":1001})).await).await;
        assert!(
            data.contains("1001") && !data.contains("example.test") && !data.contains("customer")
        );
        if tool_name == "detail" {
            assert!(data.contains("Travel mug"));
        }
    }
    let revoke = async |who: &str| {
        let page = html(visit(&app, "/account", who, None).await).await;
        visit(
            &app,
            "/account/assistants/revoke",
            who,
            Some(&format!(
                "revision={}&grant={grant}",
                page.split_once("data-revision=\"")
                    .unwrap()
                    .1
                    .split('"')
                    .next()
                    .unwrap()
            )),
        )
        .await
        .status()
    };
    assert_eq!(revoke(&sam).await, 403);
    assert_eq!(revoke(&ali).await, 303);
    assert_eq!(tool(&app, token, list.clone()).await.status(), 403);
    let access = async |i: usize| tool(&app, &tokens[i].1, list.clone()).await.status();
    assert_eq!(access(1).await, 200);
    sqlx::query("UPDATE baskrel_customer.grants SET expires_ms=issued_ms WHERE id=$1")
        .bind(tokens[1].0.parse::<i64>().unwrap())
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(access(1).await, 403);
    assert_eq!(access(2).await, 200);
    let mut tx = conn.begin().await.unwrap();
    baskrel_customer_accounts_postgres::block_account(
        &mut tx,
        store,
        account.account_id,
        account.revision,
        None,
        1,
        std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as i64,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(access(2).await, 403);
}

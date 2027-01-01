use baskrel_storefront::{
    catalogue,
    database::Database,
    shop::{Cart, Shop},
};

#[tokio::test]
#[ignore = "uses disposable PostgreSQL"]
async fn checkout_rechecks_the_signed_in_buyer_and_commits_the_receipt_atomically() {
    use baskrel_customer_accounts_postgres as accounts;
    use baskrel_orders_postgres::{BuyerSession, PurchaseRef, buyer_order};
    use sqlx::Connection;

    let root = tempfile::tempdir().unwrap();
    let csv = include_bytes!("legacy.csv");
    let db = Database::open(root.path(), csv).unwrap();
    let store = db.core_store_id();
    let mut conn = db.connect().await.unwrap();
    let mut tx = conn.begin().await.unwrap();
    accounts::upsert_tier_def(
        &mut tx,
        store,
        accounts::TierDefInput {
            tier_key: "basic".into(),
            active: true,
            approval_required: false,
        },
        None,
        1,
        1,
    )
    .await
    .unwrap();
    for account_id in [1, 2] {
        accounts::register_account(
            &mut tx,
            store,
            &accounts::RegistrationInput {
                account_id,
                customer_id: account_id + 20,
                request_key: format!("buyer-{account_id}"),
                tier_key: "basic".into(),
                profile: Default::default(),
            },
            1,
            1,
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let buyer = BuyerSession {
        store,
        account: 1,
        revision: 1,
    };
    let other = BuyerSession {
        account: 2,
        ..buyer
    };
    let mut shop = Shop::new(catalogue::import(csv).unwrap());
    let mut cart = Cart::default();
    shop.add(&mut cart, "mug", 1).unwrap();
    for (pickup, session) in [
        (
            "morning",
            BuyerSession {
                revision: 2,
                ..buyer
            },
        ),
        ("invalid", buyer),
    ] {
        assert!(
            shop.checkout_with(&mut cart, |quote| db
                .record_for(1001, pickup, quote, Some(session))
                .map_err(|_| baskrel_storefront::shop::Error::Storage))
                .is_err()
        );
        assert_eq!(shop.stock("mug").unwrap().on_hand, 3);
        assert_eq!(cart.quantity("mug"), 1);
        assert!(db.receipt(db.catalogue(), 1001).unwrap().is_none());
    }
    let quote = shop.quote(&cart).unwrap();
    db.record_for(1001, "morning", &quote, Some(buyer)).unwrap();
    assert!(db.record_for(1001, "morning", &quote, Some(other)).is_err());
    db.record(1002, "morning", &quote).unwrap();
    let mut tx = conn.begin().await.unwrap();
    let reference = PurchaseRef::Number("1001");
    assert_eq!(
        buyer_order(&mut tx, buyer, reference)
            .await
            .unwrap()
            .unwrap()
            .gross_minor,
        1800
    );
    assert_eq!(buyer_order(&mut tx, other, reference).await.unwrap(), None);
    assert_eq!(
        buyer_order(&mut tx, buyer, PurchaseRef::Id(1002))
            .await
            .unwrap(),
        None
    );
}

#[test]
#[ignore = "uses the installed PostgreSQL server tools in a private temporary directory"]
fn orders_survive_edits_and_are_isolated_by_store() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("store with spaces");
    let fixture = include_bytes!("legacy.csv");
    let mut initial = catalogue::import(fixture).unwrap();
    let store;
    let original;
    {
        let db = Database::open(&root, fixture).unwrap();
        store = db.store_id();
        original = db.catalogue().to_owned();
        let count = db.restore(&mut initial).unwrap();
        assert_eq!(count, 1001);
        let mut cart = Cart::default();
        let shop = Shop::new(initial);
        shop.add(&mut cart, "mug", 1).unwrap();
        shop.add(&mut cart, "pack", 2).unwrap();
        let quote = shop.quote(&cart).unwrap();
        db.record(count, "morning", &quote).unwrap();
        assert!(db.record(count, "morning", &quote).is_err());
    }
    let dest = tmp.path().join("new name");
    std::fs::rename(root, &dest).unwrap();
    let mut products = catalogue::import(fixture).unwrap();
    {
        let db = Database::open(&tmp.path().join("independent"), fixture).unwrap();
        assert_ne!(db.store_id(), store);
        assert!(db.receipt(&original, 1001).unwrap().is_none());
        assert_eq!(db.restore(&mut products).unwrap(), 1001);
        assert_eq!(products[0].on_hand, 3);
    }
    let edited = include_str!("legacy.csv").replace("Travel mug", "New mug");
    for _ in 0..2 {
        let db = Database::open(&dest, edited.as_bytes()).unwrap();
        assert_eq!(db.store_id(), store);
        let order = db.receipt(&original, 1001).unwrap().unwrap();
        assert_eq!(order.total_cents, 15400);
        assert_eq!(order.lines[0].name, "Travel mug");
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                use sqlx::Connection;
                let mut conn = db.connect().await.unwrap();
                let mut tx = conn.begin().await.unwrap();
                let labels = baskrel_orders_postgres::purchase_labels(&mut tx, 1001, 0)
                    .await
                    .unwrap();
                assert_eq!(labels[0].1.name, "Travel mug");
            });
        assert!(db.record(1001, "morning", &order).is_err());
        let mut edited_products = catalogue::import(edited.as_bytes()).unwrap();
        assert_eq!(db.restore(&mut edited_products).unwrap(), 1002);
        assert_eq!(edited_products[0].on_hand, 2);
    }
    {
        let db = Database::open(&dest, b"").unwrap();
        assert_eq!(db.restore(&mut []).unwrap(), 1002);
    }
    let db = Database::open(&dest, fixture).unwrap();
    assert_eq!(db.restore(&mut products).unwrap(), 1002);
    let restored = Shop::new(products);
    assert_eq!(restored.stock("mug").unwrap().online, 2);
    assert_eq!(restored.stock("pack").unwrap().online, 4);
}

use baskrel_storefront::{
    catalogue,
    database::Database,
    shop::{Cart, Shop},
};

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

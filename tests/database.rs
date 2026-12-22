use baskrel_storefront::{
    catalogue,
    database::Database,
    shop::{Cart, Shop},
};

#[test]
#[ignore = "uses the installed PostgreSQL server tools in a private temporary directory"]
fn orders_survive_restart_and_are_isolated_by_catalogue() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("store with spaces");
    let fixture = include_bytes!("legacy.csv");
    let mut initial = catalogue::import(fixture).unwrap();
    {
        let db = Database::open(&root, fixture).unwrap();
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
        let db = Database::open(&dest, b"another catalogue").unwrap();
        assert_eq!(db.restore(&mut products).unwrap(), 1001);
        assert_eq!(products[0].on_hand, 3);
    }
    let db = Database::open(&dest, fixture).unwrap();
    assert_eq!(db.restore(&mut products).unwrap(), 1002);
    let restored = Shop::new(products);
    assert_eq!(restored.stock("mug").unwrap().online, 2);
    assert_eq!(restored.stock("pack").unwrap().online, 4);
}

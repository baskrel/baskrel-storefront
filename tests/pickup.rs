use baskrel_storefront::catalogue::Product;
use baskrel_storefront::shop::{Cart, Error, Shop};

fn item(sku: &str, price_cents: i64, on_hand: u32) -> Product {
    Product {
        sku: sku.into(),
        name: sku.into(),
        category: "Outdoors".into(),
        description: String::new(),
        price_cents,
        on_hand,
        in_stock: true,
        reserve_one: sku == "mug",
    }
}

#[test]
fn each_shopper_gets_exact_totals_but_the_last_mug_stays_at_the_counter() {
    let mut disabled = item("display", 500, 4);
    disabled.in_stock = false;
    let shop = Shop::new(vec![
        item("mug", 1800, 3),
        item("bottle", 2850, 8),
        disabled,
    ]);
    let mut cart = Cart::default();
    assert_eq!(shop.add(&mut cart, "display", 1), Err(Error::Unavailable));
    assert_eq!(shop.add(&mut cart, "mug", 0), Err(Error::InvalidQuantity));
    shop.add(&mut cart, "mug", 2).unwrap();
    assert_eq!(shop.add(&mut cart, "mug", 1), Err(Error::Unavailable));
    shop.add(&mut cart, "bottle", 1).unwrap();
    let quote = shop.quote(&cart).unwrap();
    assert_eq!(quote.total_cents, 6450);
    assert_eq!(quote.units, 3);
    assert_eq!(shop.stock("mug").unwrap().online, 2, "a cart is not a hold");
    shop.update(&mut cart, "mug", 1).unwrap();
    shop.update(&mut cart, "bottle", 0).unwrap();
    assert_eq!(shop.quote(&cart).unwrap().total_cents, 1800);
}

#[test]
fn checkout_rechecks_every_line_before_changing_any_stock() {
    let mut shop = Shop::new(vec![item("bottle", 2850, 4), item("mug", 1800, 3)]);
    let mut first = Cart::default();
    let mut second = Cart::default();
    shop.add(&mut first, "mug", 2).unwrap();
    shop.add(&mut second, "bottle", 1).unwrap();
    shop.add(&mut second, "mug", 1).unwrap();
    let order = shop.checkout(&mut first).unwrap();
    assert_eq!(order.total_cents, 3600);
    assert_eq!(shop.quote(&first).unwrap().units, 0);
    assert_eq!(shop.checkout(&mut first).unwrap_err(), Error::EmptyCart);
    assert_eq!(shop.checkout(&mut second).unwrap_err(), Error::Unavailable);
    assert_eq!(shop.stock("bottle").unwrap().on_hand, 4);
    assert_eq!(shop.stock("mug").unwrap().on_hand, 1);
    let remaining = shop.quote(&second).unwrap();
    assert_eq!(remaining.units, 2);
    assert!(!remaining.available);
    shop.update(&mut second, "mug", 0).unwrap();
    let fixed = shop.checkout(&mut second).unwrap();
    assert_eq!(fixed.total_cents, 2850);
    assert_eq!(shop.stock("bottle").unwrap().on_hand, 3);
    assert_eq!(fixed.lines[0].sku, "bottle");
}

#[test]
fn a_total_overflow_leaves_the_previous_cart_usable() {
    let shop = Shop::new(vec![
        item("one", i64::from(i32::MAX), u32::MAX),
        item("two", i64::from(i32::MAX), u32::MAX),
    ]);
    let mut cart = Cart::default();
    shop.add(&mut cart, "one", u32::MAX).unwrap();
    assert_eq!(shop.add(&mut cart, "two", u32::MAX), Err(Error::Overflow));
    assert_eq!(shop.quote(&cart).unwrap().lines.len(), 1);
    shop.update(&mut cart, "one", 0).unwrap();
    assert_eq!(shop.quote(&cart).unwrap().units, 0);
}

#[test]
fn storage_failure_keeps_the_whole_cart_retryable() {
    let mut shop = Shop::new(vec![item("pack", 1300, 1)]);
    let mut cart = Cart::default();
    shop.add(&mut cart, "pack", 1).unwrap();
    assert_eq!(
        shop.checkout_with(&mut cart, |_| Err(Error::Storage))
            .unwrap_err(),
        Error::Storage
    );
    assert_eq!(shop.stock("pack").unwrap().online, 1);
    assert_eq!(shop.checkout(&mut cart).unwrap().total_cents, 1300);
}

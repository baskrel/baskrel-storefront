//! The shared page context and the data specific to each HTML view.
use crate::{
    assets,
    catalogue::Product,
    dev,
    session::Session,
    shop::{Error, Shop, Stock},
};
use axum::http::StatusCode;
use minijinja::{Environment, context};

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Search {
    q: String,
    category: String,
}

impl Search {
    fn matches(&self, product: &Product, query: &str) -> bool {
        (self.category.is_empty() || self.category == product.category)
            && (product.name.to_lowercase().contains(query)
                || product.sku.to_lowercase().contains(query))
    }
}

#[derive(Serialize)]
struct Listing<'a> {
    #[serde(flatten)]
    stock: Stock<'a>,
    category: &'a str,
    remaining: u32,
}

fn listing<'a>(product: &'a Product, session: &Session) -> Listing<'a> {
    let mut stock = product.stock();
    stock.unit_price_cents = session.cart.price(stock.unit_price_cents);
    Listing {
        remaining: stock
            .online
            .saturating_sub(session.cart.quantity(&product.sku)),
        category: &product.category,
        stock,
    }
}

pub enum Page {
    Account(minijinja::Value),
    Purchase(minijinja::Value),
    Catalogue(Search),
    Product(String),
    Cart,
    Checkout { guest: bool, tracking: bool },
    Receipt(u64, Option<baskrel_orders_postgres::BuyerSession>),
}

pub const TEMPLATES: &[(&str, &str)] = &[
    ("account.html", include_str!("../templates/account.html")),
    ("purchase.html", include_str!("../templates/purchase.html")),
    ("base.html", include_str!("../templates/base.html")),
    (
        "catalogue.html",
        include_str!("../templates/catalogue.html"),
    ),
    ("product.html", include_str!("../templates/product.html")),
    ("cart.html", include_str!("../templates/cart.html")),
    ("checkout.html", include_str!("../templates/checkout.html")),
    ("summary.html", include_str!("../templates/summary.html")),
    ("receipt.html", include_str!("../templates/receipt.html")),
];

pub struct Views {
    accounts: bool,
    name: String,
    embedded: Option<Environment<'static>>,
}

pub fn templates(dev: bool, name: &str, accounts: bool) -> Views {
    let embedded = (!dev).then(|| {
        let mut env = environment();
        for &(name, source) in TEMPLATES {
            env.add_template(name, source)
                .expect("valid embedded template");
        }
        env
    });
    Views {
        accounts,
        name: name.to_owned(),
        embedded,
    }
}

pub fn environment() -> Environment<'static> {
    let mut env = Environment::new();
    env.add_filter("art", assets::illustration);
    env.add_filter("cad", |cents: i64| {
        let sign = if cents < 0 { "−" } else { "" };
        let n = cents.unsigned_abs();
        format!("{sign}${}.{:02}", n / 100, n % 100)
    });
    env
}

pub fn render(
    views: &Views,
    page: Page,
    shop: &Shop,
    session: &Session,
) -> Result<(StatusCode, String), Error> {
    let cart = shop.quote(&session.cart)?;
    let shared = context! { cart, company=>session.company.map(|c|c.id),history_only=>session.company.is_some_and(|c|c.purchase.is_none()), revision => session.revision, shop_name => &views.name, accounts => views.accounts, signed_in => session.buyer.is_some() };
    let (name, data) = match page {
        Page::Account(account) => ("account.html", context! {..account,..shared}),
        Page::Purchase(data) => ("purchase.html", context! {..data,..shared}),
        Page::Catalogue(search) => {
            let query = search.q.trim().to_lowercase();
            let categories: BTreeSet<_> =
                shop.products().iter().map(|item| &item.category).collect();
            let products: Vec<_> = shop
                .products()
                .iter()
                .filter(|item| search.matches(item, &query))
                .map(|item| listing(item, session))
                .collect();
            (
                "catalogue.html",
                context! {products, categories, search, ..shared},
            )
        }
        Page::Product(sku) => {
            let product = shop.product(&sku)?;
            (
                "product.html",
                context! {item => listing(product, session), description => &product.description, ..shared},
            )
        }
        Page::Cart => ("cart.html", shared),
        Page::Checkout { .. } if cart.lines.is_empty() => return Err(Error::EmptyCart),
        Page::Checkout { guest, tracking } => {
            ("checkout.html", context! {guest,tracking, ..shared})
        }
        Page::Receipt(number, buyer) => {
            let order = session
                .receipt
                .as_ref()
                .filter(|receipt| receipt.number == number && receipt.matches(buyer))
                .ok_or(Error::UnknownItem)?;
            ("receipt.html", context! { order, ..shared })
        }
    };
    let Some(templates) = &views.embedded else {
        return Ok(dev::render(name, data));
    };
    let template = templates.get_template(name).expect("registered template");
    Ok((
        StatusCode::OK,
        template.render(data).expect("valid page context"),
    ))
}

pub(crate) fn units(n: i64) -> String {
    if n % 1000 == 0 {
        return (n / 1000).to_string();
    }
    format!("{}.{:03}", n / 1000, n % 1000)
        .trim_end_matches('0')
        .to_string()
}

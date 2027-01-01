//! Store policy and cart math, independent of HTTP and the CSV format.
use crate::catalogue::Product;
use baskrel_catalog::{Availability, StockStatus};
use baskrel_values::{Money, Quantity, Rounding};
use serde::Serialize;
use std::collections::BTreeMap;

pub struct Shop {
    products: Vec<Product>,
}

#[derive(Default, Clone)]
pub struct Cart {
    pub(crate) purchase: Option<baskrel_companies::Purchase>,
    items: BTreeMap<String, u32>,
}

impl Cart {
    pub(crate) fn price(&self, cents: i64) -> i64 {
        // Demo agreements 1 and 2: 10% and 20% off, half up per unit.
        let percent = match self.purchase.and_then(|p| p.terms()).map(|t| t.id) {
            Some(1) => 90,
            Some(2) => 80,
            _ => 100,
        };
        ((i128::from(cents) * percent + 50) / 100) as i64
    }
    pub fn quantity(&self, sku: &str) -> u32 {
        self.items.get(sku).copied().unwrap_or(0)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidEmail,
    Stale,
    EmptyCart,
    UnknownItem,
    InvalidQuantity,
    Unavailable,
    Overflow,
    Storage,
}

#[derive(Serialize)]
pub struct Stock<'a> {
    pub sku: &'a str,
    pub product: &'a str,
    pub currency: &'static str,
    pub unit_price_cents: i64,
    pub on_hand: u32,
    pub online: u32,
    pub walk_ins: u32,
}

impl Product {
    pub fn stock(&self) -> Stock<'_> {
        // Keep one demo item at the counter. A stock flag can still block the offer.
        let walk_ins = u32::from(self.reserve_one && self.on_hand > 0);
        let offer = Availability {
            stock: if self.in_stock && self.on_hand > 0 {
                StockStatus::InStock
            } else {
                StockStatus::OutOfStock
            },
            restriction: (self.on_hand <= walk_ins).then_some("Held at the counter"),
        };
        Stock {
            sku: &self.sku,
            product: &self.name,
            currency: "CAD",
            unit_price_cents: self.price_cents,
            on_hand: self.on_hand,
            online: if offer.effective_status() == StockStatus::InStock {
                self.on_hand - walk_ins
            } else {
                0
            },
            walk_ins,
        }
    }
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Line {
    pub sku: String,
    pub name: String,
    pub quantity: u32,
    pub online: u32,
    pub subtotal_cents: i64,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Quote {
    pub lines: Vec<Line>,
    pub available: bool,
    pub units: u64,
    pub total_cents: i64,
}

impl Shop {
    pub fn new(products: Vec<Product>) -> Self {
        Self { products }
    }

    pub fn products(&self) -> &[Product] {
        &self.products
    }

    pub(crate) fn product(&self, sku: &str) -> Result<&Product, Error> {
        self.products
            .iter()
            .find(|p| p.sku == sku)
            .ok_or(Error::UnknownItem)
    }

    pub fn stock(&self, sku: &str) -> Result<Stock<'_>, Error> {
        Ok(self.product(sku)?.stock())
    }

    pub fn add(&self, cart: &mut Cart, sku: &str, qty: u32) -> Result<(), Error> {
        if qty == 0 {
            return Err(Error::InvalidQuantity);
        }
        let current = cart.quantity(sku);
        self.update(cart, sku, current.checked_add(qty).ok_or(Error::Overflow)?)
    }

    pub fn update(&self, cart: &mut Cart, sku: &str, qty: u32) -> Result<(), Error> {
        if qty > self.stock(sku)?.online {
            return Err(Error::Unavailable);
        }
        if qty == 0 {
            cart.items.remove(sku);
        } else {
            // Reject a multi-line overflow before committing this change.
            let mut proposed = cart.clone();
            proposed.items.insert(sku.into(), qty);
            self.quote(&proposed)?;
            *cart = proposed;
        }
        Ok(())
    }

    pub fn quote(&self, cart: &Cart) -> Result<Quote, Error> {
        let mut lines = Vec::new();
        let mut total = Money::from_minor(0, "CAD");
        for (sku, &qty) in &cart.items {
            let product = self.product(sku)?;
            let amount = Money::from_minor(cart.price(product.price_cents), "CAD")
                .per(sku)
                .total(
                    Quantity::from_thousandths(i64::from(qty) * 1000, sku),
                    Rounding::Exact,
                )
                .map_err(|_| Error::Overflow)?;
            total = total.checked_add(amount).map_err(|_| Error::Overflow)?;
            lines.push(Line {
                sku: sku.clone(),
                name: product.name.clone(),
                quantity: qty,
                online: product.stock().online,
                subtotal_cents: amount.minor,
            });
        }
        Ok(Quote {
            available: lines.iter().all(|line| line.quantity <= line.online),
            lines,
            units: cart.items.values().map(|&n| u64::from(n)).sum(),
            total_cents: total.minor,
        })
    }

    pub fn checkout(&mut self, cart: &mut Cart) -> Result<Quote, Error> {
        self.checkout_with(cart, |_| Ok(()))
    }

    pub fn checkout_with(
        &mut self,
        cart: &mut Cart,
        save: impl FnOnce(&Quote) -> Result<(), Error>,
    ) -> Result<Quote, Error> {
        let quote = self.quote(cart)?;
        if quote.lines.is_empty() {
            return Err(Error::EmptyCart);
        }
        if !quote.available {
            return Err(Error::Unavailable);
        }
        save(&quote)?;
        // All lines passed together. No fallible operation remains before clearing the cart.
        for product in &mut self.products {
            if let Some(qty) = cart.items.get(&product.sku) {
                product.on_hand -= qty;
            }
        }
        cart.items.clear();
        Ok(quote)
    }
}

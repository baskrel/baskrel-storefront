//! A single-process demo. Each browser gets a cart and its most recent receipt.
use crate::shop::{Cart, Error, Quote, Shop};
use baskrel_orders_postgres::BuyerSession;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use uuid::Uuid;

pub struct Session {
    pub company: Option<crate::accounts::Selection>,
    parked: std::collections::HashMap<Option<(u64, u64)>, Cart>,
    pub(crate) continuation: Option<crate::accounts::Continuation>,
    pub signed_in_at: Option<tokio::time::Instant>,
    pub buyer: Option<crate::accounts::Buyer>,
    pub cart: Cart,
    pub revision: Uuid,
    pub receipt: Option<Receipt>,
}

impl Default for Session {
    fn default() -> Self {
        // Old tabs must stay stale even if a restart creates a new cart with the same edits.
        Self {
            company: None,
            parked: Default::default(),
            continuation: None,
            signed_in_at: None,
            buyer: None,
            cart: Cart::default(),
            revision: Uuid::new_v4(),
            receipt: None,
        }
    }
}

pub enum Action {
    Add,
    Set,
}

#[derive(Deserialize)]
pub struct Change {
    pub sku: String,
    pub quantity: u32,
    pub revision: Uuid,
}

#[derive(Deserialize, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Pickup {
    Morning,
    Afternoon,
}

#[derive(Deserialize)]
pub struct Confirmation {
    pub revision: Uuid,
    pub pickup: Pickup,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub tracking: bool,
}

#[derive(Serialize)]
pub struct Receipt {
    pub number: u64,
    pub quote: Quote,
    pub pickup: Pickup,
    revision: Uuid,
    #[serde(skip)]
    buyer: Option<BuyerSession>,
    #[serde(skip)]
    guest_request: ([u8; 32], bool),
}

impl Receipt {
    pub fn matches(&self, buyer: Option<BuyerSession>) -> bool {
        let key = |s: BuyerSession| (s.store, s.account, s.revision);
        self.buyer.map(key) == buyer.map(key)
    }
}

impl Session {
    pub(crate) fn unexpired(&self) -> bool {
        self.signed_in_at
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(8 * 3600))
    }

    pub fn select(&mut self, company: Option<crate::accounts::Selection>) {
        let key = |c: crate::accounts::Selection| (c.id, c.member);
        self.parked
            .insert(self.company.map(key), std::mem::take(&mut self.cart));
        self.cart = self.parked.remove(&company.map(key)).unwrap_or_default();
        self.company = company;
        self.cart.purchase = company.and_then(|c| c.purchase);
        self.continuation = None;
        self.receipt = None;
        self.revision = Uuid::new_v4();
    }
    pub fn context(&self, buyer: BuyerSession) -> baskrel_orders_postgres::BuyerContext {
        match self.company {
            Some(c) if c.reviewer => buyer.company_orders(c.id, c.member),
            Some(c) => buyer.company(c.id, c.member),
            None => buyer.into(),
        }
    }
    pub fn change(&mut self, shop: &Shop, form: Change, action: Action) -> Result<(), Error> {
        if self.revision != form.revision {
            return Err(Error::Stale);
        }
        match action {
            Action::Add => shop.add(&mut self.cart, &form.sku, form.quantity)?,
            Action::Set => shop.update(&mut self.cart, &form.sku, form.quantity)?,
        }
        self.revision = Uuid::new_v4();
        Ok(())
    }

    pub fn confirm(
        &mut self,
        shop: &mut Shop,
        form: Confirmation,
        next: &mut u64,
        buyer: Option<BuyerSession>,
        save: impl FnOnce(&Quote) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        let guest_request = (
            Sha256::digest(form.email.trim().to_ascii_lowercase()).into(),
            form.tracking,
        );
        if let Some(last) = &self.receipt
            && form.revision == last.revision
            && form.pickup == last.pickup
            && last.guest_request == guest_request
            && last.matches(buyer)
        {
            return Ok(last.number);
        }
        if self.revision != form.revision {
            return Err(Error::Stale);
        }
        let quote = shop.checkout_with(&mut self.cart, save)?;
        let number = *next;
        self.receipt = Some(Receipt {
            buyer,
            guest_request,
            number,
            quote,
            pickup: form.pickup,
            revision: self.revision,
        });
        *next += 1;
        self.revision = Uuid::new_v4();
        Ok(number)
    }
}

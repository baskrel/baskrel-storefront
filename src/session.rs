//! A single-process demo. Each browser gets a cart and its most recent receipt.
use crate::shop::{Cart, Error, Quote, Shop};
use serde::{Deserialize, Serialize};

use uuid::Uuid;

pub struct Session {
    pub cart: Cart,
    pub revision: Uuid,
    pub receipt: Option<Receipt>,
}

impl Default for Session {
    fn default() -> Self {
        // Old tabs must stay stale even if a restart creates a new cart with the same edits.
        Self {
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
}

#[derive(Serialize)]
pub struct Receipt {
    pub number: u64,
    pub quote: Quote,
    pub pickup: Pickup,
    revision: Uuid,
}

impl Session {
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
        save: impl FnOnce(&Quote) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        if let Some(last) = &self.receipt
            && form.revision == last.revision
            && form.pickup == last.pickup
        {
            return Ok(last.number);
        }
        if self.revision != form.revision {
            return Err(Error::Stale);
        }
        let quote = shop.checkout_with(&mut self.cart, save)?;
        let number = *next;
        self.receipt = Some(Receipt {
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

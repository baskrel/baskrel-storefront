//! The project contract shared with the generator and agent diagnostics.
use crate::{
    catalogue::{self, Product},
    shop::{Cart, Shop},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
    pub catalogue: String,
    pub headless: bool,
}

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

pub fn inspect(bytes: &[u8]) -> Result<(Vec<Product>, Value), String> {
    let info = catalogue::inspect(bytes)?;
    let skipped: Vec<_> = info
        .skipped
        .iter()
        .map(|s| json!({"row":s.row,"reason":s.reason}))
        .collect();
    let summary = json!({"ok":true,"products":info.products.len(),"rows":info.rows,"parents":info.parents,"variations":info.variations,"sale_prices":info.sale_prices,"skipped":skipped,"simulated_stock":info.simulated_stock});
    Ok((info.products, summary))
}

impl Project {
    pub fn load() -> Result<Self, String> {
        let file = Path::new("baskrel.toml");
        if !file.try_exists().map_err(|e| e.to_string())? {
            if Path::new("local/products.csv")
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                return Err(
                    "Found local/products.csv. Configure the catalogue in baskrel.toml.".into(),
                );
            }
            return Ok(Self {
                name: "Baskrel Supply".into(),
                catalogue: "demo".into(),
                headless: false,
            });
        }
        let source =
            fs::read_to_string(file).map_err(|e| format!("Cannot read baskrel.toml: {e}"))?;
        let config: Self =
            toml::from_str(&source).map_err(|e| format!("Invalid baskrel.toml: {e}"))?;
        if config.name.trim().is_empty() {
            return Err("Set a store name in baskrel.toml".into());
        }
        Ok(config)
    }

    pub fn source(&self) -> Result<Vec<u8>, String> {
        match self.catalogue.as_str() {
            "demo" => Ok(catalogue::DEMO.to_vec()),
            "empty" => Ok(vec![]),
            "local/products.csv" => {
                for path in ["local", "local/products.csv"] {
                    if Path::new(path).is_symlink() {
                        return Err(format!("Refusing symlink at {path}"));
                    }
                }
                let bytes = read(Path::new(&self.catalogue))?;
                if bytes.is_empty() {
                    return Err(
                        "Empty local/products.csv. Check the import or choose an empty project."
                            .into(),
                    );
                }
                Ok(bytes)
            }
            _ => Err("Set catalogue in baskrel.toml to demo, empty, or local/products.csv".into()),
        }
    }
}

/// Run checkout on an isolated copy. Never reserve stock or write an order.
pub fn checkout_probe(products: &[Product]) -> Result<&'static str, String> {
    let Some(item) = products.iter().find(|p| p.stock().online > 0) else {
        return Ok("no_stock");
    };
    let mut cart = Cart::default();
    let mut shop = Shop::new(products.to_vec());
    shop.add(&mut cart, &item.sku, 1)
        .map_err(|e| format!("Cart probe failed: {e:?}"))?;
    let order = shop
        .checkout(&mut cart)
        .map_err(|e| format!("Checkout probe failed: {e:?}"))?;
    if order.total_cents != item.price_cents
        || shop.stock(&item.sku).map(|s| s.on_hand + 1) != Ok(item.on_hand)
    {
        return Err("Checkout changed the wrong total or stock count".into());
    }
    Ok("passed")
}

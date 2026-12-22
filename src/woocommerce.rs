//! Adapt the bundled WooCommerce sample to physical pickup. Custom imports
//! must supply actual stock and never inherit this demo's simulated quantities.
use super::{ImportReport, Product, Row, SkippedRow};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Sample {
    categories: HashMap<String, String>,
}

impl Sample {
    pub(super) fn product(
        &mut self,
        mut source: Row,
        row: usize,
        report: &mut ImportReport,
    ) -> Result<Option<Product>, &'static str> {
        let skip = match source.kind.as_str() {
            "simple, downloadable, virtual" => Some("Digital download has no pickup item"),
            "grouped" => Some("Group links existing products without its own price"),
            "external" => Some("External item uses a different checkout"),
            _ => None,
        };
        if let Some(reason) = skip {
            report.skipped.push(SkippedRow { row, reason });
            return Ok(None);
        }

        // In the pinned file parents precede their variations. Keep each priced
        // child SKU instead of generating combinations the file never offers.
        match source.kind.as_str() {
            "variable" => {
                self.categories.insert(source.sku, source.category);
                report.parents += 1;
                return Ok(None);
            }
            "variation" => {
                source.category = self
                    .categories
                    .get(&source.parent)
                    .ok_or("missing visible variation parent")?
                    .clone();
                if source.description.is_empty() {
                    source.description = variant_description(&source);
                }
                source.kind = "simple".into();
                report.variations += 1;
            }
            "simple" => {}
            _ => return Err("unsupported sample product type"),
        }

        if let Some((_, leaf)) = source.category.rsplit_once('>') {
            source.category = leaf.trim().into();
        }
        if !source.sale_price.is_empty() {
            source.price = std::mem::take(&mut source.sale_price);
            report.sale_prices += 1;
        }
        // Empty Stock means untracked inventory, not a physical count.
        if source.stock.is_empty() && source.in_stock == "1" {
            source.stock = "3".into();
            report.simulated_stock += 1;
        }
        let mut item = source.product()?;
        item.reserve_one = item.sku == "woo-beanie";
        Ok(Some(item))
    }
}

fn variant_description(source: &Row) -> String {
    [
        (source.attribute_1.as_str(), source.value_1.as_str()),
        (source.attribute_2.as_str(), source.value_2.as_str()),
    ]
    .into_iter()
    .filter(|(name, value)| !name.is_empty() && !value.is_empty())
    .map(|(name, value)| format!("{name} — {value}"))
    .collect::<Vec<_>>()
    .join(" · ")
}

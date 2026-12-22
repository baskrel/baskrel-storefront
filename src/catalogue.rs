use serde::Deserialize;
use std::collections::HashSet;

#[path = "woocommerce.rs"]
mod woocommerce;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub sku: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub price_cents: i64,
    pub on_hand: u32,
    pub in_stock: bool,
    pub reserve_one: bool,
}

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "Attribute 1 name", default)]
    attribute_1: String,
    #[serde(rename = "Attribute 1 value(s)", default)]
    value_1: String,
    #[serde(rename = "Attribute 2 name", default)]
    attribute_2: String,
    #[serde(rename = "Attribute 2 value(s)", default)]
    value_2: String,
    #[serde(rename = "Parent", default)]
    parent: String,
    #[serde(rename = "Type")]
    kind: String,
    #[serde(rename = "Sale price", default)]
    sale_price: String,
    #[serde(rename = "Backorders allowed?", default)]
    backorders: String,
    #[serde(rename = "Sold individually?", default)]
    individual: String,
    #[serde(rename = "Published")]
    published: String,
    #[serde(rename = "Visibility in catalog")]
    visibility: String,
    #[serde(rename = "SKU")]
    sku: String,
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Categories")]
    category: String,
    #[serde(rename = "Short description")]
    description: String,
    #[serde(rename = "Regular price")]
    price: String,
    #[serde(rename = "Stock")]
    stock: String,
    #[serde(rename = "In stock?")]
    in_stock: String,
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn cents(price: &str) -> Option<i64> {
    let (whole, fraction) = price.split_once('.').unwrap_or((price, "00"));
    if !digits(whole) || !digits(fraction) || fraction.len() > 2 {
        return None;
    }
    // Any i32 cent price times a u32 stock count fits in an i64 line total.
    let units = whole.parse::<i32>().ok()?;
    let minor = fraction.parse::<i32>().ok()? * if fraction.len() == 1 { 10 } else { 1 };
    units.checked_mul(100)?.checked_add(minor).map(i64::from)
}

fn valid_sku(sku: &str) -> bool {
    let mut bytes = sku.bytes();
    sku.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl Row {
    fn check_offer(&self) -> Result<(), &'static str> {
        if self.kind != "simple" {
            return Err("only simple products are supported");
        }
        if !self.sale_price.is_empty() {
            return Err("Sale price is unsupported");
        }
        if !matches!(self.backorders.as_str(), "" | "0") {
            return Err("backorders are unsupported");
        }
        if !matches!(self.individual.as_str(), "" | "0") {
            return Err("Sold individually? is unsupported");
        }
        if !valid_sku(&self.sku) {
            return Err(
                "use 1–64 ASCII letters, digits, - or _ for SKU, starting with a letter or digit",
            );
        }
        if self.name.is_empty() {
            return Err("missing Name");
        }
        if self.category.is_empty() || self.category.contains([',', '>']) {
            return Err("expected one top-level category");
        }
        Ok(())
    }

    fn restriction(&self) -> Result<Option<&'static str>, &'static str> {
        // This shop lists every item in both the catalogue and search.
        match (self.published.as_str(), self.visibility.as_str()) {
            ("1", "visible") => Ok(None),
            ("-1", _) => Ok(Some("Draft product")),
            ("0", _) => Ok(Some("Private product")),
            ("1", "hidden") => Ok(Some("Hidden from the catalogue and search")),
            ("1", "catalog") => Ok(Some("Catalogue only")),
            ("1", "search") => Ok(Some("Search only")),
            ("1", _) => Err("invalid Visibility in catalog"),
            _ => Err("invalid Published flag"),
        }
    }

    fn product(self) -> Result<Product, &'static str> {
        self.check_offer()?;
        if !digits(&self.stock) {
            return Err("expected a nonnegative integer for Stock");
        }
        Ok(Product {
            sku: self.sku,
            name: self.name,
            category: self.category,
            description: self.description,
            price_cents: cents(&self.price).ok_or(
                "expected Regular price from 0 to 21474836.47 with at most two decimal places",
            )?,
            on_hand: self.stock.parse().map_err(|_| "invalid Stock")?,
            reserve_one: false,
            in_stock: match self.in_stock.as_str() {
                "1" => true,
                "0" => false,
                _ => return Err("expected 0 or 1 for In stock?"),
            },
        })
    }
}

// The csv reader accepts an unterminated quoted field. A truncated description
// could then swallow the next (possibly private) listing.
fn check_quotes(bytes: &[u8]) -> Result<(), String> {
    enum Field {
        Start,
        Text,
        Quoted,
        Closed,
    }
    use Field::*;
    let mut field = Start;
    let mut line = 1usize;
    for &byte in bytes {
        field = match (field, byte) {
            (Start | Closed, b'"') => Quoted,
            (Quoted, b'"') => Closed,
            (Quoted, _) => Quoted,
            (_, b',' | b'\r' | b'\n') => Start,
            (Closed, _) | (Text, b'"') => return Err(format!("CSV line {line}: misplaced quote")),
            _ => Text,
        };
        if byte == b'\n' {
            line += 1;
        }
    }
    if matches!(field, Quoted) {
        return Err(format!("CSV line {line}: unterminated quoted field"));
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub struct SkippedRow {
    pub row: usize,
    pub reason: &'static str,
}

#[derive(Debug, Default)]
pub struct ImportReport {
    pub rows: usize,
    pub products: Vec<Product>,
    pub parents: usize,
    pub variations: usize,
    pub sale_prices: usize,
    pub simulated_stock: usize,
    pub skipped: Vec<SkippedRow>,
}

pub const DEMO: &[u8] = include_bytes!("../fixtures/woocommerce-products.csv");

pub fn demo() -> Result<Vec<Product>, String> {
    import(DEMO)
}

pub fn import(bytes: &[u8]) -> Result<Vec<Product>, String> {
    Ok(inspect(bytes)?.products)
}

/// Validate the complete batch before exposing inventory. Only the bundled
/// sample may simulate stock, even if a custom file reuses a sample SKU.
pub fn inspect(bytes: &[u8]) -> Result<ImportReport, String> {
    let mut sample = (bytes == DEMO).then(woocommerce::Sample::default);
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    check_quotes(bytes)?;
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(bytes);
    let mut report = ImportReport::default();
    let mut skus = HashSet::new();
    for (index, record) in reader.deserialize::<Row>().enumerate() {
        let row = index + 2;
        report.rows += 1;
        let record = record.map_err(|error| format!("CSV row {row}: {error}"))?;
        let row_error = |reason: &str| format!("CSV row {row}: {reason}");
        if let Some(reason) = record.restriction().map_err(row_error)? {
            report.skipped.push(SkippedRow { row, reason });
            continue;
        }
        let offer = match &mut sample {
            Some(sample) => sample.product(record, row, &mut report),
            None => record.product().map(Some),
        };
        let Some(product) = offer.map_err(row_error)? else {
            continue;
        };
        if !skus.insert(product.sku.to_ascii_lowercase()) {
            return Err(format!("CSV row {row}: duplicate SKU"));
        }
        report.products.push(product);
    }
    if report.rows == 0 {
        return Err("expected a WooCommerce header and product rows".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "Type,SKU,Name,Published,Visibility in catalog,Short description,In stock?,Stock,Regular price,Categories";
    const MUG: &str = "simple,mug,Mug,1,visible,Enamel,1,3,18.00,Drinkware";

    #[test]
    fn reads_quoted_utf8_and_keeps_a_stock_hold_distinct_from_physical_units() {
        let csv = format!(
            "\u{feff}{HEADER},ID\r\n\
             simple,Cup-2,\"Tasse, café\",1,visible,\"8 \"\"oz\"\"\nbleue\",0,4,28.5,Drinkware,42\r\n\
             {MUG},43"
        );
        let products = import(csv.as_bytes()).unwrap();
        assert_eq!(products.len(), 2);
        assert_eq!(
            products[0],
            Product {
                sku: "Cup-2".into(),
                name: "Tasse, café".into(),
                category: "Drinkware".into(),
                description: "8 \"oz\"\nbleue".into(),
                price_cents: 2850,
                on_hand: 4,
                in_stock: false,
                reserve_one: false,
            }
        );
        assert_eq!(products[1].price_cents, 1800);
        assert!(products[1].in_stock);
    }

    #[test]
    fn publishes_only_listings_allowed_in_both_catalogue_and_search() {
        let mut csv = format!("{HEADER}\n{MUG}");
        for status in [
            "0,visible",
            "-1,visible",
            "1,hidden",
            "1,catalog",
            "1,search",
        ] {
            csv.push_str(&format!("\nvariable,,Draft,{status},,,,,"));
        }
        let products = import(csv.as_bytes()).unwrap();
        assert_eq!(products.len(), 1);
        assert_eq!(products[0].sku, "mug");
        for status in ["2,visible", "1,unknown"] {
            let csv = format!("{HEADER}\n{}", MUG.replace("1,visible", status));
            assert!(import(csv.as_bytes()).is_err());
        }
    }

    #[test]
    fn refuses_to_flatten_unsupported_offers_into_regular_products() {
        for (field, value) in [
            ("simple", "variable"),
            ("simple", "\"simple, downloadable\""),
            ("Drinkware", "Kitchen > Cups"),
            ("Drinkware", "\"Mugs, Cups\""),
            ("Drinkware", ""),
            ("Mug", ""),
        ] {
            let csv = format!("{HEADER}\n{}", MUG.replace(field, value));
            assert!(
                import(csv.as_bytes()).is_err(),
                "{field} replaced by {value}"
            );
        }
        for (field, value) in [
            ("Sale price", "0.00"),
            ("Backorders allowed?", "notify"),
            ("Sold individually?", "1"),
        ] {
            let csv = format!("{HEADER},{field}\n{MUG},{value}");
            assert!(import(csv.as_bytes()).is_err(), "{field}");
        }
        let csv = format!("{HEADER},Sale price,Backorders allowed?,Sold individually?\n{MUG},,0,0");
        assert_eq!(import(csv.as_bytes()).unwrap().len(), 1);
    }

    #[test]
    fn rejects_invalid_stock_and_prices_instead_of_rounding_or_guessing() {
        let read = |fields: &str| {
            let csv = format!("{HEADER}\n{}", MUG.replace("1,3,18.00", fields));
            import(csv.as_bytes())
        };
        for fields in [
            "1,,18",
            "1,-1,18",
            "1,3.5,18",
            "1,4294967296,18",
            "1,+3,18",
            "yes,3,18",
            "1,3,",
            "1,3,1.",
            "1,3,+1.00",
            "1,3,-0.50",
            "1,3,0.005",
            "1,3,1e5",
            "1,3,21474836.48",
            "1,3,9223372036854775807",
        ] {
            assert!(read(fields).is_err(), "{fields}");
        }
        assert_eq!(read("1,3,0.29").unwrap()[0].price_cents, 29);
        assert_eq!(read("1,3,0").unwrap()[0].price_cents, 0);
        assert_eq!(
            read("1,3,21474836.47").unwrap()[0].price_cents,
            i64::from(i32::MAX)
        );
    }

    #[test]
    fn a_conflicting_or_unroutable_sku_rejects_the_entire_catalogue() {
        for sku in [
            "MUG",
            "",
            "a/b",
            "a b",
            "a?b",
            "é",
            "..",
            "%2F",
            "-item",
            &"a".repeat(65),
        ] {
            let csv = format!("{HEADER}\n{MUG}\n{}", MUG.replace("mug", sku));
            assert!(import(csv.as_bytes()).is_err(), "{sku}");
        }
    }

    #[test]
    fn rejects_truncated_or_ambiguous_exports_before_returning_any_products() {
        let late_description = HEADER.replace(",Short description", "") + ",Short description";
        let item = MUG.replace(",Enamel", "");
        for csv in [
            format!("{late_description}\n{item},\"unfinished\n{item},private"),
            format!("{late_description}\n{item},\"closed\"tail"),
            format!("{late_description}\n{item},a\"b\""),
            format!("{HEADER}\n{MUG}\nshort,row"),
            format!("{HEADER},Published\n{MUG},0"),
            format!("{}\n{MUG}", HEADER.replace("Published", "Status")),
            HEADER.to_string(),
            String::new(),
        ] {
            assert!(import(csv.as_bytes()).is_err());
        }
        let mut invalid = format!("{HEADER}\n{MUG}").into_bytes();
        invalid.push(0xff);
        assert!(import(&invalid).is_err());
    }

    #[test]
    fn inspection_counts_input_rows_without_publishing_restricted_rows() {
        let csv = format!("{HEADER}\n{MUG}\n{}", MUG.replace("visible", "hidden"));
        let report = inspect(csv.as_bytes()).unwrap();
        assert_eq!(report.rows, 2);
        assert_eq!(report.products, import(csv.as_bytes()).unwrap());
        assert_eq!(report.products.len(), 1);
        assert_eq!(report.simulated_stock, 0);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].row, 3);
    }

    #[test]
    fn demo_sells_physical_skus_using_variant_prices_and_parent_categories() {
        let report = inspect(DEMO).unwrap();
        assert_eq!(report.rows, 25);
        assert_eq!(report.products.len(), 18);
        assert_eq!((report.parents, report.variations), (2, 7));
        assert_eq!(report.sale_prices, 5);
        assert_eq!(report.simulated_stock, report.products.len());
        assert_eq!(report.skipped.len(), 5);
        assert_eq!(report.products, demo().unwrap());
        let item = |sku| {
            report
                .products
                .iter()
                .find(|product| product.sku == sku)
                .unwrap()
        };
        let beanie = item("woo-beanie");
        assert_eq!((beanie.on_hand, beanie.price_cents), (3, 1800));
        assert_eq!(item("woo-vneck-tee-blue").price_cents, 1500);
        assert_eq!(item("woo-vneck-tee-red").price_cents, 2000);
        assert_eq!(item("woo-hoodie-red").price_cents, 4200);
        assert_eq!(item("woo-hoodie-blue-logo").category, "Hoodies");
        assert_ne!(
            item("woo-hoodie-blue").description,
            item("woo-hoodie-blue-logo").description
        );
        assert_ne!(
            item("woo-vneck-tee-red").description,
            item("woo-vneck-tee-green").description
        );
        assert_eq!(item("Woo-tshirt-logo").price_cents, 1800);
        for excluded in [
            "woo-hoodie",
            "woo-hoodie-with-pocket",
            "woo-album",
            "logo-collection",
            "wp-pennant",
        ] {
            assert!(
                !report
                    .products
                    .iter()
                    .any(|product| product.sku == excluded)
            );
        }
    }

    #[test]
    fn a_custom_export_with_the_same_sku_must_supply_its_own_stock() {
        let row = MUG
            .replace("mug", "woo-beanie")
            .replace("1,3,18.00", "1,8,27.25");
        let csv = format!("{HEADER}\n{row}");
        let result = inspect(csv.as_bytes()).unwrap();
        assert_eq!(result.simulated_stock, 0);
        assert_eq!(result.products[0].on_hand, 8);
        assert_eq!(result.products[0].stock().online, 8);
        assert_eq!(result.products[0].price_cents, 2725);
        assert!(inspect(csv.replace("1,8,", "1,,").as_bytes()).is_err());
    }
}

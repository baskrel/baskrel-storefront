//! Locally drawn illustrations for the physical products in the bundled sample.
//! Use the exact case of each SKU. Imported image URLs are never requested.

macro_rules! product_art {
    ($($sku:literal => $file:literal),+ $(,)?) => {
        pub const ART: &[(&str, &str)] = &[
            $(($file, include_str!(concat!("../assets/", $file)))),+
        ];

        pub fn illustration(sku: &str) -> Option<&'static str> {
            match sku {
                $($sku => Some($file),)+
                _ => None,
            }
        }
    };
}

product_art! {
    "woo-hoodie-with-logo" => "hoodie-logo.svg",
    "woo-tshirt" => "tee.svg",
    "woo-beanie" => "beanie.svg",
    "woo-belt" => "belt.svg",
    "woo-cap" => "cap-yellow.svg",
    "woo-sunglasses" => "sunglasses.svg",
    "woo-hoodie-with-zipper" => "hoodie-zip.svg",
    "woo-long-sleeve-tee" => "long-sleeve.svg",
    "woo-polo" => "polo.svg",
    "woo-vneck-tee-red" => "vneck-red.svg",
    "woo-vneck-tee-green" => "vneck-green.svg",
    "woo-vneck-tee-blue" => "vneck-blue.svg",
    "woo-hoodie-red" => "hoodie-red.svg",
    "woo-hoodie-green" => "hoodie-green.svg",
    "woo-hoodie-blue" => "hoodie-blue.svg",
    "Woo-tshirt-logo" => "tee-logo.svg",
    "Woo-beanie-logo" => "beanie-logo.svg",
    "woo-hoodie-blue-logo" => "hoodie-blue-logo.svg",
}

#[cfg(test)]
mod tests {
    use crate::{assets, catalogue};
    use axum::{body::to_bytes, extract::Path, http::StatusCode};
    use std::collections::HashSet;

    #[tokio::test]
    async fn every_demo_offer_has_a_distinct_served_illustration() {
        let mut images = HashSet::new();
        for product in catalogue::demo().unwrap() {
            let file = assets::illustration(&product.sku);
            assert_ne!(file, "mark.svg", "{} uses the fallback", product.sku);
            let response = assets::get(Path(file.into())).await;
            assert_eq!(response.status(), StatusCode::OK, "{}", product.sku);
            assert_eq!(response.headers()["content-type"], "image/svg+xml");
            let image = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let preview = assets::dev_get(Path(file.into())).await;
            assert_eq!(preview.status(), StatusCode::OK, "{}", product.sku);
            let live = to_bytes(preview.into_body(), usize::MAX).await.unwrap();
            assert!(live == image, "{} differs in development", product.sku);
            assert!(
                images.insert(image),
                "{} repeats another image",
                product.sku
            );
        }
    }
}

//! Only registered theme files are public. Never fetch URLs from an import.
use crate::{dev, product_art};
use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};

const THEME: &[(&str, &str)] = &[
    ("shop.css", include_str!("../assets/shop.css")),
    ("mug.svg", include_str!("../assets/mug.svg")),
    ("bottle.svg", include_str!("../assets/bottle.svg")),
    ("socks.svg", include_str!("../assets/socks.svg")),
    ("lantern.svg", include_str!("../assets/lantern.svg")),
    ("pack.svg", include_str!("../assets/pack.svg")),
    ("cap.svg", include_str!("../assets/cap.svg")),
    ("trail.svg", include_str!("../assets/trail.svg")),
    ("mark.svg", include_str!("../assets/mark.svg")),
];

pub fn illustration(sku: &str) -> &'static str {
    product_art::illustration(sku).unwrap_or_else(|| {
        THEME
            .iter()
            .find(|(file, _)| file.strip_suffix(".svg") == Some(sku))
            .map_or("mark.svg", |(file, _)| file)
    })
}

pub fn files() -> impl Iterator<Item = (&'static str, &'static str)> {
    THEME.iter().chain(product_art::ART).copied()
}

pub async fn get(Path(file): Path<String>) -> Response {
    serve(&file, false)
}

pub async fn dev_get(Path(file): Path<String>) -> Response {
    if file == "reload.js" {
        return (
            [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
            include_str!("../assets/reload.js"),
        )
            .into_response();
    }
    serve(&file, true)
}

fn serve(file: &str, development: bool) -> Response {
    let Some((name, embedded)) = files().find(|(name, _)| *name == file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let kind = if name == "shop.css" {
        "text/css; charset=utf-8"
    } else {
        "image/svg+xml"
    };
    let headers = [(header::CONTENT_TYPE, kind)];
    if development {
        return match dev::read("assets", name) {
            Some(source) => (headers, source).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    (headers, embedded).into_response()
}

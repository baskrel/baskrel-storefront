//! Local theme preview. The running shop owns cart and stock state throughout.
use crate::{assets, pages};
use axum::http::StatusCode;
use minijinja::{Error, ErrorKind, Value, context};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

// Callers pass only names from the compiled theme. Don't follow links, even
// when a symlink has replaced a registered file or its parent directory.
pub fn read(directory: &'static str, name: &'static str) -> Option<String> {
    let root = Path::new(directory);
    if !root.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let file = root.join(name);
    let metadata = file.symlink_metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&metadata) != 1 {
        return None;
    }
    fs::read_to_string(file).ok()
}

struct Preview {
    revision: String,
    templates: Vec<(&'static str, Option<String>)>,
}

impl Preview {
    fn load() -> Self {
        // Hash contents, not timestamps. A save can replace a file with
        // another of the same size while the browser is loading the page.
        let mut hash = DefaultHasher::new();
        let templates = pages::TEMPLATES
            .iter()
            .map(|&(name, _)| (name, read("templates", name)))
            .collect::<Vec<_>>();
        templates.hash(&mut hash);
        for (name, _) in assets::files() {
            read("assets", name).hash(&mut hash);
        }
        Self {
            revision: format!("{:016x}", hash.finish()),
            templates,
        }
    }

    fn render(self, name: &str, data: Value) -> Result<String, Error> {
        let mut env = pages::environment();
        for (file, source) in self.templates {
            let source = source.ok_or_else(|| {
                Error::new(
                    ErrorKind::TemplateNotFound,
                    format!("Check that templates/{file} is a readable UTF-8 file, not a link."),
                )
            })?;
            env.add_template_owned(file, source)?;
        }
        env.get_template(name)?.render(data)
    }
}

pub async fn revision() -> String {
    Preview::load().revision
}

pub fn render(name: &str, data: Value) -> (StatusCode, String) {
    let preview = Preview::load();
    let script = format!(
        r#"<script defer src="/assets/reload.js" data-revision="{}"></script>"#,
        preview.revision
    );
    let (status, mut html) = match preview.render(name, data) {
        Ok(html) => (StatusCode::OK, html),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, diagnostic(error)),
    };
    // Inject outside MiniJinja so the next save can repair a broken or
    // temporarily empty base template without a manual browser refresh.
    html.insert_str(html.find("</head>").unwrap_or(0), &script);
    (status, html)
}

fn diagnostic(error: Error) -> String {
    let page = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Template error</title>
  <link rel="stylesheet" href="/assets/shop.css">
</head>
<body>
<main class="wrap"><section class="panel">
  <h1>Check your template</h1>
  <p role="alert"><code>{{ detail | e }}</code></p>
  <p>Save your changes to reload this page. Your cart and stock are safe.</p>
</section></main>
</body>
</html>"#;
    minijinja::Environment::new()
        .render_str(page, context! { detail => error.to_string() })
        .expect("valid built-in error page")
}

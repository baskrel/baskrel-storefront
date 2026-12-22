use crate::{Result, app::App};
use clap::Subcommand;
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use toml_edit::DocumentMut;

pub const LOCAL: &str = "local/products.csv";

#[derive(Subcommand)]
pub enum Import {
    /// Use the bundled catalogue again. Keep previous imports and order history.
    Demo,
    /// Validate and select a local copy of a WooCommerce product CSV.
    Woocommerce {
        path: PathBuf,
        /// Show the import report without changing data or project settings.
        #[arg(long)]
        dry_run: bool,
    },
}

fn source_file(source: &Path) -> Result<()> {
    if !source.is_file() || source.is_symlink() {
        return Err(format!(
            "Expected a regular WooCommerce CSV at {}.",
            source.display()
        )
        .into());
    }
    Ok(())
}

pub fn stage(root: &Path, source: &Path) -> Result<NamedTempFile> {
    source_file(source)?;
    let mut input = fs::File::open(source)?;
    let local = root.join("local");
    if local.is_symlink() {
        return Err("Refusing to import through a symlink at local/.".into());
    }
    fs::create_dir_all(&local)?;
    let mut staged = NamedTempFile::new_in(local)?;
    io::copy(&mut input, &mut staged)?;
    Ok(staged)
}

fn keep_copy(staged: NamedTempFile, destination: &Path) -> Result<()> {
    if destination.is_symlink() || (destination.exists() && !destination.is_file()) {
        return Err("Expected a regular file at local/products.csv.".into());
    }
    if destination.exists() {
        if fs::read(destination)? != fs::read(staged.path())? {
            return Err("A different local/products.csv already exists. Keep it and use baskrel new NAME --import PATH for a separate store.".into());
        }
    } else {
        staged.persist_noclobber(destination)?;
    }
    Ok(())
}

pub fn import(root: &Path, app: &App, source: Import) -> Result<Value> {
    let inspect = |path: &Path| app.inspect(root, &["check-import".as_ref(), path.as_os_str()]);
    let config = root.join("baskrel.toml");
    let original = fs::read_to_string(&config)?;
    let mut settings = original.parse::<DocumentMut>()?;
    let field = settings
        .get_mut("catalogue")
        .and_then(|item| item.as_value_mut())
        .filter(|v| v.is_str())
        .ok_or("Expected a catalogue setting in baskrel.toml.")?;

    let (catalogue, mut report) = match source {
        Import::Demo => (
            "demo",
            inspect(&root.join("fixtures/woocommerce-products.csv"))?,
        ),
        Import::Woocommerce {
            path,
            dry_run: true,
        } => {
            source_file(&path)?;
            let mut report = inspect(&path)?;
            report["dry_run"] = true.into();
            return Ok(report);
        }
        Import::Woocommerce {
            path,
            dry_run: false,
        } => {
            // Validate the exact bytes that will be activated, even if the
            // original export is edited while the storefront is compiling.
            let staged = stage(root, &path)?;
            let report = inspect(staged.path())?;
            keep_copy(staged, &root.join(LOCAL))?;
            (LOCAL, report)
        }
    };
    if field.as_str() != Some(catalogue) {
        let mut replacement = toml_edit::Value::from(catalogue);
        *replacement.decor_mut() = field.decor().clone();
        *field = replacement;
        let mut tmp = NamedTempFile::new_in(root)?;
        tmp.write_all(settings.to_string().as_bytes())?;
        if fs::read_to_string(&config)? != original {
            return Err(
                "baskrel.toml changed during validation. Review the changes and retry.".into(),
            );
        }
        tmp.persist(config)?;
    }
    report["catalogue"] = catalogue.into();
    report["dry_run"] = false.into();
    Ok(report)
}

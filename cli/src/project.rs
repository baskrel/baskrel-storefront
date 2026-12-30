use crate::{Result, app, catalogue};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const TEMPLATE: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/template.rs"));

#[derive(clap::Args)]
pub struct New {
    /// A folder name using letters, digits, hyphens or underscores.
    #[arg(value_parser = name)]
    name: String,

    /// Start without products (the default).
    #[arg(long)]
    empty: bool,

    /// Start with the bundled WooCommerce sample.
    #[arg(long, conflicts_with = "empty")]
    demo: bool,

    /// Start with a local copy of a WooCommerce product CSV.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["empty", "demo"])]
    import: Option<PathBuf>,

    /// Serve the catalogue API without the storefront pages.
    #[arg(long)]
    headless: bool,
}

fn name(name: &str) -> std::result::Result<String, String> {
    let mut chars = name.bytes();
    if chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        Ok(name.to_owned())
    } else {
        Err("Use a single folder name such as my-store, starting with a letter or number.".into())
    }
}

pub fn current() -> Result<PathBuf> {
    let root = env::current_dir()?;
    for file in ["Cargo.toml", "baskrel.toml"] {
        let path = root.join(file);
        if !path.is_file() || path.is_symlink() {
            return Err(
                format!("Run this command from a Baskrel project with a regular {file}.").into(),
            );
        }
    }
    Ok(root)
}

fn initialize(root: &Path, options: &New) -> Result<&'static str> {
    for &(relative, contents) in TEMPLATE {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, contents)?;
    }
    let catalogue = match &options.import {
        Some(source) => {
            catalogue::stage(root, source)?.persist_noclobber(root.join(catalogue::LOCAL))?;
            catalogue::LOCAL
        }
        None if options.demo => "demo",
        None => "empty",
    };
    fs::write(
        root.join("baskrel.toml"),
        format!(
            "name = \"{}\"\ncatalogue = \"{catalogue}\"\nheadless = {}\n",
            options.name, options.headless
        ),
    )?;
    let git = Command::new("git")
        .args(["init", "--quiet", "--initial-branch=main", "--template="])
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .current_dir(root)
        .status()
        .map_err(|e| format!("Cannot start Git. Check your Git installation. {e}"))?;
    if !git.success() {
        return Err("Git could not initialize the project.".into());
    }
    Ok(catalogue)
}

pub fn create(options: New, app: &app::App) -> Result<Value> {
    let parent = env::current_dir()?;
    let destination = parent.join(&options.name);
    if destination.symlink_metadata().is_ok() {
        return Err(format!(
            "{} already exists. Choose a new directory name.",
            options.name
        )
        .into());
    }
    let temp = tempfile::Builder::new()
        .prefix(".baskrel-")
        .tempdir_in(&parent)?;
    let catalogue = initialize(temp.path(), &options)?;
    eprintln!(
        "Building {} and checking the catalogue, local database and checkout…",
        options.name
    );
    let mut result = app.inspect(temp.path(), &["verify".as_ref(), "--init".as_ref()])?;
    result["name"] = options.name.into();
    result["catalogue"] = catalogue.into();
    result["path"] = destination.display().to_string().into();
    publish(temp.path(), &destination)?;
    let _ = temp.keep();
    Ok(result)
}

// The destination may appear while the store is being verified. A plain
// POSIX rename can silently replace a directory created by another process.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn publish(source: &Path, destination: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn publish(source: &Path, destination: &Path) -> Result<()> {
    fs::rename(source, destination)?;
    Ok(())
}

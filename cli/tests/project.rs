#![cfg(unix)]

use serde_json::Value;
use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

// Run the real CLI, filesystem and Git. Substitute only the app process so a
// CLI test never needs network access, PostgreSQL or an available TCP port.
fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let cargo = bin.join("cargo");
    fs::write(
        &cargo,
        r#"#!/bin/sh
set -eu
test "$1 $2 $3 $4" = "+stable run --locked --"
case "$5" in
  verify)
    test -d .git && test -f src/main.rs && test -f fixtures/woocommerce-products.csv || exit 1
    if [ "${6-}" = "--init" ]; then
      mkdir -p local
      echo ready > local/verified
      if [ -f ../fail ]; then echo "could not verify" >&2; exit 1; fi
      if [ -f ../claim ]; then mkdir ../claimed; fi
    fi
    if grep -q local/products.csv baskrel.toml; then
      test -s local/products.csv || exit 1
      if grep -q invalid local/products.csv; then echo "invalid import" >&2; exit 1; fi
      echo '{"ok":true,"products":1,"checkout":"passed"}'
    elif grep -q empty baskrel.toml; then
      echo '{"ok":true,"headless":true,"products":0,"checkout":"no_stock"}'
    else
      echo '{"ok":true,"products":18,"checkout":"passed"}'
    fi
    ;;
  dev)
    test "$6" = "--json"
    test "$GIT_TERMINAL_PROMPT" = "0"
    echo '{"ok":true,"products":18,"url":"http://127.0.0.1:4317/","database":"memory"}'
    ;;
  check-import)
    test -s "$6" || exit 1
    if grep -q invalid "$6"; then echo "invalid import" >&2; exit 1; fi
    if cmp -s fixtures/woocommerce-products.csv "$6"; then
      echo '{"ok":true,"products":18}'
    else
      echo '{"ok":true,"products":1,"skipped":[]}'
    fi
    ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(cargo, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn baskrel(cwd: &Path, args: &[&str]) -> Output {
    let path = env::var_os("PATH").unwrap();
    let root = if cwd.join("bin").is_dir() {
        cwd
    } else {
        cwd.parent().unwrap()
    };
    let paths = [root.join("bin")]
        .into_iter()
        .chain(env::split_paths(&path));
    Command::new(env!("CARGO_BIN_EXE_baskrel"))
        .current_dir(cwd)
        .env("PATH", env::join_paths(paths).unwrap())
        .args(args)
        .output()
        .unwrap()
}

fn report(cwd: &Path, args: &[&str], success: bool) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    let output = baskrel(cwd, &args);
    assert_eq!(output.status.success(), success, "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).expect("one JSON result");
    assert_eq!(value["ok"], success);
    if !success {
        assert!(!value["error"].as_str().unwrap().trim().is_empty());
    }
    value
}

#[test]
fn new_delivers_a_verified_project_with_an_independent_git_history() {
    let root = fixture();
    let created = report(root.path(), &["new", "camp", "--non-interactive"], true);
    assert_eq!(created["products"], 18);
    let project = root.path().join("camp");
    assert!(project.join("local/verified").is_file());
    assert!(project.join("baskrel.toml").is_file());
    let git = Command::new("git")
        .current_dir(&project)
        .arg("remote")
        .output()
        .unwrap();
    assert!(git.status.success());
    assert!(git.stdout.is_empty());
}

#[test]
fn never_replaces_even_an_empty_directory_or_a_dangling_link() {
    let root = fixture();
    let destination = root.path().join("used");
    fs::create_dir(&destination).unwrap();
    report(root.path(), &["new", "used"], false);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    symlink("missing", root.path().join("taken")).unwrap();
    report(root.path(), &["new", "taken"], false);
    assert!(root.path().join("taken").is_symlink());
    assert!(!root.path().join("missing").exists());
}

#[test]
fn an_invalid_name_cannot_escape_the_selected_parent_directory() {
    let root = fixture();
    let nested = root.path().join("parent");
    fs::create_dir(&nested).unwrap();
    for name in ["nested/store", "../bad", ".git", "a b", "foo\nbar"] {
        report(&nested, &["new", name], false);
    }
    assert_eq!(fs::read_dir(nested).unwrap().count(), 0);
    assert!(!root.path().join("bad").exists());
}

#[test]
fn failed_verification_leaves_no_project_or_temporary_data() {
    let root = fixture();
    fs::write(root.path().join("fail"), "").unwrap();
    report(root.path(), &["new", "failed"], false);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn a_directory_created_during_verification_survives() {
    let root = fixture();
    fs::write(root.path().join("claim"), "").unwrap();
    report(root.path(), &["new", "claimed"], false);
    assert_eq!(
        fs::read_dir(root.path().join("claimed")).unwrap().count(),
        0
    );
}

#[test]
fn empty_headless_projects_can_verify_without_inventory() {
    let root = fixture();
    let created = report(
        root.path(),
        &["new", "my-site", "--empty", "--headless"],
        true,
    );
    assert_eq!(created["products"], 0);
    assert_eq!(created["checkout"], "no_stock");
    assert_eq!(created["headless"], true);
}

#[test]
fn copied_catalogues_survive_removing_the_original_and_stay_out_of_git() {
    let root = fixture();
    let source = root.path().join("sample products.csv");
    let sample = b"SKU,Name\n1,Example\n";
    fs::write(&source, sample).unwrap();
    let output = report(
        root.path(),
        &["new", "shop", "--import", "sample products.csv"],
        true,
    );
    assert_eq!(output["products"], 1);
    fs::remove_file(source).unwrap();
    let shop = root.path().join("shop");
    assert_eq!(fs::read(shop.join("local/products.csv")).unwrap(), sample);
    assert!(
        Command::new("git")
            .current_dir(shop)
            .args(["check-ignore", "-q", "local/products.csv"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn conflicting_or_unusable_catalogues_never_publish_a_partial_store() {
    let root = fixture();
    fs::write(root.path().join("input.csv"), "invalid").unwrap();
    report(
        root.path(),
        &["new", "shop", "--import", "input.csv"],
        false,
    );
    report(
        root.path(),
        &["new", "shop", "--import", "missing.csv"],
        false,
    );
    fs::write(root.path().join("input.csv"), "valid").unwrap();
    report(
        root.path(),
        &["new", "shop", "--empty", "--import", "input.csv"],
        false,
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn doctor_uses_the_project_and_dev_relays_only_the_app_readiness_report() {
    let root = fixture();
    report(root.path(), &["new", "camp"], true);
    let project = root.path().join("camp");
    let marker = project.join("local/verified");
    fs::remove_file(&marker).unwrap();
    let checks = report(&project, &["doctor"], true);
    assert_eq!(checks["checkout"], "passed");
    assert_eq!(checks["products"], 18);
    assert!(!marker.exists(), "doctor must not repeat initialization");
    let started = report(&project, &["dev", "--non-interactive"], true);
    assert_eq!(started["url"], "http://127.0.0.1:4317/");
}

#[test]
fn rejects_a_foreign_crate_before_executing_it() {
    let root = fixture();
    fs::write(root.path().join("Cargo.toml"), "").unwrap();
    report(root.path(), &["dev", "--non-interactive"], false);
    report(root.path(), &["doctor"], false);
}

#[test]
fn dry_run_and_invalid_import_leave_the_project_untouched() {
    let root = fixture();
    report(root.path(), &["new", "shop"], true);
    let shop = root.path().join("shop");
    let source = root.path().join("new products.csv");
    fs::write(&source, "valid").unwrap();
    let dry = report(
        &shop,
        &["import", "woocommerce", "../new products.csv", "--dry-run"],
        true,
    );
    assert_eq!(dry["products"], 1);
    assert_eq!(dry["dry_run"], true);
    fs::write(&source, "invalid").unwrap();
    report(
        &shop,
        &["import", "woocommerce", "../new products.csv"],
        false,
    );
    assert!(!shop.join("local/products.csv").exists());
    assert_eq!(report(&shop, &["doctor"], true)["products"], 18);
}

#[test]
fn changing_catalogues_preserves_local_data_and_refuses_different_rows() {
    let root = fixture();
    report(root.path(), &["new", "shop"], true);
    let shop = root.path().join("shop");
    let source = root.path().join("input.csv");
    fs::write(&source, "first").unwrap();
    let import = ["import", "woocommerce", "../input.csv"];
    report(&shop, &import, true);
    assert_eq!(report(&shop, &["doctor"], true)["products"], 1);
    report(&shop, &["import", "demo"], true);
    assert_eq!(report(&shop, &["doctor"], true)["products"], 18);
    assert_eq!(fs::read(shop.join("local/products.csv")).unwrap(), b"first");
    fs::write(&source, "second").unwrap();
    report(&shop, &import, false);
    assert_eq!(fs::read(shop.join("local/products.csv")).unwrap(), b"first");
    assert_eq!(report(&shop, &["doctor"], true)["products"], 18);
    report(
        &shop,
        &["import", "woocommerce", "local/products.csv"],
        true,
    );
    assert_eq!(report(&shop, &["doctor"], true)["products"], 1);
}

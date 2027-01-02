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
    echo '{"ok":true,"products":18,"url":"http://127.0.0.1:4317/","database":"postgresql"}'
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
    assert_eq!(created["products"], 0);
    let project = root.path().join("camp");
    assert!(project.join("local/verified").is_file());
    assert!(project.join("src/web/accounts/companies.rs").is_file());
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
fn new_project_workspace_builds_with_the_supplied_lockfile() {
    let root = fixture();
    report(root.path(), &["new", "locked", "--non-interactive"], true);
    assert!(
        root.path()
            .join("locked/custom/grouped-picker/src/lib.rs")
            .is_file()
    );
    assert!(
        root.path()
            .join("locked/custom/grouped-picker/examples/synthetic.rs")
            .is_file()
    );
    assert!(
        root.path()
            .join("locked/tests/picker-browser.cjs")
            .is_file()
    );
    let output = Command::new("cargo")
        .args([
            "+stable",
            "check",
            "--locked",
            "--offline",
            "--workspace",
            "--all-targets",
        ])
        .current_dir(root.path().join("locked"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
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
    for flag in ["--empty", "--demo"] {
        report(
            root.path(),
            &["new", "shop", flag, "--import", "input.csv"],
            false,
        );
    }
    report(root.path(), &["new", "shop", "--demo", "--empty"], false);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn doctor_uses_the_project_and_dev_relays_only_the_app_readiness_report() {
    let root = fixture();
    report(root.path(), &["new", "camp", "--demo"], true);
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
    assert_eq!(report(&shop, &["doctor"], true)["products"], 0);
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

// Core's script owns the comparison. The CLI hands it the shop's pin and the
// caller's files, then gets out of the way.
#[test]
fn check_forwards_the_shop_pin_to_core_and_keeps_its_output_and_exit_code() {
    let root = fixture();
    report(root.path(), &["new", "camp"], true);
    let shop = root.path().join("camp");
    let scripts = root.path().join("core/scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(
        scripts.join("check-store.sh"),
        "printf '%s\\n' \"$PWD\" \"$@\"\necho 'plain words' >&2\nread -r status <../status\nexit \"$status\"\n",
    )
    .unwrap();
    let manifest = fs::read_to_string(shop.join("Cargo.toml")).unwrap();
    let parsed: toml_edit::DocumentMut = manifest.parse().unwrap();
    let pin = parsed["dependencies"]["baskrel-catalog"]["rev"]
        .as_str()
        .unwrap();
    let here = shop.canonicalize().unwrap();
    let args = [
        "check",
        "--core",
        "../core",
        "--cases",
        "my cases",
        "--cases",
        "more",
        "--expected",
        "reviewed.json",
        "candidate",
    ];
    let forwarded = format!(
        "{}\n--cases\nmy cases\n--cases\nmore\n--expected\nreviewed.json\n{pin}\ncandidate\n",
        here.display()
    );
    for status in [0, 1, 2] {
        fs::write(root.path().join("status"), format!("{status}\n")).unwrap();
        for flags in [&[][..], &["--json", "--non-interactive"]] {
            let output = baskrel(&shop, &[&args[..], flags].concat());
            assert_eq!(output.status.code(), Some(status), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), forwarded);
            assert_eq!(String::from_utf8_lossy(&output.stderr), "plain words\n");
        }
    }
}

// Exit 1 means Core found a difference, so a check that never ran exits 2.
#[test]
fn check_that_cannot_start_is_never_reported_as_a_difference() {
    let root = fixture();
    report(root.path(), &["new", "camp"], true);
    let shop = root.path().join("camp");
    let refused = |args: &[&str]| {
        let output = baskrel(&shop, &[args, &["--json"]].concat());
        assert_eq!(output.status.code(), Some(2), "{args:?} {output:?}");
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["ok"], false);
        value["error"].as_str().unwrap().to_owned()
    };
    refused(&["check", "candidate"]);
    assert!(refused(&["check", "--core", "../gone", "candidate"]).contains("check-store.sh"));
    let scripts = root.path().join("core/scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("check-store.sh"), "exit 0\n").unwrap();
    let manifest = shop.join("Cargo.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    let mut mixed: toml_edit::DocumentMut = original.parse().unwrap();
    mixed["dependencies"]["baskrel-values"]["rev"] = toml_edit::value("0".repeat(40));
    fs::write(&manifest, mixed.to_string()).unwrap();
    assert!(refused(&["check", "--core", "../core", "candidate"]).contains("one Baskrel Core"));
}

// Every code span and link in the generated rules must be something this shop
// has or this starter can run. Unknown forms fail, so new text gets checked.
#[test]
fn generated_rules_only_name_files_and_commands_that_exist() {
    let root = fixture();
    for (name, flags) in [("plain", &[][..]), ("bare", &["--empty", "--headless"][..])] {
        report(root.path(), &[&["new", name], flags].concat(), true);
        let shop = root.path().join(name);
        let rules = fs::read_to_string(shop.join("AGENTS.md")).unwrap();
        for path in [
            "src/web/accounts/assistants.rs",
            "src/web/accounts/assistants/tools.rs",
            "mcp/history.mjs",
        ] {
            assert!(shop.join(path).is_file(), "missing {path}");
        }
        assert!(rules.contains("custom/<feature>/"));
        assert!(rules.contains(&format!("]({CORE_GUIDE})")));
        // Imported and empty shops have other SKUs, or none.
        assert!(!rules.contains("woo-"), "rules assume the sample catalogue");
        // The fresh starter is made outside the shop; the rest runs inside it.
        assert!(rules.contains("cd ..\n   baskrel new <fresh-shop>\n   cd <shop>\n"));
        let problems = unknown_references(&shop, &rules);
        assert!(problems.is_empty(), "{problems:#?}");
    }
    let shop = root.path().join("plain");
    let fenced = |line: &str| format!("```sh\n{line}\n```");
    let spans = [
        "src/missing.rs",
        "../plain/src",
        "/etc/hosts",
        "/products.json#old",
        "/stock?sku=woo-beanie",
        "Database::migrate",
        "baskrel update",
        "baskrel doctor --fix",
        "baskrel new <fresh-shop> --force",
        "cargo +stable publish",
        "cargo +stable test --locked --workspace --release",
        "cargo +stable run --locked -- migrate",
    ]
    .map(|span| format!("`{span}`"));
    let lines = [
        "./update.sh",
        "cd ../..",
        "git status --bogus",
        "git add --force local",
        "git commit --amend",
        "git diff --no-index --output=x src ../<fresh-shop>/src",
        "git diff --no-index missing ../<fresh-shop>/missing",
        "git diff --no-index src ../<fresh-shop>/missing",
        "git diff --no-index src ../elsewhere/src",
        "cp -Rp . ../<shop>-backup --force",
        "cargo +stable install --locked --force --git https://github.com/baskrel baskrel",
        "curl --fail --silent --show-error http://127.0.0.1:4317/products.json#old",
        "curl --fail --silent --show-error --insecure http://127.0.0.1:4317/products.json",
        "curl --fail --silent --show-error https://example.com/products.json",
        "curl --fail --silent --show-error 'http://127.0.0.1:4317/stock?sku=woo-beanie'",
    ]
    .map(fenced);
    let other = [
        "[gone](docs/gone.md)",
        "[part](README.md#gone)",
        "[out](../plain/README.md)",
        "[site](https://example.com)",
        "[gone]: docs/gone.md",
        "an `unclosed span",
        "```sh\ngit status",
        "~~~sh\n./update.sh\n~~~",
    ]
    .map(String::from);
    let accepted: Vec<_> = spans
        .iter()
        .chain(&lines)
        .chain(&other)
        .filter(|invented| unknown_references(&shop, invented).is_empty())
        .collect();
    assert!(accepted.is_empty(), "these passed: {accepted:#?}");
}

fn unknown_references(shop: &Path, rules: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut prose = String::new();
    let mut fenced = false;
    // tests/custom.cjs builds and runs the Rust samples.
    let mut rust = false;
    for line in rules.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            rust = !fenced && line == "```rust";
            fenced = !fenced;
        } else if rust {
            continue;
        } else if !fenced {
            // Reference-style links would slip past the inline link check.
            if line.starts_with('[') && line.contains("]:") {
                problems.push(line.to_owned());
            }
            prose.push_str(line);
            prose.push('\n');
        } else if !line.is_empty() && !known_command(shop, line) {
            problems.push(line.to_owned());
        }
    }
    if fenced || !prose.matches('`').count().is_multiple_of(2) {
        problems.push("unclosed code".to_owned());
    }
    for span in prose.split('`').skip(1).step_by(2) {
        if !known_name(shop, span) && !known_command(shop, span) {
            problems.push(span.to_owned());
        }
    }
    for link in prose.split("](").skip(1) {
        let target = link.split(')').next().unwrap();
        if target != CORE_GUIDE && target != "#store-data" && !inside(shop, target) {
            problems.push(target.to_owned());
        }
    }
    problems
}

/// The one page outside the shop its rules may send a reader to.
const CORE_GUIDE: &str =
    "https://github.com/baskrel/baskrel/blob/main/docs/guide/public/update-baskrel.md";

/// A plain relative path to something in the shop. No fragments or `..`.
fn inside(shop: &Path, path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
        && !path.is_empty()
        && shop.join(path).exists()
}

fn source(shop: &Path, file: &str) -> String {
    fs::read_to_string(shop.join(file)).unwrap_or_default()
}

fn known_name(shop: &Path, text: &str) -> bool {
    let has = |file, needle: &str| source(shop, file).contains(needle);
    match text {
        // Names that are not files yet, or are private data made at runtime.
        "custom/<feature>/" | "custom/<feature>/migrations/" | "local/" => true,
        "custom/<feature>/build.rs" | "tests/<feature>.rs" | "0001_notes.sql" => true,
        "axum" | "sqlx" => has("Cargo.toml", &format!("\n{text} = ")),
        "axum = { version = \"0.8\", default-features = false }" => has(
            "Cargo.toml",
            "\naxum = { version = \"0.8\", default-features = false",
        ),
        "store" | "public" | "new" | "[dependencies]" => true,
        "sku" | "<sku>" | "<shop>" | "git diff" => true,
        // In the Core clone, which is not part of the shop.
        "<core>" | "<revision>" | "scripts/check-store.sh" | "tools/store-check/README.md" => true,
        "--cases" | "--expected" | "baskrel doctor" => true,
        "account-demo" | "account-shop" => has("src/main.rs", &format!("op == \"{text}\"")),
        "<feature> = { path = \"custom/<feature>\" }" => true,
        "pickup_orders" => has("migrations/001_orders.sql", "pickup_orders"),
        "local_only" => has("src/web.rs", "fn local_only("),
        "baskrel-cart"
        | "baskrel-catalog"
        | "baskrel-companies"
        | "baskrel-companies-postgres"
        | "baskrel-customer-accounts-postgres"
        | "baskrel-customer-postgres"
        | "baskrel-oauth"
        | "baskrel-orders"
        | "baskrel-orders-postgres"
        | "baskrel-payments-postgres"
        | "baskrel-tax"
        | "baskrel-values" => has("Cargo.toml", &format!("{text} = ")),
        "/products.json" => has("src/web.rs", "\"/products.json\""),
        "/stock" => has("src/web.rs", "\"/stock\""),
        "Database::record" => has("src/database.rs", "fn record("),
        "Database::record_guest" => has("src/database.rs", "fn record_guest("),
        "email" | "tracking" => has("templates/checkout.html", &format!("name=\"{text}\"")),
        "guest" => has("templates/checkout.html", "if guest"),
        "guest@example.test" => has("templates/checkout.html", "guest@example.test"),
        "Database::record_for" => has("src/database.rs", "fn record_for("),
        "reviewer" => has("templates/account.html", "if reviewer"),
        "ViewCompanyOrders" => has(
            "src/web/accounts/companies.rs",
            "Permission::ViewCompanyOrders",
        ),
        "BuyerSession" => has("src/database.rs", "baskrel_orders_postgres::BuyerSession"),
        "Database::restore" => has("src/database.rs", "fn restore("),
        _ => (text.contains('/') || text.contains('.')) && inside(shop, text.trim_end_matches('/')),
    }
}

// Whole lines only: an added flag, argument or URL part is a new command.
fn known_command(shop: &Path, line: &str) -> bool {
    let has = |file, needle: &str| source(shop, file).contains(needle);
    match line {
        "account-shop --companies" => has("src/main.rs", "arg == \"--companies\""),
        "account-shop --assistants" => has("src/main.rs", "arg == \"--assistants\""),
        "cd .." | "cd <shop>" => true,
        "cp -Rp . ../<shop>-backup" => true,
        "git status" | "git add --all" | "git commit -m \"chore: save work before update\"" => true,
        "cargo +stable new --lib --vcs none custom/<feature>"
        | "cargo +stable check --workspace"
        | "cargo +stable fmt --all --check"
        | "cargo +stable clippy --locked --workspace --all-targets -- -D warnings"
        | "cargo +stable test --locked --workspace" => true,
        "cargo +stable test --locked --test features -- --ignored" => {
            inside(shop, "tests/features.rs")
        }
        "cargo +stable run --locked -- verify" => has("src/main.rs", "op == \"verify\""),
        "cargo +stable run --locked -- dev" => has("src/main.rs", "op == \"dev\""),
        "cargo +stable install --locked --force --git https://github.com/baskrel/baskrel-storefront.git baskrel" => {
            true
        }
        "baskrel new <fresh-shop>"
        | "baskrel check --core <core> <revision>"
        | "baskrel doctor --json --non-interactive"
        | "baskrel dev --json --non-interactive" => Command::new(env!("CARGO_BIN_EXE_baskrel"))
            .args(line.split(' ').skip(1).map(|a| a.replace(['<', '>'], "")))
            .arg("--help")
            .output()
            .unwrap()
            .status
            .success(),
        "curl --fail --silent --show-error http://127.0.0.1:4317/products.json" => {
            has("src/web.rs", "\"/products.json\"")
        }
        "curl --fail --silent --show-error --get --data-urlencode 'sku=<sku>' http://127.0.0.1:4317/stock" => {
            has("src/web.rs", "\"/stock\"")
        }
        _ => line
            .strip_prefix("git diff --no-index ")
            .and_then(|paths| paths.split_once(' '))
            // The fresh starter has the same layout, so both sides must match.
            .is_some_and(|(ours, theirs)| {
                inside(shop, ours) && theirs == format!("../<fresh-shop>/{ours}")
            }),
    }
}

#[test]
fn each_shop_records_the_starter_and_core_revision_it_was_made_from() {
    let root = fixture();
    report(root.path(), &["new", "camp"], true);
    let shop = root.path().join("camp");
    let manifest: toml_edit::DocumentMut = fs::read_to_string(shop.join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let record: toml_edit::DocumentMut = fs::read_to_string(shop.join("baskrel-starter.toml"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        record["created_with_starter"].as_str(),
        manifest["package"]["version"].as_str()
    );
    for pin in ["baskrel-catalog", "baskrel-values"] {
        assert_eq!(
            record["created_with_core_revision"].as_str(),
            manifest["dependencies"][pin]["rev"].as_str()
        );
    }
}

use serde_json::Value;

#[test]
fn account_demo_rejects_external_catalogues() {
    let root = tempfile::tempdir().unwrap();
    let result = run(root.path(), &["account-demo", "products.csv"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("account-demo [--live]"));
    let result = run(root.path(), &["account-shop", "--live", "--companies"]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("account-shop [--companies] [--assistants] [--live]")
    );
}
use std::{
    fs,
    process::{Command, Output},
};

fn run(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baskrel-storefront"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn dry_run_explains_the_import_without_creating_store_state() {
    let temp = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&temp).unwrap();
    let output = run(
        &temp,
        &[
            "check-import",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/woocommerce-products.csv"
            ),
        ],
    );
    assert!(output.status.success(), "{:?}", output);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["products"], 18);
    assert_eq!(report["variations"], 7);
    assert_eq!(report["skipped"].as_array().unwrap().len(), 5);
    assert_eq!(report["simulated_stock"], 18);
    assert!(fs::read_dir(&temp).unwrap().next().is_none());
    fs::remove_dir(temp).unwrap();
}

#[test]
fn verify_requires_a_project_when_local_stock_exists() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("local")).unwrap();
    fs::write(temp.path().join("local/products.csv"), "sku,stock").unwrap();
    assert!(!run(temp.path(), &["verify"]).status.success());
    fs::write(
        temp.path().join("baskrel.toml"),
        "name = 'example'\nheadless = true\ncatalogue = 'empty'\n",
    )
    .unwrap();
    let output = run(temp.path(), &["verify"]);
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["products"], 0);
    assert_eq!(report["headless"], true);
}

#[test]
fn a_shop_needs_its_settings_and_never_starts_in_an_unrelated_folder() {
    let temp = tempfile::tempdir().unwrap();
    for args in [&["verify"][..], &["verify", "--init"], &["dev"]] {
        let output = run(temp.path(), args);
        assert!(!output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("baskrel.toml"));
    }
    assert!(fs::read_dir(temp.path()).unwrap().next().is_none());
}

#[test]
#[ignore = "starts the installed PostgreSQL server in an isolated directory"]
fn inherited_postgres_settings_never_reach_the_shop() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("baskrel.toml"),
        "name='example'\nheadless=true\ncatalogue='empty'",
    )
    .unwrap();
    let init = |key: &str, value: &str| {
        Command::new(env!("CARGO_BIN_EXE_baskrel-storefront"))
            .env(key, value)
            .args(["verify", "--init"])
            .current_dir(temp.path())
            .output()
            .unwrap()
    };
    for (key, value) in [
        ("PGHOST", "example.invalid"),
        ("PGHOSTADDR", "203.0.113.9"),
        ("PGPORT", "9999"),
        ("PGUSER", "nobody"),
        ("PGDATABASE", "missing"),
        ("PGSSLMODE", "verify-full"),
    ] {
        let output = init(key, value);
        assert!(output.status.success(), "{key}: {output:?}");
    }
    let output = init("PGOPTIONS", "-c search_path=elsewhere");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("PGOPTIONS"));
}

#[test]
fn verify_checks_config_and_exercises_checkout_without_a_listener() {
    let temp = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&temp).unwrap();
    for (catalogue, count) in [("demo", 18), ("empty", 0)] {
        fs::write(
            temp.join("baskrel.toml"),
            format!("name = 'example'\nheadless = true\ncatalogue = '{catalogue}'\n"),
        )
        .unwrap();
        let output = run(&temp, &["verify"]);
        assert!(output.status.success(), "{:?}", output);
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["products"], count);
        assert_eq!(report["headless"], true);
        assert_eq!(
            report["checkout"],
            if count > 0 { "passed" } else { "no_stock" }
        );
    }
    fs::write(
        temp.join("baskrel.toml"),
        "name = 'test'\nheadless = true\ncatalogue = '../arbitrary'",
    )
    .unwrap();
    assert!(!run(&temp, &["verify"]).status.success());
    fs::remove_dir_all(temp).unwrap();
}

#[test]
#[ignore = "starts the installed PostgreSQL server in an isolated directory"]
fn init_prepares_a_movable_database_but_verify_is_read_only() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(
        root.join("baskrel.toml"),
        "name='demo'\nheadless=false\ncatalogue='demo'",
    )
    .unwrap();
    let output = run(root, &["verify"]);
    assert!(output.status.success());
    assert!(!root.join("local").exists());
    let output = run(root, &["verify", "--init"]);
    assert!(output.status.success(), "{output:?}");
    assert!(root.join("local/pgdata/PG_VERSION").exists());
    assert!(!root.join("local/pgdata/postmaster.pid").exists());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["database"],
        "postgresql"
    );
}

#[test]
fn agent_gets_a_structured_dev_error_without_starting_an_unconfigured_shop() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("baskrel.toml"), "catalogue='bad'").unwrap();
    let output = run(temp.path(), &["dev", "--json"]);
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(error["ok"], false);
    assert!(error["error"].is_string());
}

#[test]
#[ignore = "binds the local storefront port and uses PostgreSQL tools"]
fn busy_port_leaves_the_project_untouched() {
    let _busy = std::net::TcpListener::bind(baskrel_storefront::web::ADDRESS).unwrap();
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("baskrel.toml"),
        "name='busy'\nheadless=false\ncatalogue='demo'",
    )
    .unwrap();
    let output = run(temp.path(), &["dev", "--json"]);
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ok"], false);
    assert!(!temp.path().join("local").exists());
}

#[test]
fn container_store_does_not_fall_back_to_a_disposable_demo_without_its_mount() {
    let temp = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baskrel-storefront"))
        .env("BASKREL_CONTAINER", "1")
        .arg("verify")
        .current_dir(temp.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn account_shop_requires_a_browser_project() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("baskrel.toml"),
        "name='Private'\ncatalogue='empty'\nheadless=true",
    )
    .unwrap();
    let result = run(root.path(), &["account-shop"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("headless"));
    assert!(!root.path().join("local").exists());
}

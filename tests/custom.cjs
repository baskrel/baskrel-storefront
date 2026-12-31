// Prove with real Cargo that the checks a generated shop documents build and
// test a feature crate under custom/. The example feature exists only here.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { test } = require("node:test");

const cli = resolve(process.argv[2] || "./cli/target/debug/baskrel");
// Keep the shop's builds apart. Sharing the checkout's target directory can leave
// test binaries there that still point into the temporary shop.
const target = resolve(process.env.CARGO_TARGET_DIR || "target", "generated-shop");
const env = { ...process.env, CARGO_TARGET_DIR: target };

const featureTest = `use axum::{body::Body, http::Request};
use baskrel_storefront::{database::Database, features, web};
use tower::ServiceExt;

#[tokio::test]
async fn reads_a_saved_note_through_the_shop() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(root.path(), b"").unwrap();
    let routes = features::routes(db.migrate_features().await.unwrap());
    let app = web::configured(vec![], "Camp", false, true, Some(db), 1001, routes);
    let request = Request::get("/example")
        .header("host", web::ADDRESS)
        .body(Body::empty())
        .unwrap();
    // The app owns the database, so keep it until the response arrives.
    let response = app.clone().oneshot(request).await.unwrap();
    let body = axum::body::to_bytes(response.into_body(), 100)
        .await
        .unwrap();
    assert_eq!(body, "hello");
}
`;

test("a generated shop's checks cover its custom feature crates", t => {
  const root = mkdtempSync(join(tmpdir(), "baskrel custom "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const shop = join(root, "camp");
  execFileSync(cli, ["new", "camp", "--empty", "--headless", "--json", "--non-interactive"], { cwd: root, env });
  const run = line => {
    const [command, ...args] = line.replaceAll("<feature>", "example").split(" ");
    return execFileSync(command, args, { cwd: shop, env, encoding: "utf8", stdio: "pipe" });
  };
  const rules = readFileSync(join(shop, "AGENTS.md"), "utf8");
  const source = join(shop, "custom/example/src/lib.rs");
  const feature = expected => `/// Label a shelf.
pub fn label(sku: &str) -> String {
    format!("shelf:{sku}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_the_shelf() {
        assert_eq!(super::label("mug"), "${expected}");
    }
}
`;
  // Follow the guide in its own order, so a step in the wrong place fails here.
  const section = title => {
    const text = rules.split("\n## ").find(part => part.startsWith(`${title}\n`));
    assert.ok(text, `AGENTS.md has no section: ${title}`);
    return text.split("\n").map(line => line.trim());
  };
  const [build, storage, registry] = [...rules.matchAll(/^   ```rust\n([^`]*)```/gm)].map(match => match[1].replace(/^   /gm, ""));
  assert.ok(registry, "AGENTS.md does not show how to store feature data");
  const migrations = join(shop, "custom/example/migrations");
  let wired = false;
  for (const line of section("Add a feature")) {
    const dependency = line.match(/`(<feature> = \{[^`]*\})`/)?.[1];
    if (dependency) {
      const manifest = join(shop, "Cargo.toml");
      const entry = dependency.replaceAll("<feature>", "example");
      writeFileSync(manifest, readFileSync(manifest, "utf8").replace("[dependencies]\n", `[dependencies]\n${entry}\n`));
      wired = true;
    } else if (line.startsWith("cargo ")) {
      run(line);
      if (line.startsWith("cargo +stable new ")) {
        writeFileSync(source, storage + "\n" + feature("shelf:mug"));
        const sqlx = readFileSync(join(shop, "Cargo.toml"), "utf8").match(/^sqlx = .*$/m)[0];
        const manifest = join(shop, "custom/example/Cargo.toml");
        writeFileSync(manifest, `${readFileSync(manifest, "utf8")}axum = { version = "0.8", default-features = false }\n${sqlx}\n`);
        writeFileSync(join(shop, "custom/example/build.rs"), build);
        mkdirSync(migrations);
        writeFileSync(join(migrations, "0001_notes.sql"), "CREATE TABLE store.example_notes (id bigint PRIMARY KEY, note text NOT NULL);\nINSERT INTO store.example_notes VALUES (1, 'hello');\n");
        writeFileSync(join(shop, "src/features.rs"), registry);
        writeFileSync(join(shop, "tests/example.rs"), featureTest);
      }
    }
  }
  assert.ok(wired, "AGENTS.md does not show how to wire a feature");

  // A manual update refreshes the lockfile only after every change is in.
  const merge = section("Update by hand").find(line => line.startsWith("Take new pins"));
  const order = ["add your feature dependency lines", "the other shared changes", "cargo +stable check --workspace"].map(step => merge?.indexOf(step) ?? -1);
  assert.ok(order[0] >= 0 && order[0] < order[1] && order[1] < order[2], "AGENTS.md refreshes Cargo.lock too early");

  const checks = section("Check the work").filter(line => line.startsWith("cargo "));
  const output = checks.map(run).join("");
  assert.match(output, /labels_the_shelf \.\.\. ok/);
  assert.match(output, /registered_features_start_on_a_new_and_an_existing_database \.\.\. ok/);
  assert.match(output, /reads_a_saved_note_through_the_shop \.\.\. ok/);

  // The documented build script must notice a migration added later.
  const added = join(migrations, "0002_broken.sql");
  writeFileSync(added, "SELECT missing_column;\n");
  const databaseCheck = checks.find(line => line.includes("--test features"));
  assert.throws(() => run(databaseCheck), error => /Feature migration failed/.test(error.stdout + error.stderr));
  rmSync(added);
  run(databaseCheck);
  assert.match(output, /"ok":true/);
  const testCommand = checks.find(line => line.startsWith("cargo +stable test "));
  assert.ok(testCommand, "AGENTS.md does not document the tests");

  writeFileSync(source, storage + "\n" + feature("wrong"));
  assert.throws(() => run(testCommand), error => /labels_the_shelf/.test(error.stdout));
  writeFileSync(source, "pub fn broken( {}\n");
  assert.throws(() => run(testCommand), error => /could not compile `example`/.test(error.stderr));
});

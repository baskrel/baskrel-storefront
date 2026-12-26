// Prove with real Cargo that the checks a generated shop documents build and
// test a feature crate under custom/. The example feature exists only here.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { test } = require("node:test");

const cli = resolve(process.argv[2] || "./cli/target/debug/baskrel");
// Keep the shop's builds apart. Sharing the checkout's target directory can leave
// test binaries there that still point into the temporary shop.
const target = resolve(process.env.CARGO_TARGET_DIR || "target", "generated-shop");
const env = { ...process.env, CARGO_TARGET_DIR: target };

test("a generated shop's checks cover its custom feature crates", t => {
  const root = mkdtempSync(join(tmpdir(), "baskrel custom "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const shop = join(root, "camp");
  execFileSync(cli, ["new", "camp", "--empty", "--headless", "--json", "--non-interactive"], { cwd: root, env });
  const run = line => {
    const [command, ...args] = line.replace("<feature>", "example").split(" ");
    return execFileSync(command, args, { cwd: shop, env, encoding: "utf8", stdio: "pipe" });
  };
  const rules = readFileSync(join(shop, "AGENTS.md"), "utf8");
  const documented = start => {
    const line = rules.split("\n").find(line => line.startsWith(start));
    assert.ok(line, `AGENTS.md does not document: ${start}`);
    return line;
  };

  run(documented("cargo +stable new "));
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
  writeFileSync(source, feature("shelf:mug"));
  // The one line of wiring the rules allow in the shared manifest.
  const manifest = join(shop, "Cargo.toml");
  writeFileSync(manifest, readFileSync(manifest, "utf8").replace("[dependencies]\n", '[dependencies]\nexample = { path = "custom/example" }\n'));
  run(documented("cargo +stable check "));
  run(documented("cargo +stable fmt "));
  run(documented("cargo +stable clippy "));
  assert.match(run(documented("cargo +stable test ")), /labels_the_shelf \.\.\. ok/);
  assert.equal(JSON.parse(run(documented("cargo +stable run "))).ok, true);

  writeFileSync(source, feature("wrong"));
  assert.throws(() => run(documented("cargo +stable test ")), error => /labels_the_shelf/.test(error.stdout));
  writeFileSync(source, "pub fn broken( {}\n");
  assert.throws(() => run(documented("cargo +stable test ")), error => /could not compile `example`/.test(error.stderr));
});

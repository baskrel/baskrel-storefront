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
      if (line.startsWith("cargo +stable new ")) writeFileSync(source, feature("shelf:mug"));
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
  assert.match(output, /"ok":true/);
  const testCommand = checks.find(line => line.startsWith("cargo +stable test "));
  assert.ok(testCommand, "AGENTS.md does not document the tests");

  writeFileSync(source, feature("wrong"));
  assert.throws(() => run(testCommand), error => /labels_the_shelf/.test(error.stdout));
  writeFileSync(source, "pub fn broken( {}\n");
  assert.throws(() => run(testCommand), error => /could not compile `example`/.test(error.stderr));
});

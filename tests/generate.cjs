// Run the installed CLI against real generated code, PostgreSQL and Chromium.
// Use a shared build cache across the two disposable projects.
const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const { once } = require("node:events");
const { existsSync, mkdtempSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

const cli = resolve(process.argv[2] || "./cli/target/debug/baskrel");
const origin = "http://127.0.0.1:4317";
const env = { ...process.env, CARGO_TARGET_DIR: resolve(process.env.CARGO_TARGET_DIR || "target") };

function run(cwd, ...args) {
  const output = execFileSync(cli, [...args, "--json", "--non-interactive"], { cwd, env, encoding: "utf8" });
  const report = JSON.parse(output);
  assert.equal(report.ok, true);
  return report;
}

async function serve(cwd, check) {
  const app = spawn(cli, ["dev", "--json"], { cwd, env, stdio: ["ignore", "pipe", "inherit"] });
  const exited = once(app, "exit");
  try {
    const lines = createInterface({ input: app.stdout });
    const first = await lines[Symbol.asyncIterator]().next();
    assert.ok(!first.done, "server exited without a readiness message");
    const ready = JSON.parse(first.value);
    assert.equal(ready.ok, true, ready.error);
    assert.equal(new URL(ready.url).origin, origin);
    await check(ready);
  } finally {
    if (app.exitCode === null) app.kill("SIGTERM");
    const [code] = await exited;
    assert.equal(code, 0);
    assert.ok(!existsSync(join(cwd, "local/pgdata/postmaster.pid")));
  }
}

test("new, doctor, pickup, restart, import and headless using only the generated store", async t => {
  const root = mkdtempSync(join(tmpdir(), "baskrel projects "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const shop = join(root, "field-shop");
  const created = run(root, "new", "field-shop", "--demo");
  assert.equal(created.database, "postgresql");
  assert.equal(created.products, 18);
  assert.equal(run(shop, "doctor").checkout, "passed");

  const browser = await chromium.launch({ executablePath: process.env.SITE_CHROMIUM });
  t.after(() => browser.close());
  const page = await browser.newPage();
  const checkStock = async expected => {
    const url = origin + "/stock?sku=woo-beanie";
    const item = await (await page.request.get(url)).json();
    assert.equal(item.online, expected);
    const result = execFileSync(process.execPath, [join(__dirname, "../mcp/check.mjs")], { cwd: shop, encoding: "utf8" });
    assert.deepEqual(JSON.parse(result.slice(result.indexOf("{"))), item);
  };

  await serve(shop, async ready => {
    await checkStock(2);
    await page.goto(ready.url);
    await page.locator('a[href="/products/woo-beanie"]').first().click();
    await page.locator('form[action="/cart/add"] button').click();
    await page.locator('a[href="/checkout"]').click();
    const email = page.getByLabel("Guest email");
    assert.equal(await email.evaluate(input => input.required), true);
    await email.fill("ali@example.test");
    await page.locator('form[action="/checkout"] button').click();
    await page.waitForURL(origin + "/orders/1001");
    await checkStock(1);
  });
  await serve(shop, async () => checkStock(1));
  const csv = join(shop, "tests/legacy.csv");
  const preview = run(shop, "import", "woocommerce", csv, "--dry-run");
  assert.equal(preview.products, 6);
  assert.equal(run(shop, "doctor").products, 18);
  assert.equal(run(shop, "import", "woocommerce", csv).products, 6);
  assert.equal(run(shop, "doctor").products, 6);
  assert.equal(run(shop, "import", "demo").products, 18);
  await serve(shop, async () => checkStock(1));

  assert.equal(run(root, "new", "api", "--headless").products, 0);
  await serve(join(root, "api"), async ready => {
    assert.equal(ready.url, origin + "/products.json");
    assert.deepEqual(await (await page.request.get(ready.url)).json(), []);
    assert.equal((await page.request.get(origin)).status(), 404);
  });
});

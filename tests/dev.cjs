// Run after cargo build. Edits and orders stay in a disposable shop.
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

const origin = "http://127.0.0.1:4317";

async function start(t, cwd, command) {
  const executable = path.resolve(process.argv[2] || "./target/debug/baskrel-storefront");
  const app = spawn(executable, [command], { cwd, stdio: ["ignore", "pipe", "inherit"] });
  const stopped = once(app, "exit");
  const stop = async () => {
    if (app.exitCode === null && !app.killed) app.kill();
    await stopped;
  };
  t.after(stop);
  // Don't send requests to a different process if the port is occupied.
  for await (const line of createInterface({ input: app.stdout })) {
    if (line === "Open " + origin + "/") return stop;
  }
  throw Error(command + " did not start");
}

test("live edits recover from errors and preserve cart and inventory", { timeout: 45000 }, async t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "baskrel-dev-"));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  for (const dir of ["assets", "templates"]) {
    fs.cpSync(path.join(__dirname, "..", dir), path.join(cwd, dir), { recursive: true });
  }
  fs.writeFileSync(path.join(cwd, "baskrel.toml"), 'name = "Example"\ncatalogue = "demo"\nheadless = false\n');
  const stop = await start(t, cwd, "dev");
  const browser = await chromium.launch({ executablePath: process.env.SITE_CHROMIUM });
  t.after(() => browser.close());
  const page = await browser.newPage();
  page.setDefaultTimeout(7000);
  const products = await (await page.request.get(origin + "/products.json")).json();
  const item = products.find(p => p.online >= 2);
  async function addItem() {
    await page.goto(origin + "/products/" + encodeURIComponent(item.sku));
    await page.locator('form[action="/cart/add"] button').click();
    await page.waitForURL(origin + "/cart");
  }
  await addItem();
  await page.locator('a[href="/checkout"]').click();
  const email = page.locator('input[name="email"]');
  if (await email.count()) await email.fill("guest@example.org");
  await page.locator('form[action="/checkout"] button').click();
  await page.waitForURL(/\/orders\/\d+$/);
  await addItem();

  async function edit(change, status = 200) {
    const response = page.waitForResponse(r => r.request().isNavigationRequest());
    const loaded = page.waitForEvent("load");
    change();
    const [navigation] = await Promise.all([response, loaded]);
    assert.equal(navigation.status(), status);
    assert.equal(page.url(), origin + "/cart");
  }
  const base = path.join(cwd, "templates", "base.html");
  const html = fs.readFileSync(base, "utf8");
  await edit(() => fs.writeFileSync(base, html.replace("<body>", '<body data-units="{{ cart.units }}">')));
  assert.equal(await page.locator("body").getAttribute("data-units"), "1");
  const style = path.join(cwd, "assets", "shop.css");
  await edit(() => fs.appendFileSync(style, "\nbody { letter-spacing: 3px }"));
  assert.equal(await page.locator("body").evaluate(el => getComputedStyle(el).letterSpacing), "3px");
  const image = page.locator("main article img").first();
  const url = await image.getAttribute("src");
  const art = path.join(cwd, "assets", path.basename(url));
  await edit(() => fs.writeFileSync(art, '<svg xmlns="http://www.w3.org/2000/svg" width="41" height="19"/>'));
  assert.equal(await image.evaluate(img => img.naturalWidth), 41);
  await edit(() => fs.writeFileSync(base, "{% if %}"), 500);
  assert.match(await page.locator("main").innerText(), /base\.html/);
  await edit(() => fs.writeFileSync(base, html));
  assert.equal(await page.locator("main article").count(), 1);
  const stock = await page.request.get(origin + "/stock?sku=" + encodeURIComponent(item.sku));
  assert.equal((await stock.json()).online, item.online - 1);

  // Even a known name must not expose files outside the theme.
  const secret = path.join(cwd, "secret");
  fs.writeFileSync(secret, "private-value");
  fs.writeFileSync(path.join(cwd, "assets", "extra.svg"), "private-value");
  assert.equal((await page.request.get(origin + "/assets/extra.svg")).status(), 404);
  if (process.platform !== "win32") {
    fs.unlinkSync(art);
    fs.symlinkSync(secret, art);
    assert.equal((await page.request.get(origin + url)).status(), 404);
    fs.unlinkSync(base);
    fs.symlinkSync(secret, base);
    const error = await page.request.get(origin);
    assert.equal(error.status(), 500);
    assert.doesNotMatch(await error.text(), /private-value/);
  }
  await page.close();
  await stop();

  await start(t, cwd, "import-demo");
  const client = await browser.newPage();
  const embedded = await client.goto(origin);
  assert.equal(embedded.status(), 200);
  assert.equal(await client.locator("script").count(), 0);
  assert.equal((await client.request.get(origin + "/__dev/revision")).status(), 404);
  assert.equal((await client.request.get(origin + "/assets/reload.js")).status(), 404);
  assert.equal((await client.request.get(origin + url)).status(), 200);
});

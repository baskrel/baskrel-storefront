// Exercise the public demo with JavaScript disabled. Start a disposable process
// and wait for its own announcement so a busy port never targets another shop.
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

const origin = "http://127.0.0.1:4317";

async function start(t) {
  const app = spawn(process.argv[2] || "./target/debug/baskrel-storefront", ["import-demo"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const stopped = once(app, "exit");
  t.after(async () => {
    if (app.exitCode === null) app.kill();
    await stopped;
  });
  for await (const line of createInterface({ input: app.stdout })) {
    if (line === "Open " + origin + "/") return;
  }
  throw Error("The demo did not start");
}

async function checkLayout(page) {
  await page.waitForLoadState("load");
  const { overflow, broken } = await page.evaluate(() => ({
    overflow: document.documentElement.scrollWidth > window.innerWidth,
    broken: [...document.images].filter(img => !img.naturalWidth).map(img => img.src),
  }));
  assert.deepEqual({ overflow, broken }, { overflow: false, broken: [] }, page.url());
}

test("shop the imported catalogue, edit a cart and claim the last online units", { timeout: 45000 }, async t => {
  await start(t);
  const browser = await chromium.launch({ executablePath: process.env.SITE_CHROMIUM });
  t.after(() => browser.close());
  const page = await browser.newPage({ javaScriptEnabled: false });
  page.setDefaultTimeout(5000);
  const unexpected = [];
  page.on("request", req => {
    if (new URL(req.url()).origin !== origin) unexpected.push(req.url());
  });
  page.on("response", res => {
    if (!res.ok() && res.status() !== 303) unexpected.push(res.status() + " " + res.url());
  });
  const stock = async sku => (await page.request.get(origin + "/stock?sku=" + sku)).json();
  const cards = page.locator("main article");
  const product = sku => page.locator('main a[href="/products/' + sku + '"]').first();
  const card = sku => cards.filter({ has: page.locator('a[href="/products/' + sku + '"]') });

  await page.goto(origin);
  assert.equal(await cards.count(), 18);
  for (const width of [1440, 992, 768, 390, 320]) {
    await page.setViewportSize({ width, height: 840 });
    await checkLayout(page);
  }
  assert.equal(await cards.locator("img").count(), 18);
  assert.equal(new Set(await cards.locator("img").evaluateAll(images => images.map(i => i.src))).size, 18);
  await page.locator('a[href*="category=Accessories"]').click();
  assert.equal(await cards.count(), 5);
  const search = page.locator('[name="q"]');
  await search.fill("HOODIE");
  await search.press("Enter");
  assert.equal(await cards.count(), 0);
  await search.fill("beANie");
  await search.press("Enter");
  assert.equal(await cards.count(), 2);
  await product("woo-beanie").click();
  await checkLayout(page);
  await page.locator('input[name="quantity"]').fill("2");
  await page.locator('form[action="/cart/add"] button').click();
  await page.waitForURL(origin + "/cart");
  await checkLayout(page);
  const beanie = card("woo-beanie");
  const atLimit = beanie.locator('button[value="3"]');
  assert.equal(await atLimit.isDisabled(), true);
  await beanie.locator('button[value="1"]').click();
  await beanie.locator('button[value="2"]').click();
  await page.locator('main a[href="/"]').first().click();
  await card("woo-tshirt").locator("button").click();
  await page.waitForURL(origin + "/cart");
  assert.equal(await page.locator("[data-total-cents]").getAttribute("data-total-cents"), "5400");
  assert.equal((await stock("woo-beanie")).online, 2);

  const other = await browser.newPage({ javaScriptEnabled: false });
  other.setDefaultTimeout(5000);
  await other.goto(origin);
  await other.locator("article").filter({ has: other.locator('a[href="/products/woo-beanie"]') }).locator("button").click();
  await other.locator('a[href="/checkout"]').click();

  await page.locator('a[href="/checkout"]').click();
  await checkLayout(page);
  await page.locator('input[value="afternoon"]').check();
  await page.locator('form[action="/checkout"] button').click();
  await page.waitForURL(/\/orders\/\d+$/);
  await checkLayout(page);
  await page.reload();
  assert.equal(await page.locator("[data-total-cents]").getAttribute("data-total-cents"), "5400");
  assert.equal((await stock("woo-beanie")).online, 0);
  assert.equal((await stock("woo-beanie")).on_hand, 1);
  assert.equal((await stock("woo-tshirt")).on_hand, 2);

  const denied = await other.request.get(page.url());
  assert.equal(denied.status(), 404);
  const [conflict] = await Promise.all([
    other.waitForResponse(res => res.url() === origin + "/checkout"),
    other.locator('form[action="/checkout"] button').click(),
  ]);
  assert.equal(conflict.status(), 409);
  await other.locator('main a[href="/cart"]').first().click();
  assert.equal(await other.locator('a[href="/checkout"]').count(), 0);
  await other.locator('button[value="0"]').last().click();
  assert.equal(await other.locator("main article").count(), 0);
  assert.deepEqual(unexpected, []);
});

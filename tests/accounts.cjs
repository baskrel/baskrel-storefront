const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { cp, mkdtemp, readFile, rm, writeFile } = require("node:fs/promises");
const { join, resolve } = require("node:path");
const assert = require("node:assert/strict");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

async function preview(t, mode, live = false) {
  const cwd = mode === "account-shop" ? await mkdtemp(resolve("target/account-shop-")) : undefined;
  if (cwd) await writeFile(join(cwd, "baskrel.toml"), 'name = "Example"\ncatalogue = "demo"\nheadless = false\n');
  if (live) {
    for (const dir of ["assets", "templates"]) {
      await cp(dir, join(cwd, dir), { recursive: true });
    }
  }
  const app = spawn(resolve("target/debug/baskrel-storefront"), live ? [mode, "--live"] : [mode], {
    cwd,
    stdio: ["ignore", "pipe", "inherit"],
  });
  const stopped = once(app, "exit");
  t.after(async () => {
    if (app.exitCode === null) app.kill();
    await stopped;
    if (cwd) await rm(cwd, { recursive: true });
  });
  let inbox;
  let url;
  for await (const line of createInterface({ input: app.stdout })) {
    if (line.startsWith("Demo inbox: ")) inbox = line.slice("Demo inbox: ".length);
    if (line.startsWith("Open http://localhost:4317/ ")) {
      url = "http://localhost:4317/account";
      break;
    }
  }
  if (!url || !inbox) throw Error("Account demo did not start");

  const browser = await chromium.launch({ executablePath: process.env.SITE_CHROMIUM });
  t.after(() => browser.close());
  return { browser, inbox, url };
}

test("register locally and sign back in with a virtual passkey", { timeout: 30000 }, async t => {
  const { browser, inbox, url } = await preview(t, "account-demo");
  const page = await browser.newPage();
  page.setDefaultTimeout(5000);
  const client = await page.context().newCDPSession(page);
  await client.send("WebAuthn.enable");
  await client.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2", transport: "internal", hasUserVerification: true,
      hasResidentKey: true, isUserVerified: true, automaticPresenceSimulation: true,
    },
  });
  const email = "ali@example.test";
  await page.goto(url);
  await page.getByLabel("Demo email").fill(email);
  await page.getByText("Register", { exact: true }).click();
  await page.locator("[name=code]").fill(await readFile(join(inbox, email), "utf8"));
  await page.getByText("Verify email").click();
  await page.getByText("Add a passkey").click();
  await page.getByText("Passkey saved.").waitFor();
  await page.getByText("Sign out", { exact: true }).click();
  await page.getByLabel("Demo email").fill(email);
  await page.getByText("Sign in with a passkey").click();
  await page.getByText(`Verified email: ${email}`).waitFor();
});

for (const theme of ["embedded", "live"]) {
  test(`two browsers see only their own purchases on desktop and mobile (${theme})`,
    { timeout: 45000 }, t => purchases(t, theme === "live"));
}

async function purchases(t, live) {
  const { browser, inbox, url } = await preview(t, "account-shop", live);
  const pages = [];
  for (const name of ["ali", "sam"]) {
    const page = await browser.newPage();
    pages.push(page);
    page.setDefaultTimeout(5000);
    await page.goto(url);
    const email = `${name}@example.test`;
    await page.getByLabel("Demo email").fill(email);
    await page.getByText("Register", { exact: true }).click();
    await page.locator("[name=code]").fill(await readFile(join(inbox, email), "utf8"));
    await page.getByText("Verify email").click();
    await page.getByText("No active orders.").waitFor();
    await page.locator(".brand").click();
    await page.locator('form[action="/cart/add"] button:enabled').first().click();
    await page.getByText("Checkout", { exact: true }).click();
    await page.getByText("Place demo order").click();
    await page.getByText("Order confirmed").waitFor();
  }
  for (const [index, page] of pages.entries()) {
    await page.goto(url + "/orders");
    await page.getByLabel("Search orders").waitFor();
    const row = page.locator(".purchases li");
    assert.equal(await row.count(), 1);
    assert.match(await row.innerText(), new RegExp(`#${1001 + index}`));
    for (const width of [1200, 360]) {
      await page.setViewportSize({ width, height: 800 });
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      const number = await row.locator("strong").first().boundingBox();
      const total = await row.locator("strong").last().boundingBox();
      assert.equal(total.y > number.y, width === 360);
      const link = row.getByRole("link", { name: `#${1001 + index}` });
      await link.focus();
      await page.keyboard.press("Enter");
      await page.getByRole("heading", { name: `Order #${1001 + index}` }).waitFor();
      await page.getByRole("heading", { name: "Timeline" }).waitFor();
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      const facts = page.locator("article dt");
      assert.deepEqual(await facts.allTextContents(), ["Lifecycle", "Balance", "Fulfilment"]);
      const first = await facts.first().boundingBox();
      const last = await facts.last().boundingBox();
      assert.equal(last.y > first.y, width === 360);
      await page.keyboard.press("Tab");
      await page.keyboard.press("Enter");
      await page.keyboard.press("Tab");
      assert.equal(await page.evaluate(() => document.activeElement.textContent), "Back to orders");
      await page.keyboard.press("Enter");
      await link.waitFor();
    }
  }
  const [page] = pages;
  const denied = async () => {
    for (const id of [1001, 9999]) {
      const response = await page.request.get(`${url}/orders/${id}`);
      assert.equal(response.status(), 404);
      assert.equal(response.headers()["cache-control"], "no-store");
      assert.equal(await response.text(), "");
    }
  };
  await page.getByRole("button", { name: "Sign out" }).click();
  await denied();
  const email = "sam@example.test";
  await page.getByLabel("Demo email").fill(email);
  await page.getByText("Sign in by email", { exact: true }).click();
  await page.locator("[name=code]").fill(await readFile(join(inbox, email), "utf8"));
  await page.getByText("Verify email").click();
  await page.getByRole("link", { name: "#1002" }).waitFor();
  await denied();
}

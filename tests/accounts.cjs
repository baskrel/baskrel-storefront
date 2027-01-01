const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { mkdtemp, readFile, rm } = require("node:fs/promises");
const { join, resolve } = require("node:path");
const assert = require("node:assert/strict");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

async function preview(t, mode) {
  const cwd = mode === "account-shop" ? await mkdtemp(resolve("target/account-shop-")) : undefined;
  const app = spawn(resolve("target/debug/baskrel-storefront"), [mode], {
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

test("two browsers see only their own purchases on desktop and mobile", { timeout: 45000 }, async t => {
  const { browser, inbox, url } = await preview(t, "account-shop");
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
    }
  }
});

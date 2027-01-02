// Only connects to the synthetic process started by this test.
const assert = require("node:assert/strict");
const { existsSync } = require("node:fs");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

test("two configurations remain distinct when one is edited", { timeout: 45000 }, async t => {
  const executable = process.env.PICKER_SAMPLE;
  assert.ok(executable && existsSync(executable), "build the synthetic example first");
  const app = spawn(executable, [], { stdio: ["ignore", "pipe", "inherit"] });
  const stopped = once(app, "exit");
  t.after(async () => {
    if (app.exitCode === null) app.kill();
    await stopped;
  });
  let origin;
  for await (const line of createInterface({ input: app.stdout })) {
    if (line.startsWith("Open ")) { origin = line.slice(5); break; }
  }
  assert.match(origin, /^http:\/\/127\.0\.0\.1:\d+$/);
  const browser = await chromium.launch({ executablePath: process.env.SITE_CHROMIUM });
  t.after(() => browser.close());
  const shopper = await browser.newContext({ javaScriptEnabled: false });
  const page = await shopper.newPage();
  page.setDefaultTimeout(5000);
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto(origin + "/picker/box");
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => document.activeElement.id), "choice-0");
  await page.keyboard.press("ArrowUp");
  assert.equal(await page.getByLabel("Apple", { exact: true }).inputValue(), "1");
  const add = async name => {
    await page.goto(origin + "/picker/box");
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
    assert.ok(await page.getByText("Required: 0 of 1 selected").isVisible());
    await page.getByLabel(name, { exact: true }).fill("1");
    await page.getByRole("button", { name: "Update quote" }).click();
    assert.ok(await page.getByRole("heading", { name: "Reviewed selection" }).isVisible());
    assert.ok(await page.getByText("Required: 1 of 1 selected").isVisible());
    assert.ok(await page.locator("section").getByText(name, { exact: true }).isVisible());
    for (const text of ["Base", "Discount", "Tax"]) {
      assert.ok(await page.getByText(text, { exact: true }).isVisible());
    }
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
    await page.getByRole("button", { name: "Accept reviewed choices" }).click();
  };
  await add("Apple");
  await add("Pear");
  await page.goto(origin + "/picker/cart");
  let entries = page.locator("main li");
  assert.equal(await entries.count(), 2);
  assert.match(await entries.nth(0).innerText(), /Apple/);
  assert.match(await entries.nth(1).innerText(), /Pear/);
  await entries.nth(0).getByRole("link", { name: "Edit" }).click();
  await page.getByLabel("Apple", { exact: true }).fill("0");
  await page.getByLabel("Pear", { exact: true }).fill("1");
  await page.getByRole("button", { name: "Update quote" }).click();
  await page.getByRole("button", { name: "Accept reviewed choices" }).click();
  await page.goto(origin + "/picker/cart");
  entries = page.locator("main li");
  assert.equal(await entries.count(), 2);
  assert.match(await entries.nth(0).innerText(), /Pear/);
  assert.match(await entries.nth(1).innerText(), /Pear/);

  const other = await browser.newContext({ javaScriptEnabled: false });
  t.after(() => other.close());
  const bob = await other.newPage();
  await bob.goto(origin + "/picker/cart");
  assert.equal(await bob.locator("main li").count(), 0);

  await page.goto(origin + "/picker/box");
  await page.getByLabel("Apple", { exact: true }).fill("1");
  await page.getByRole("button", { name: "Update quote" }).click();
  let token = await page.locator('input[name="token"]').inputValue();
  const appliedApple = token;
  const submit = (context, path) => context.request.post(origin + path, {
    headers: { Origin: origin }, form: { token },
  });
  assert.equal((await submit(other, "/picker/box/add")).status(), 409);
  assert.equal((await submit(page.context(), "/picker/other/add")).status(), 409);
  const replies = await Promise.all([
    submit(page.context(), "/picker/box/add"),
    submit(page.context(), "/picker/box/add"),
  ]);
  assert.deepEqual(replies.map(reply => reply.status()), [200, 200]);
  await page.goto(origin + "/picker/cart");
  assert.equal(await page.locator("main li").count(), 3);

  await page.goto(origin + "/picker/box");
  await page.getByLabel("Pear", { exact: true }).fill("1");
  await page.getByRole("button", { name: "Update quote" }).click();
  token = await page.locator('input[name="token"]').inputValue();
  assert.equal((await page.request.post(origin + "/control/price", { headers: { Origin: origin } })).status(), 200);
  const changed = await submit(page.context(), "/picker/box/add");
  assert.equal(changed.status(), 409);
  const changedHtml = await changed.text();
  assert.match(changedHtml, /\$12\.00/);
  assert.match(changedHtml, /\$15\.00/);
  await page.getByRole("button", { name: "Accept reviewed choices" }).click();
  assert.match(await page.locator("main").innerText(), /Terms changed/);
  assert.match(await page.locator("main").innerText(), /\$15\.00/);
  await page.getByRole("button", { name: "Accept reviewed choices" }).click();
  await page.goto(origin + "/picker/cart");
  assert.equal(await page.locator("main li").count(), 4);
  for (const width of [320, 1200]) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(origin + "/picker/box");
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
    assert.ok(await page.getByLabel("Apple", { exact: true }).isVisible());
  }

  await page.goto(origin + "/picker/cart");
  const before = await entries.allInnerTexts();
  const edit = await entries.first().getByRole("link", { name: "Edit" }).evaluate(link => link.href);
  const pendingEdit = await page.context().newPage();
  const stale = await page.context().newPage();
  const fruit = (tab, name) => tab.getByLabel(name, { exact: true });
  const update = tab => tab.getByRole("button", { name: "Update quote" }).click();
  for (const tab of [page, pendingEdit, stale]) {
    await tab.goto(tab === pendingEdit ? edit : origin + "/picker/box");
    if (tab === pendingEdit) await fruit(tab, "Pear").fill("0");
    await fruit(tab, "Apple").fill("1");
    if (tab !== stale) {
      await update(tab);
      assert.ok(await tab.getByRole("heading", { name: "Reviewed selection" }).isVisible());
    }
  }
  const control = origin + "/control/availability";
  assert.equal((await page.request.post(control)).status(), 403);
  assert.equal((await page.request.post(control, { headers: { Origin: origin } })).status(), 200);
  for (const tab of [page, pendingEdit]) {
    const [response] = await Promise.all([
      tab.waitForResponse(origin + "/picker/box/add"),
      tab.getByRole("button", { name: "Accept reviewed choices" }).click(),
    ]);
    assert.equal(response.status(), 409);
    assert.match(await tab.getByRole("alert").innerText(), /unavailable/);
  }
  const [rejected] = await Promise.all([
    stale.waitForResponse(origin + "/picker/box/quote"), update(stale),
  ]);
  assert.equal(rejected.status(), 422);
  assert.match(await stale.getByRole("alert").innerText(), /unavailable/);
  token = appliedApple;
  assert.equal((await submit(page.context(), "/picker/box/add")).status(), 200);
  await page.goto(origin + "/picker/cart");
  assert.deepEqual(await entries.allInnerTexts(), before);
  await page.goto(origin + "/picker/box");
  assert.ok(await fruit(page, "Apple").isDisabled());
  assert.ok(await page.getByText("Unavailable", { exact: true }).isVisible());
  await add("Pear");
  await page.goto(origin + "/picker/cart");
  assert.equal(await entries.count(), 5);
  assert.match(await entries.last().innerText(), /Pear/);
});

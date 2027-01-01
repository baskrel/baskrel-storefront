const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { readFile } = require("node:fs/promises");
const { join } = require("node:path");
const { createInterface } = require("node:readline");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

test("register locally and sign back in with a virtual passkey", { timeout: 30000 }, async t => {
  const app = spawn("./target/debug/baskrel-storefront", ["account-demo"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const stopped = once(app, "exit");
  t.after(async () => {
    if (app.exitCode === null) app.kill();
    await stopped;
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

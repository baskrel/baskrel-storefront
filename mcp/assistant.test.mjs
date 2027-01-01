import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { after, before, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";

const beanie = {
  sku: "woo-beanie", product: "Beanie", currency: "CAD", unit_price_cents: 1800,
  on_hand: 3, online: 2, walk_ins: 1,
};
const shirt = {
  sku: "woo-tshirt", product: "T-Shirt", currency: "CAD", unit_price_cents: 1800,
  on_hand: 3, online: 3, walk_ins: 0,
};

const requests = [];
const client = new Client({ name: "stock-test", version: "1.0.0" });
const read = args => client.callTool({ name: "get_stock", arguments: args });
let reply;
const shop = createServer((req, res) => {
  requests.push([req.method, req.url]);
  const item = reply(req, res);
  if (!res.writableEnded) {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify(item));
  }
});

before(async () => {
  shop.listen(4317, "127.0.0.1");
  await once(shop, "listening");
  await client.connect(new StdioClientTransport({
    command: process.execPath,
    args: [fileURLToPath(new URL("./assistant.mjs", import.meta.url))],
  }));
});

beforeEach(() => {
  requests.length = 0;
  reply = req => req.url === "/stock?sku=woo-tshirt" ? shirt : beanie;
});

after(async () => {
  await client.close();
  if (shop.listening) shop.close();
});

test("the stdio connector reads live stock by SKU", async () => {
  const { tools } = await client.listTools();
  assert.deepEqual(tools.map(tool => tool.name), ["get_stock"]);

  for (const [args, item] of [[{}, beanie], [{ sku: "woo-tshirt" }, shirt]]) {
    const result = await read(args);
    assert.deepEqual(result.structuredContent, item);
    assert.deepEqual(JSON.parse(result.content[0].text), item);
  }
  const sold = { ...beanie, on_hand: 2, online: 1 };
  reply = () => sold;
  assert.deepEqual((await read({})).structuredContent, sold);
  assert.deepEqual(requests, [
    ["GET", "/stock?sku=woo-beanie"],
    ["GET", "/stock?sku=woo-tshirt"],
    ["GET", "/stock?sku=woo-beanie"],
  ]);
});

test("invalid SKUs and unexpected arguments do not reach the store", async () => {
  for (const args of [
    { sku: "" }, { sku: "a.b" }, { sku: "-beanie" }, { sku: "x".repeat(65) }, { sku: "beanie&x=1" }, { sku: "é" },
    { sku: "woo-beanie", url: "/other" },
  ]) {
    assert.equal((await read(args)).isError, true);
  }
  assert.deepEqual(requests, []);

  const sku = "A-2_" + "9".repeat(60);
  reply = () => ({ ...beanie, sku, online: 0 });
  assert.equal((await read({ sku })).structuredContent.sku, sku);
  assert.deepEqual(requests, [["GET", "/stock?sku=" + sku]]);
});

test("a different item or invalid inventory never becomes a stock answer", async () => {
  for (const fields of [
    { sku: "woo-tshirt" }, { product: " " }, { currency: "USD" }, { unit_price_cents: 1.2 },
    { on_hand: -1 }, { online: 3 }, { walk_ins: -1 }, { private_note: "do not relay" },
  ]) {
    reply = () => ({ ...beanie, ...fields });
    const result = await read({ sku: "woo-beanie" });
    assert.equal(result.isError, true);
    assert.equal(result.structuredContent, undefined);
    assert.doesNotMatch(JSON.stringify(result), /do not relay/);
  }
});

test("unavailable stock fails without following redirects or relaying errors", async () => {
  for (const status of [404, 503, 302, 200]) {
    reply = (_, res) => res.writeHead(status, { Location: "/other" }).end("do not relay");
    const result = await read({});
    assert.equal(result.isError, true);
    assert.equal(result.structuredContent, undefined);
    assert.doesNotMatch(JSON.stringify(result), /do not relay/);
  }
  assert.deepEqual(requests, Array(4).fill(["GET", "/stock?sku=woo-beanie"]));
});

test("the command-line probe reports the chosen item and exits nonzero on failure", async () => {
  const probe = (...args) => promisify(execFile)(process.execPath, ["check.mjs", ...args], {
    cwd: import.meta.dirname, timeout: 10_000,
  });
  for (const [args, item] of [[[], beanie], [["woo-tshirt"], shirt]]) {
    const { stdout } = await probe(...args);
    assert.deepEqual(JSON.parse(stdout.slice(stdout.indexOf("{"))), item);
  }
  reply = (_, res) => res.writeHead(404).end("do not relay");
  await assert.rejects(probe("missing"), error => {
    assert.equal(error.code, 1);
    assert.equal(error.stdout, "");
    assert.doesNotMatch(error.stderr, /do not relay/);
    return true;
  });
});

test("private history discovery and each call require the live connection", async () => {
  const { mkdtemp, writeFile, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const dir = await mkdtemp(`${tmpdir()}/history-`);
  const file = `${dir}/assistant-1`;
  await writeFile(file, "A".repeat(43));
  const history = new Client({name: "history-test", version: "1"});
  try {
    await history.connect(new StdioClientTransport({command:process.execPath,args:[fileURLToPath(new URL("./history.mjs",import.meta.url)),file]}));
    reply = req => {
      assert.equal(req.headers.host,"localhost:4317");
      assert.equal(req.headers.authorization,`Bearer ${"A".repeat(43)}`);
      return {available:true};
    };
    assert.deepEqual((await history.listTools()).tools.map(t=>t.name), ["list_orders","search_orders","order_detail","order_status"]);
    reply = () => ({orders:[{id:45}],total:1});
    const page=await history.callTool({name:"list_orders",arguments:{}});
    assert.equal(JSON.parse(page.content[0].text).orders[0].id,45);
    assert.equal((await history.callTool({name:"order_detail", arguments:{id:45,company:2}})).isError,true);
    reply = (_,res) => res.writeHead(403).end("private error");
    assert.deepEqual((await history.listTools()).tools,[]);
    const denied=await history.callTool({name:"order_status",arguments:{id:45}});
    assert.equal(denied.isError,true);
    assert.doesNotMatch(JSON.stringify(denied),/private error/);
    assert.deepEqual(requests,Array(4).fill(["POST","/assistant/history"]));
  } finally {
    await history.close();
    await rm(dir,{recursive:true});
  }
});

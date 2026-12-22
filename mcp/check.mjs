import { deepStrictEqual, ok } from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";

const client = new Client({ name: "baskrel-stock-check", version: "1.0.0" });
const transport = new StdioClientTransport({
  command: process.execPath,
  args: [fileURLToPath(new URL("./assistant.mjs", import.meta.url))],
});

try {
  await client.connect(transport);
  const { tools } = await client.listTools();
  deepStrictEqual(tools.map(tool => tool.name), ["get_stock"]);
  const sku = process.argv[2];
  const result = await client.callTool({ name: "get_stock", arguments: { sku } });
  ok(!result.isError);

  const stock = result.structuredContent;
  ok(stock, "Missing structured stock data");
  deepStrictEqual(JSON.parse(result.content[0].text), stock);
  console.log("get_stock", JSON.stringify(stock));
} catch {
  console.error("Stock check failed. Check the SKU and make sure the local shop is running on port 4317.");
  process.exitCode = 1;
} finally {
  await client.close();
}

import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { z } from "zod";

const server = new McpServer({ name: "baskrel-storefront", version: "1.0.0" });
const defaultSku = "woo-beanie";
const skuSchema = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/);
const stock = z.strictObject({
  sku: skuSchema,
  product: z.string().regex(/\S/),
  unit_price_cents: z.int().nonnegative(),
  currency: z.literal("CAD"),
  on_hand: z.int().nonnegative(),
  online: z.int().nonnegative(),
  walk_ins: z.int().nonnegative(),
});

server.registerTool("get_stock", {
  description: `Read current stock by SKU. Defaults to ${defaultSku}. Walk-in units are held for the counter.`,
  inputSchema: z.strictObject({ sku: skuSchema.optional() }),
  outputSchema: stock,
  annotations: { readOnlyHint: true },
}, async ({ sku = defaultSku }) => {
  try {
    const url = new URL("http://127.0.0.1:4317/stock");
    url.searchParams.set("sku", sku);
    const response = await fetch(url, {
      redirect: "error",
      signal: AbortSignal.timeout(3000),
    });
    if (!response.ok) throw new Error();
    const data = stock.parse(await response.json());
    if (data.sku !== sku || data.online + data.walk_ins > data.on_hand) throw new Error();
    return {
      structuredContent: data,
      content: [{ type: "text", text: JSON.stringify(data) }],
    };
  } catch {
    return {
      isError: true,
      content: [{ type: "text", text: "Stock unavailable. Check the local store and SKU." }],
    };
  }
});

// Standard output belongs to the MCP transport.
await server.connect(new StdioServerTransport());

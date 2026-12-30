# Check stock through MCP

The optional `get_stock` tool reads current inventory from your [local storefront](../README.md).
The tool accepts one SKU and defaults to `woo-beanie`. A new CLI shop starts empty.
For your own products, pass an exact SKU from `/products.json`. If the list is empty,
skip the stock check until you select a catalogue.

## Run the check with a coding agent

1. Start the [disposable sample](../README.md#try-the-woocommerce-demo-with-podman-or-docker)
   or a [native demo](../README.md#try-the-official-woocommerce-sample).
   Wait for your own process to announce `http://127.0.0.1:4317/`.
   If the port is busy, leave the existing service alone.
2. In a second terminal at the Storefront root on the host, use Node.js 22+ and npm.

   ```sh
   cd mcp
   npm ci --ignore-scripts --no-audit --no-fund
   node check.mjs
   node check.mjs woo-tshirt
   ```

3. Compare the returned counts with the table for a fresh sample. Both products
   cost CAD 18.00. The connector reports `unit_price_cents` as `1800`.

   | SKU | On hand | Available online | Held for walk-ins |
   | --- | ---: | ---: | ---: |
   | `woo-beanie` | 3 | 2 | 1 |
   | `woo-tshirt` | 3 | 3 | 0 |

The probe starts the connector over stdio, discovers its single tool and calls
it without a model, API key or client registration.

To verify a stock change, complete a demo pickup order for one beanie in the
browser and rerun `node check.mjs`. Expect 2 on hand, 1 online and 1 held for
walk-ins. Adding to the cart alone leaves stock unchanged.

## Connect a local MCP client

Get permission before changing client settings. Add a **stdio** server named
`baskrel-stock` with command `node` and a single argument, the absolute path to
[assistant.mjs](assistant.mjs). Prefer project scope. Leave existing
registrations intact.

Start a new session and ask “Call get_stock for woo-beanie and woo-tshirt.
Which has more units available online?” Approve only stock lookups. Remove
the registration through the same settings when finished.

For the connector tests, stop your demo first. Run `node --test` in this
directory. The tests start their own temporary stock service on port 4317.

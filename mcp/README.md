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

## Check purchase history

This separate local connector requires [account-shop with assistants enabled](../README.md#connect-a-read-only-assistant), fictional data and fresh passkey consent. Use only your own preview on a trusted host. Wait for it to announce `http://localhost:4317/`. If the port is busy, stop here. Keep the temporary inbox and all results private. Never paste the bearer credential into chat, a command or MCP settings.

1. Install dependencies in `mcp` with `npm ci --ignore-scripts --no-audit --no-fund` using Node.js 22 or later. With the user’s permission, configure a private stdio client to run `node` with two arguments: the absolute path to [history.mjs](history.mjs) and the absolute path to the selected `assistant-<id>` file in the temporary inbox. Pass the path, not its contents. Use a separate entry for each approved context.
2. Ask “Where is my latest order?” Call `list_orders`, then `order_status` with the first result’s `id` if present. A zero count means no visible purchases here. Check pickup notes or parcel tracking; payment alone does not establish readiness. `order_detail` shows the receipt and timeline. Amounts are CAD cents.
3. Use `search_orders` with `q` set to an order number or purchased product name, or an empty string for filters only. Optional `channel`, `status`, `from` and `to` match the browser filters. Dates include both endpoints in UTC. List and search return the newest 50 matches and the total. Narrow the search for older purchases.
4. Disconnect in **My account**. Request tools again: discovery should return an empty list. Calls to cached tools also fail. Stop the connector and remove its entry before stopping the preview. A restart requires fresh consent and a new file.

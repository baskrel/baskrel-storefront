# Run Baskrel locally

Start new stores empty. Add `--demo` to `baskrel new` for a sample shop or `--import PATH` for a requested local export. Preserve existing catalogue choices. No store credentials, payment account, deployment or client registration is needed.

Review the source before running it. Preserve existing files. Ask before installing system software. Choose one setup from the [Storefront guide](README.md).

- **Disposable demo** — follow [Podman or Docker](README.md#try-the-woocommerce-demo-with-podman-or-docker) or use `cargo +stable run --locked -- import-demo` from the project root. These commands serve the embedded sample in memory regardless of the selected catalogue.
- **Container shop** — use [Compose](README.md#keep-a-local-shop-with-compose) for live theme edits and PostgreSQL. A fresh template clone selects the sample. For a new empty shop set `catalogue = "empty"` in that fresh clone. The Compose volume and native database keep separate orders.
- **Native shop** — check Git, stable Rust via rustup and the PostgreSQL server tools. From a fresh parent directory run `baskrel new my-store --json --non-interactive` with the requested catalogue option and enter the returned project path. Inside an existing project skip creation. Run `baskrel doctor --json --non-interactive`, then keep `baskrel dev --json --non-interactive` running in a separate terminal. Without the CLI, use `cargo +stable run --locked -- verify` and `cargo +stable run --locked -- dev --json` inside the project.

Leave BASKREL_CONTAINER unset on native hosts. The image sets it to listen on all container interfaces. Publish port 4317 only on host loopback and avoid host networking.

## Verify the preview

PostgreSQL guest checkout requires a fictional email. In `account-shop`, tracking is optional. Use `ali@example.test` and keep the temporary `.guest` and `.verify` inbox files private. Never report their contents, private links or request bodies.

Check exit codes. Wait for your own process to report its URL before making requests. If port 4317 is busy, leave the existing service alone. Do not query it.

For the optional [passwordless account demo](README.md#try-passwordless-accounts), use `localhost` instead of `127.0.0.1` in every request below. `account-demo` and `account-shop` require the WebAuthn hostname and fictional addresses. Only `account-shop` uses the project catalogue and its own PostgreSQL cluster in `local/account-shop`. Do not use real identities or read out inbox codes. Skip the public stock MCP check in both account modes. Only for a requested private assistant check, follow [purchase history](mcp/README.md#check-purchase-history) with `account-shop --assistants`. Leave passkey approval to the user and never display or copy `assistant-*` file contents.

Check `/products.json` for every shop. An empty store returns `[]` and the native checkout probe reports `no_stock`. Use the second request only for the sample. For a custom catalogue, choose a SKU from the live listing.

For a requested `account-shop` history check, open a signed-in pickup purchase from **My account → Orders**. Check **Balance** and **Fulfilment** separately. The simulated checkout records acceptance, not payment or collection. Sign out and confirm the detail link returns 404. Keep `templates/purchase.html` in both embedded and live themes.

```sh
curl --fail --silent --show-error http://127.0.0.1:4317/products.json
curl --fail --silent --show-error 'http://127.0.0.1:4317/stock?sku=woo-beanie'
```

A fresh sample has 18 products. The beanie has 3 on hand, 2 online and 1 for walk-ins. If asked to test checkout, order one and verify 2, 1 and 1 respectively. For an optional read-only agent check, follow [the MCP instructions](mcp/README.md) and compare the result to HTTP.

Report the clickable URL, directory, storage mode, product count, verified stock and any skipped checks. Existing shops may have previous orders. Preserve their state and report the actual counts. Leave the requested preview running.

## Working on the store

- Edit registered HTML, CSS and SVG files live in native dev or Compose. Restart after importing. Rebuild the container after Rust changes. Headless projects expose the two JSON endpoints and any routes registered in `src/features.rs`.
- With the CLI, preview a custom CSV before selection using `baskrel import woocommerce PATH --dry-run --json`. Report skipped rows and unsupported product types. Keep exports and private data out of Git.
- Start behavior changes with a failing test. Implement the smallest fix, refactor and follow [verification steps](README.md#verify-changes). Use Conventional Commits.
- Keep cents and stock exact. Preserve loopback-only access, escaped imported text, duplicate protection and stock checks. Never publish or connect a live store as part of local setup.

# Run Baskrel locally

Use the bundled WooCommerce data unless the user supplies a local export. No store credentials, payment account, deployment or client registration is needed.

1. Check Git and stable Rust via rustup. Review the source before running it. Preserve existing files. Ask before installing system software.
2. For a fresh store with the CLI, run `baskrel new my-store --json --non-interactive` from a fresh parent directory. Enter the returned project path. Inside an existing project skip creation. Run `baskrel doctor --json --non-interactive`, then keep `baskrel dev --json --non-interactive` running in a separate terminal.
3. Without an installed CLI, use the existing checkout or clone [the template](https://github.com/baskrel/baskrel-storefront) into a fresh folder. From its root run `cargo +stable run --locked -- verify`, then `cargo +stable run --locked -- dev --json`. For a disposable demo with no database writes use `cargo +stable run --locked -- import-demo` instead.
4. Check exit codes. Wait for your own process to report its URL before making requests. If port 4317 is busy, leave the existing service alone. Do not query it.
5. For a fresh demo, verify 18 products and the beanie counts below. Existing projects may have previous orders or a different catalogue. Use their selected data. Never reset a project to make the numbers match.
6. Return the clickable URL, project directory, product count, storage mode, verified stock and any missing checks. Leave the requested preview running. Ctrl+C stops it. With PostgreSQL the inventory survives a restart. Memory mode resets.

```sh
curl --fail --silent --show-error http://127.0.0.1:4317/products.json
curl --fail --silent --show-error 'http://127.0.0.1:4317/stock?sku=woo-beanie'
```

With another catalogue, use a SKU from `/products.json` instead, and skip the stock check if the list is empty.

A fresh beanie has 3 on hand, 2 online and 1 for walk-ins. If asked to test checkout, order one and verify 2, 1 and 1 respectively. For an optional read-only agent check, follow [the MCP instructions](mcp/README.md) and compare the result to HTTP.

## Working on the store

- Edit registered HTML, CSS and SVG files while the preview is running. Restart for Rust or import changes. Headless projects expose only the two JSON endpoints.
- Before selecting a custom CSV, use `baskrel import woocommerce PATH --dry-run --json`. Report skipped rows and unsupported product types. Keep exports and private data out of Git.
- Start behavior changes with a failing test. Implement the smallest fix, refactor and follow [verification steps](README.md#verify-changes). Use Conventional Commits.
- Keep cents and stock exact. Preserve loopback-only access, escaped imported text, duplicate protection and stock checks. Never publish or connect a live store as part of local setup.

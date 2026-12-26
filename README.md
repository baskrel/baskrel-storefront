# Baskrel Storefront

Start a Rust store from a WooCommerce catalogue. You own the server-rendered storefront, cart, pickup checkout and stock rules. Give your coding agent [AGENTS.md](AGENTS.md) to set up a local shop and verify it without store credentials.

## Create a store

Use Git and [stable Rust via rustup](https://rustup.rs/). Install the CLI once from the public GitHub repository. The first build downloads public dependencies.

```sh
cargo +stable install --locked --git https://github.com/baskrel/baskrel-storefront.git baskrel
baskrel new my-store
cd my-store
baskrel dev
```

Building the CLI from a template checkout? Use `cargo +stable install --locked --path cli` instead. Already inside a generated project? Run `baskrel dev` there. If you prefer to skip CLI installation, run `cargo +stable run --locked -- dev` directly in either checkout.

Open [the storefront](http://127.0.0.1:4317/) once the server prints its URL. Edit [the catalogue template](templates/catalogue.html), [CSS](assets/shop.css) or a registered SVG and save. The browser refreshes while the server keeps carts, receipts and stock. Template errors show the failing file and recover on the next save. Restart after changing Rust, configuration, imports or embedded resources. Ctrl+C stops the preview.

![The local shop with a hoodie, T-shirt and beanie](docs/storefront.png)

## What your agent can run

| Command | Result |
| --- | --- |
| `baskrel new my-store` | Create a new Git repository, import the sample, prepare local storage and check checkout before handing over the directory. Existing directories are left alone. |
| `baskrel new blank --empty` | Start with no products. |
| `baskrel new api --headless` | Serve only the read-only catalogue and stock endpoints. Can be combined with an empty or imported catalogue. |
| `baskrel new custom --import /path/products.csv` | Validate a local export and keep a copy under the ignored `local/` directory. |
| `baskrel doctor` | Check prerequisites, configuration and the source catalogue. Exercise checkout on a disposable copy when stock is available. |
| `baskrel check --core ../baskrel REVISION` | Run [Core's store check](https://github.com/baskrel/baskrel/tree/main/tools/store-check) from a Core clone you trust, comparing the pinned revision with `REVISION`. Unlike `doctor`, it does not read your products. |
| `baskrel import woocommerce tests/legacy.csv --dry-run` | Preview a simple product import without changing the selected catalogue or stock. |
| `baskrel import woocommerce tests/legacy.csv` | Select a validated local copy. A different existing copy is never overwritten. |
| `baskrel import demo` | Select the official sample again. Preserves previous files and saved orders. |

Run project commands from the folder containing [baskrel.toml](baskrel.toml). Restart `baskrel dev` after selecting another catalogue. Add `--json --non-interactive` for automation. Check the exit status and read stdout for the result. The dev server stays running after its readiness message. Cargo diagnostics and progress go to stderr.

## Try the official WooCommerce sample

The [original CSV](fixtures/woocommerce-products.csv) has 25 rows. The importer creates **18 pickup items**, including seven variations, uses two variable parents for categories and explains five exclusions. Five sale prices apply. The source has no stock counts or currency. The demo assigns three units per item and treats amounts as CAD. Images are local.

1. Filter by Accessories and add one Beanie to the cart. Check [stock](http://127.0.0.1:4317/stock?sku=woo-beanie). A fresh shop has three units, two available online and one held for walk-ins.
2. Choose a pickup window and place a demo order. The server rechecks availability. Stock drops to two units with one online. No payment or actual pickup takes place.
3. Compare [the catalogue API](http://127.0.0.1:4317/products.json) with the [optional read-only MCP connector](mcp/README.md). Prices use integer cents. The core shop works without Node.js or browser JavaScript.

**Using your own data** — start with [the simple CSV example](tests/legacy.csv). Only the exact bundled sample gets variation, sale and simulated stock handling. Other files require published, visible simple products with unique SKUs, one flat category, explicit whole stock counts and regular CAD prices. See [import rules, skipped rows and source](fixtures/README.md). Keep merchant exports out of Git.

## Local storage

On Unix, when PostgreSQL server tools are installed together, project setup initializes a private cluster under `local/pgdata`. Development uses a temporary Unix socket. No existing database credentials or running server are needed. The order journal restores inventory and order numbers per exact CSV. Changing CSV bytes starts a separate history. Carts and browser sessions end on restart.

Without those tools, new projects use memory and report that choice. An existing database requires its tools. To try a disposable copy of the sample at any time, stop your preview and run `cargo +stable run --locked -- import-demo`. This mode uses embedded assets and resets on restart.

## Make it yours

A shop made with `baskrel new` gets its own `AGENTS.md`. It says which files belong to the shop, how to add a feature under `custom/` and how to update by hand.

Edit [page layouts](templates), [product artwork](src/product_art.rs), [import mapping](src/catalogue.rs), [checkout policy](src/shop.rs) and [HTTP routes](src/web.rs). [Baskrel Core](https://github.com/baskrel/baskrel) provides availability, money and quantity types, pinned in [Cargo.toml](Cargo.toml).

This is a loopback development store. Plan production storage, access controls, taxes, shipping, payments, URL redirects and any extension-specific migration before accepting real orders.

## Verify changes

The `--workspace` flag includes feature crates under [custom](custom/README.md). After adding or changing a crate or dependency, finish the wiring, then run `cargo +stable check --workspace` to refresh `Cargo.lock` before these `--locked` commands.

```sh
cargo +stable fmt --all --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
```

For browser checks, stop the preview and use Node.js 22+, npm and a local Chromium executable. PostgreSQL tests also require the server tools.

```sh
cargo +stable build --locked
npm ci --prefix tests --ignore-scripts --no-audit --no-fund
export SITE_CHROMIUM=/path/to/chromium
node tests/browser.cjs
node tests/dev.cjs
cargo +stable test --locked --test commands --test database -- --ignored
```

The original code is [MIT licensed](LICENSE). Keep the [WooCommerce license and notices](fixtures/LICENSE-WooCommerce.txt) with the sample.

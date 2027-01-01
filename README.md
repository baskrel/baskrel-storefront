# Baskrel Storefront

Start with an empty Rust store, try the WooCommerce sample or import your own products. You own the server-rendered storefront, cart, pickup checkout and stock rules. Give your coding agent [AGENTS.md](AGENTS.md) to set up a local shop and verify it without store credentials.

## Try the WooCommerce demo with Podman or Docker

Already in a Storefront project? Skip the clone and build there. Otherwise start in a fresh directory. The first build downloads Rust and the dependencies inside the container. You only need Git and your container engine on the host.

```sh
git clone https://github.com/baskrel/baskrel-storefront.git
cd baskrel-storefront
```

Choose one engine. With **Podman** run

```sh
podman build -t baskrel-storefront .
podman run --rm -p 127.0.0.1:4317:4317 baskrel-storefront
```

With **Docker** run

```sh
docker build -t baskrel-storefront .
docker run --rm -p 127.0.0.1:4317:4317 baskrel-storefront
```

**Keep `BASKREL_CONTAINER` unset on native hosts.** The image sets `BASKREL_CONTAINER=1` to listen on `0.0.0.0:4317` inside the container, including for disposable demos. Publish only to `127.0.0.1:4317` as shown above. Avoid host networking. In this mode `dev` requires project settings and PostgreSQL tools, uses `/var/lib/postgresql/data/pgdata` and refuses to fall back to in-memory orders.

These run commands serve the sample and theme embedded at build time. Use [Compose](#keep-a-local-shop-with-compose) for your project’s catalogue and live edits.

Wait for the preview to start, then open [the shop](http://127.0.0.1:4317/). Try ordering a beanie from the 18 sample items. No payment is taken. Ctrl+C stops the demo and discards its orders and stock changes.

## Keep a local shop with Compose

Start in a generated store or the Storefront clone above. Compose reads `baskrel.toml`. A new CLI store starts empty. The clone selects the demo, so set `catalogue = "empty"` there to start from scratch. Stop your own preview first. If another service owns port 4317, leave it alone.

Run `mkdir -p local`. To use a WooCommerce export without installing the CLI, put a private copy at `local/products.csv` and set `catalogue = "local/products.csv"` in `baskrel.toml`. Preserve any existing file. Only the selected catalogue supplies products. Review the [CSV requirements](fixtures/README.md#importing-a-separate-file) before starting.

Choose one command. Podman needs a Compose provider such as `podman-compose`.

| Engine | Start | Stop and keep orders |
| --- | --- | --- |
| Podman | `podman compose up --build` | `podman compose down` |
| Docker | `docker compose up --build` | `docker compose down` |

Open the printed URL once the service starts. Headless shops open at `/products.json`. Edit `templates/` and `assets/` on the host for live updates. After changing the catalogue or settings, run the stop command and start again.

Compose keeps PostgreSQL in a project volume separate from native `local/pgdata`. Keep the same engine and Compose project name across restarts. Carts and browser sessions end on restart. Removing the volume with `down -v` deletes the saved orders and stock changes. This setup is for local development.

### Keep orders across catalogue edits

Each PostgreSQL cluster identifies one shop. Use a fresh cluster for an unrelated shop. `import-demo` stays in memory. For durable shops, keep each SKU stable, including case. Never reuse it for a different item. CSV stock is opening stock plus replenishments, **before** local sales. Each restart deducts saved purchases from that baseline. Removed items incur no deduction until their SKU returns. If sales exceed stock, correct the baseline before restarting.

**Upgrade:** Stop the shop and back up its entire `local/pgdata` or Compose volume, configuration and original CSV together. Before the first `dev` or `verify --init`, select the exact CSV bytes for the legacy history to carry forward. Migration 002 stops if orders exist but none match. Other histories remain archived, even if you later select their CSV. The journal reserves their numbers and resolves receipts by original CSV fingerprint and number. Neither field grants customer access.

Opening a durable shop also applies Core’s account and order migrations. New checkouts save the accepted order, purchased names and pickup receipt in one transaction. Only the pickup journal drives stock restoration. Existing receipts stay in the journal without an inferred buyer or a second stock deduction.

**Rollback:** Stop the shop and restore the matching backup with the previous binary and PostgreSQL major version. Older binaries may split stock by CSV or write receipts without Core orders. Restoring the backup loses subsequent writes; retain a separate copy for reconciliation.

## Create a store with the CLI

The commands below create an **empty shop**. For the [sample](#try-the-official-woocommerce-sample), add `--demo` to the creation command. For a local export, use `--import /path/products.csv`.

Use Git and [stable Rust via rustup](https://rustup.rs/). Install the CLI once from the public GitHub repository. The first build downloads public dependencies.

```sh
cargo +stable install --locked --git https://github.com/baskrel/baskrel-storefront.git baskrel
baskrel new my-store
cd my-store
baskrel dev
```

Building the CLI from a template checkout? Use `cargo +stable install --locked --path cli` instead. Already inside a generated project? Run `baskrel dev` there. If you prefer to skip CLI installation, run `cargo +stable run --locked -- dev` directly in either checkout. Keep the `dev` argument to load `baskrel.toml`. Running the binary without arguments starts a disposable sample.

Open [the storefront](http://127.0.0.1:4317/) once the server prints its URL. Edit [the catalogue template](templates/catalogue.html), [CSS](assets/shop.css) or a registered SVG and save. The browser refreshes while the server keeps carts, receipts and stock. Template errors show the failing file and recover on the next save. Restart after changing Rust, configuration, imports or embedded resources. Ctrl+C stops the preview.

![The optional WooCommerce demo with a hoodie, T-shirt and beanie](docs/storefront.png)

## What your agent can run

| Command | Result |
| --- | --- |
| `baskrel new my-store` | Create a Git project with an empty catalogue and check local storage. Expect zero products and `checkout=no_stock`. Existing directories are left alone. |
| `baskrel new blank --empty` | Explicitly select the default empty catalogue. |
| `baskrel new sample --demo` | Start with the bundled WooCommerce sample. |
| `baskrel new api --headless` | Serve only the read-only catalogue and stock endpoints. Works with any catalogue, including `--demo`. |
| `baskrel new custom --import /path/products.csv` | Validate a local export and keep a copy under the ignored `local/` directory. |
| `baskrel doctor` | Check prerequisites, configuration and the source catalogue. Exercise checkout on a disposable copy when stock is available. |
| `baskrel check --core ../baskrel REVISION` | Run [Core's store check](https://github.com/baskrel/baskrel/tree/main/tools/store-check) from a Core clone you trust, comparing the pinned revision with `REVISION`. Unlike `doctor`, it does not read your products. |
| `baskrel import woocommerce tests/legacy.csv --dry-run` | Preview a simple product import without changing the selected catalogue or stock. |
| `baskrel import woocommerce tests/legacy.csv` | Select a validated local copy. A different existing copy is never overwritten. |
| `baskrel import demo` | Select the bundled sample in an existing project. Preserves previous files and saved orders. |

Run `baskrel new` from the parent directory. Run other commands from the folder containing [baskrel.toml](baskrel.toml). Restart `baskrel dev` after selecting another catalogue. Add `--json --non-interactive` for automation. Check the exit status and read stdout for the result. The dev server stays running after its readiness message. Cargo diagnostics and progress go to stderr.

## Try the official WooCommerce sample

For a native demo run `baskrel new sample --demo`, then `cd sample` and `baskrel dev`. Choose only one of `--demo`, `--empty` and `--import PATH`.

See [how the sample becomes a pickup catalogue](fixtures/README.md) for variation handling, prices and simulated inventory. In a fresh demo, try this checkout.

1. Filter by Accessories and add one Beanie to the cart. Check [stock](http://127.0.0.1:4317/stock?sku=woo-beanie). A fresh demo has three units, two available online and one held for walk-ins.
2. Choose a pickup window and place a demo order. The server rechecks availability. Stock drops to two units with one online. No payment or actual pickup takes place.
3. Compare [the catalogue API](http://127.0.0.1:4317/products.json) with the [optional read-only MCP connector](mcp/README.md). Prices use integer cents. The core shop works without Node.js or browser JavaScript.

Submitting the same cart revision and pickup window again returns the same receipt. Only the latest receipt is available in that browser session. Guest retries and receipt access require the same guest session. In `account-shop`, signed-in purchases also require the same store, account and account revision. If saving fails, the cart stays intact. Review it before retrying.

Only `account-shop` installs authentication middleware that supplies a trusted Core `BuyerSession` request extension on both confirmation and receipt requests. The disposable `account-demo` signs users in for the profile and passkey flows, but checkout still records guest purchases and receipts. Never build it from form fields. Only PostgreSQL-backed checkout checks the account and revision with Core before accepting a purchase. If verification fails, checkout stops rather than falling back to guest checkout.

**Using your own data** — try the [simple CSV example](tests/legacy.csv) with the dry run above. Review [import rules and skipped rows](fixtures/README.md#importing-a-separate-file) before selecting a catalogue. Keep merchant exports out of Git.

## Try passwordless accounts

Guest checkout stays available. Ordinary previews and headless shops have accounts off. For fictional buyers only, choose a native loopback preview:

- `cargo +stable run --locked -- account-demo` uses the embedded sample and forgets users, orders and passkeys on exit. It never opens a persistent shop.
- `cargo +stable run --locked -- account-shop` uses the project catalogue and requires PostgreSQL server tools. It opens a separate cluster under `local/account-shop/pgdata`, not the ordinary dev or Compose database. It runs the [durable shop migrations](#keep-orders-across-catalogue-edits) and creates `local_logins` for fictional addresses and passkeys. Back up this entire stopped cluster separately before upgrades. To roll back restore that backup with its matching binary; later registrations, recoveries and orders will be lost. Never point this preview at real data.

Run either command from the project root. Add `--live` to edit the theme. Note the temporary inbox path. Wait for the process to print `Open http://localhost:4317/` before opening [My account](http://localhost:4317/account). Use `localhost`, not the numeric loopback address: WebAuthn binds passkeys to the site name.

1. Register a fictional address such as `ali@example.test` (1–64 ASCII letters, digits or hyphens before `@example.test`). Copy the code from the file named after the lowercase address in the temporary inbox. Enter it in the same browser within ten minutes.
2. Add a passkey with a recent WebAuthn browser and a test authenticator. Sign out, enter the same address and sign back in with that passkey in the same browser profile. In another profile, request a new email code to sign in.
3. Sign out to end one session. Recovery requires a new email code, ends all previous sessions and removes registered passkeys. Sessions expire after eight hours.

Neither mode sends email. Signing in clears the session receipt and never claims previous guest orders. Restarting ends all browser sessions and outstanding challenges. In `account-shop`, users, passkeys, orders and stock survive restarts. Sign back in to see your purchases. **Profile** shows your verified email or passkey sign-in name, not saved addresses.

**Where is my latest order?** This walkthrough requires a product in stock for online pickup. `baskrel new` starts empty by default. For a fresh sample project, use `baskrel new my-store --demo` and enter `my-store` before starting `account-shop`. Leave any existing shop’s catalogue unchanged.

Place a pickup order while signed in. **My account** shows up to five open orders. **Orders** shows all your personal purchases, newest first, five per page. Search by number or purchased product name. Combine status and channel with inclusive dates in UTC. **Next page** keeps those filters. Only the latest next-page link works in that browser. **Clear filters** starts over. Open does not mean paid or ready for pickup. This preview records online purchases and does not provide a counter checkout or company and assistant controls.

On registration, `web::account_shop` creates a new Core customer and account after verification. It never matches an existing customer by contact. Middleware derives `BuyerSession` from the browser session and shop. Protected requests check standing and revision with Core, and checkout checks again when saving. Recovery advances the Core revision and clears passkeys in one transaction.

The application owns delivery, passkey verification, credentials and sessions. `accounts::Accounts::new` accepts a local delivery double; `with_standing` checks the trusted buyer and revision on access. The demo creates fresh customer and account IDs, never matching a contact to an existing customer. Do not use this inbox for real buyers: anyone who can read it can sign in. A deployed shop must supply private delivery, credential protection, a secure WebAuthn origin, abuse controls and retention policies.

### Optional counter enrollment in a custom PostgreSQL preview

The stock CLI previews have no register or staff approval service. To exercise the integration with fictional data, run `cargo +stable test --locked --test accounts counter_sms -- --ignored`. The test supplies a local inbox and a fixture representing two published counter sales and one guest order.

1. Use Core’s cashier-selected customer workflow. Don’t request a code, send a message or require an account at checkout. Keep the store-local customer ID on the trusted server.
2. Create a mutable `Accounts` instance with your local delivery double. Call `let staff = accounts.enable_counter_access(&db);` before passing `accounts` to `web::account_shop_with_accounts` with that same database. Keep the returned `CounterStaff` handle private. Only authorized staff who independently verified the buyer, for example against private receipt evidence, should call `staff.approve(customer, contact)`. Give the one-time approval to the buyer separately, never through the contact inbox. Don’t accept an ID or an order number alone as proof.
3. On My account, request a code for the recorded fictional address or phone (`+12025550100`–`+12025550199`). The delivery double receives the destination and code. Submit the code and staff approval in the requesting browser. Each expires after ten minutes. If an attempt fails, request fresh codes. Restarting discards outstanding approvals.
4. Save the displayed `counter-…` sign-in name and add a passkey. Sign back in with that name and passkey, not by email or SMS. If you lose the passkey, contact staff. Repeating enrollment creates a separate account for the same customer and leaves the first account active. Arrange to block a lost account separately.

The server rechecks the exact directory entry and calls `register_verified_account`. It never selects a customer by contact alone. The profile itself doesn’t list purchases.

### Account routes and templates

Each account mode accepts `Host: localhost:4317` and requires `Origin: http://localhost:4317` on **all** POSTs, including checkout. The usual shop routes remain available on that host. Both modes add:

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/account` | Show the sign-in forms or verified profile and, in `account-shop`, active orders. |
| POST | `/account/email` | Request a code with `email` and `action` (`register`, `login` or `recover`; opt-in `counter` also accepts a fictional phone in `email`). |
| POST | `/account/verify` | Submit `code` from the requesting browser. Counter enrollment also requires `proof` from staff. |
| POST | `/account/logout` | End the current browser session. |
| GET | `/account/passkey.js` | Load the browser WebAuthn client. |
| POST | `/account/passkey/enroll`, `/account/passkey/save` | Start and complete passkey registration while signed in. |
| POST | `/account/passkey/login`, `/account/passkey/finish` | Request a challenge by email address or passkey sign-in name and submit the signed assertion. |

Only `account-shop` supports `GET /account/orders`. Search with `q`, `from`, `to`, `status` and `channel`, or follow the server-issued `after` link. The disposable `account-demo` returns 404 for this route.

Keep `templates/account.html` in every theme, even when accounts are off. The shared template flags `accounts` and `signed_in` control the navigation and guest receipt invitation. Only `account.html` receives `counter` (enrollment enabled) and `email` (email or passkey sign-in name, empty for guests). With `history` enabled, `orders` distinguishes the full list from the overview. Use `items` for the rows, `filters` for the current search and `next` for the continuation.

When upgrading an existing account theme, merge the navigation, filters and purchase list from `templates/account.html` and the responsive rules from `assets/shop.css`. Include `src/web/accounts/history.rs` with the Rust changes and update the manifest and lockfile together.

## Local storage

For native development on Unix, install the matching PostgreSQL client and server tools before setup to keep orders. The project uses a private cluster under `local/pgdata`. Development uses a temporary Unix socket. No existing database credentials or running server are needed. The same catalogue and session rules apply as in [Compose](#keep-a-local-shop-with-compose).

Without those tools, new projects use memory and report that choice. An existing database requires its tools. To try a disposable copy of the sample at any time, stop your preview and run `cargo +stable run --locked -- import-demo`. This mode uses embedded assets and resets on restart.

## Make it yours

The container build includes `custom/` so Cargo can compile your feature crates. Keep private data and exports under `local/`, outside the build context. Rebuild after changing Rust code.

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

After building the standalone image, run `sh tests/container.sh podman` or `sh tests/container.sh docker` to check demo stock and host validation on a temporary port.

For browser checks, stop your preview and use Node.js 22+, npm and a local Chromium executable. The account browser checks and PostgreSQL tests also require the PostgreSQL server tools.

```sh
cargo +stable build --locked
npm ci --prefix tests --ignore-scripts --no-audit --no-fund
export SITE_CHROMIUM=/path/to/chromium
node tests/browser.cjs
node tests/accounts.cjs
node tests/dev.cjs
cargo +stable test --locked --lib --test commands --test database --test accounts -- --ignored
```

The original code is [MIT licensed](LICENSE). Keep the [WooCommerce license and notices](fixtures/LICENSE-WooCommerce.txt) with the sample.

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

**Keep `BASKREL_CONTAINER` unset on native hosts.** The image sets `BASKREL_CONTAINER=1` to listen on `0.0.0.0:4317` inside the container, including for disposable demos. Publish only to `127.0.0.1:4317` as shown above. Avoid host networking. In this mode `dev` requires project settings and PostgreSQL tools and uses `/var/lib/postgresql/data/pgdata`.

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

[Account migration `0006_counter_privacy.sql`](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-customer-accounts-postgres/migrations/0006_counter_privacy.sql) stores receipt preferences with the counter directory entry. Existing entries start aging at migration. [Order migration `0026_pending_counter.sql`](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-orders-postgres/migrations/0026_pending_counter.sql) preserves published assignments but keeps new unsettled selections out of [history](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-orders-postgres/src/buyers.rs#L30). Older migrators reject these versions.

**Rollback:** Stop the shop and restore the matching backup with the previous binary and PostgreSQL major version. Older binaries may split stock by CSV or write receipts without Core orders. Restoring the backup loses subsequent writes; retain a separate copy for reconciliation and reapply later erasures before reopening.

## Create a store with the CLI

The commands below create an **empty shop**. For the [sample](#try-the-official-woocommerce-sample), add `--demo` to the creation command. For a local export, use `--import /path/products.csv`.

Use Git, [stable Rust via rustup](https://rustup.rs/) and the [PostgreSQL server tools](#local-storage). Install the CLI once from the public GitHub repository. The first build downloads public dependencies.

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
| `baskrel new api --headless` | Serve the read-only catalogue and stock endpoints without the storefront pages. Routes you register in `src/features.rs` are served too. Works with any catalogue, including `--demo`. |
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
2. Choose a pickup window. For PostgreSQL guest checkout, enter a fictional address such as `guest@example.test`. Place a demo order. The server rechecks availability. Stock drops to two units with one online. No payment or actual pickup takes place.
3. Compare [the catalogue API](http://127.0.0.1:4317/products.json) with the [optional read-only MCP connector](mcp/README.md). Prices use integer cents. The core shop works without Node.js or browser JavaScript.

Submitting the same cart revision, pickup window, guest email and tracking choice again returns the same receipt without resending a link. Only the latest receipt is available in that browser session. Guest retries and receipt access require the same guest session. In `account-shop`, signed-in purchases also require the same store, account and account revision. If saving fails, the cart stays intact. Review it before retrying.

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

Neither mode sends email. Signing in clears the session receipt and never claims previous guest orders. Restarting ends all browser sessions and account challenges. In `account-shop`, users, passkeys, orders, guest tracking deadlines and stock survive restarts. Sign back in to see your purchases. **Profile** shows your verified email or passkey sign-in name, not saved addresses.

**Where is my latest order?** This walkthrough requires a product in stock for online pickup. `baskrel new` starts empty by default. For a fresh sample project, use `baskrel new my-store --demo` and enter `my-store` before starting `account-shop`. Leave any existing shop’s catalogue unchanged.

Place a pickup order while signed in. **My account** shows up to five open orders. **Orders** shows purchases in the selected context, newest first, five per page. [Company reviewers](#shop-for-a-company) also see other buyers’ orders for the selected company. Search by number or purchased product name. Combine status and channel with inclusive dates in UTC. **Next page** keeps those filters. Only the latest next-page link works in that browser. **Clear filters** starts over. Open does not mean paid or ready for pickup. This preview records online purchases and does not provide a register. [Assistant controls](#connect-a-read-only-assistant) are off by default.

Select an order number from either page. Compare **Original purchase** with **Current totals**. A fixed coupon is already included in the discount. **Lifecycle** describes the sale, not the payment or pickup. A return can leave a completed sale with a **Refund due**. **Refunded** counts only money already returned.

Check **Timeline** for recorded changes, store messages and dispatched quantities. A shipment covers only the listed quantities. A tracking number does not prove delivery. The sample checkout takes no money and creates no shipments or pickup updates, so a fresh purchase shows only acceptance. Choose **Back to orders** to start again without filters. After signing out, the old link no longer opens. Another buyer can open the same company order link only if their selected context gives them access, for example as an authorized reviewer for that company.

On registration, `web::account_shop` creates a new Core customer and account after verification. It never matches an existing customer by contact. Middleware derives `BuyerSession` from the browser session and shop. Protected requests check standing and revision with Core, and checkout checks again when saving. Recovery advances the Core revision and clears passkeys in one transaction.

The application owns delivery, passkey verification, credentials and sessions. `accounts::Accounts::new` accepts a local delivery double; `with_standing` checks the trusted buyer and revision on access. The demo creates fresh customer and account IDs, never matching a contact to an existing customer. Do not use this inbox for real buyers: anyone who can read it can sign in. A deployed shop must supply private delivery, credential protection, a secure WebAuthn origin, abuse controls and retention policies.

### Connect a read-only assistant

Run `cargo +stable run --locked -- account-shop --assistants` for personal orders. For work purchases use `account-shop --companies --assistants`. Put `--live` last. This opt-in runs Core’s customer delegation migrations in the private account shop. Back up the stopped cluster before upgrading. Disabling the flag removes access without deleting the grant records.

1. Use fictional accounts only. Sign in, add a passkey and select the purchasing context. Open **My account → Connected assistants**. Check the login, local client and context before approving.
2. Choose **Allow my orders here** (`orders.read`). Even reviewers see only their own purchases through this connection. Reviewers can separately approve **Allow all buyers’ orders** (`company.orders.read`) for the selected company. Confirm each decision with your passkey. Neither permission allows payment or changes to orders.
3. Use the [private MCP connector](mcp/README.md#check-purchase-history) with the file named on the connection. Keep this temporary inbox private. Ask “Where is my latest order?” Check the newest purchase within the approved scope, then compare payment with fulfilment. A reviewer’s **Orders** page includes every buyer at that company, so its first row may differ from the reviewer’s own latest order.
4. Return to **My account** to inspect the scope, context and expiry of each grant. **Disconnect** one and check that its tools stop working. Other grants continue. Signing out or switching contexts does not revoke consent. Core [limits grants to 15 minutes](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-customer-postgres/src/lib.rs#L278). Each read requires current account and membership authority. Restarting the preview generates a new client secret, so previous grants no longer match the [registration binding](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-customer-postgres/src/lib.rs#L86). A disconnect cannot retract results already shared.

This native demo runs a confidential client and OAuth code exchange in process. Its example HTTPS identifiers are not network endpoints. The browser uses `POST /account/passkey/assistant` and `/account/passkey/approve` for a one-use assertion, then `/account/assistants/revoke` to disconnect. The connector calls `POST /assistant/history` with a bearer credential, not a browser cookie. The public stock connector never gains purchase access.

### Shop for a company

The [pinned Core guide](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/docs/pages/how-to/operations/companies.md) describes a custom store and says the starter has no company selector. This Storefront shows active members the **Shopping for** selector when you enable `--companies`. It stays hidden by default.

Start `cargo +stable run --locked -- account-shop --companies` (append `--live` for theme edits). This runs Core's company migrations in the account shop. It does not create companies or approve members. In a custom preview call `Database::enable_companies` before moving the database into `web::account_shop`. Use Core's company adapter to approve fictional members with the store-local customer ID as the person ID. Run `cargo +stable test --locked --test accounts company_switch -- --ignored` for a disposable example with two companies and two shoppers.

Start in **Personal**. With an active membership, choose **My account → Shopping for → Company → Switch**. `POST /account/context` requires the current cart revision. Switching restores that membership's cart, clears the latest receipt and pagination, and invalidates checkout forms in other tabs. Review the total again. Demo agreements 1 and 2 reduce each unit price by 10% and 20% respectively, rounding the resulting price to the nearest cent, halves up. Other agreements use catalogue prices. Pickup remains tax-exempt. Public stock and product JSON show catalogue prices.

By default, **Orders** shows only your own purchases under that active membership, including settled company sales from an integrated register. An expired agreement leaves history available but stops shopping. Leaving and rejoining does not restore your old membership’s purchases or carts. Sign out to discard all session carts. Without `--companies` the selector stays hidden and the switch route returns 404.

Grant `Permission::ViewCompanyOrders` separately to a reviewer. Selecting that company shows **All company orders** on the overview and order list, including purchases by former members. The view excludes personal purchases and other companies. Buying, approvals, invoices and member management never grant review access. Removing the grant narrows the next read to that member’s own orders and clears pagination. Keep the `reviewer` notice in custom account templates.

Back up existing company databases before starting this version. Core’s [company migration `0002_company_orders.sql`](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-companies-postgres/migrations/0002_company_orders.sql) preserves existing grants without adding reviewers. Older migrators reject it and older readers cannot decode the new permission. To roll back, restore the matching backup and binaries and reconcile later changes. See the pinned [order access checks](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-orders-postgres/src/buyers.rs) and [upgrade note](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/docs/upgrades/0.45.0.json).

At an integrated register, [select the company](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/docs/pages/how-to/selling/pos.md#sell-to-a-company) before payment and refresh prices and taxes. A cashier-selected company sale can split the total across tenders, such as cash and card, **in one checkout request**. The tenders must settle the full amount together. You cannot leave a balance to collect in a later request. This restriction applies only to `commit_customer_sale` with a company purchase. Personal and anonymous sales retain their existing partial-payment and recovery flows.

### Optional counter enrollment in a custom PostgreSQL preview

The stock CLI previews have no register or staff approval service. To exercise the integration with fictional data, run `cargo +stable test --locked --test accounts counter_sms -- --ignored`. The test supplies a local inbox and a fixture representing two published counter sales, one unsettled counter selection and one guest order.

1. Use [Core’s cashier-selected customer workflow](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/docs/pages/how-to/selling/pos.md). Don’t request a code, send a message or require an account at checkout. Keep the store-local customer ID on the trusted server. The test fixture stands in for Core’s [sale completion](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-pos-postgres/src/checkout.rs) and [buyer publication](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-orders-postgres/src/lib.rs); do not copy its SQL into a register.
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

In `account-shop`, `GET /account/orders/{id}` loads a purchase with Core’s `buyer_detail` using the current verified personal or company context and CAD. Follow the list link: the internal ID can differ from the displayed number. Missing and inaccessible purchases return the same empty 404. Switching contexts also changes which detail links work. This page is independent of the latest session receipt at `/orders/{number}`. Responses use `Cache-Control: no-store`.

Only `account-shop --companies` supports `POST /account/context`. Submit `company` (0 for personal or an active company ID from `companies`) and the current `revision` from the signed-in browser. A stale form returns 409. A successful switch redirects to `/account`.

Keep `templates/account.html` in every theme, even when accounts are off. The shared template flags `accounts` and `signed_in` control the navigation and guest receipt invitation. Only `account.html` receives `counter` (enrollment enabled) and `email` (email or passkey sign-in name, empty for guests). With `history` enabled, `orders` distinguishes the full list from the overview. When `reviewer` is true, show **All company orders** and the selected company on both views. Use `items` for the rows, `filters` for the current search and `next` for the continuation.

When upgrading an existing account theme, merge the navigation, filters, purchase list, `history_only` and `reviewer` notices and **Shopping for** selector from `templates/account.html` and the responsive rules from `assets/shop.css`. Keep the selected `company` label from `templates/base.html` visible. Merge the `connections is not none` blocks for assistant navigation, passkey approval and disconnection. Preserve `data-scope`, `data-revision`, the passkey enrollment button and `#passkey-status`. Update `src/web/accounts/passkey.js` with the template. Include `src/web/accounts/history.rs`, `src/web/accounts/companies.rs`, `src/web/accounts/assistants.rs` and `src/web/accounts/assistants/tools.rs` even when the options are off. Update the manifest and lockfile together.

Include `templates/purchase.html` and `src/web/accounts/purchase.rs` even when accounts are disabled. Preserve the purchase number links. Keep the original quote, current totals and recorded events separate. Leave HTML escaping enabled for labels, choices, notes and tracking. The orders adapter’s `payments` feature reads recorded payment revisions. Only the disposable timeline test installs the payments schema. The detail view adds no preview migrations or payment provider.

### Try private guest tracking

Guest email is saved with the order in PostgreSQL. Memory demos need no email. Only `account-shop` offers tracking out of the box. Stay signed out, use `ali@example.test` and select **Send a private tracking link**. Open the URL in `ali@example.test.guest` in the temporary inbox. To request a replacement, enter the original email on the tracking page and select **Request replacement**. Then open `ali@example.test.verify` and confirm. These files hold the latest message of each kind and disappear when the preview stops. Keep the inbox private.

To use another local delivery double, attach `axum::Extension(web::GuestDelivery::new(Default::default(), callback))` to the PostgreSQL shop router with `.layer(...)`. The callback receives the original fictional address and a private URL after commit. Never log either. Pass `baskrel_orders_postgres::guest::Lifetime` with a positive day count to change the 30-day default. See the [disposable checkout test](tests/storefront.rs).

The latest receipt still opens in the original browser. Anyone with the link can see only this purchase’s original items, totals, payment progress, status and shipment count. The code after `#` stays out of HTTP request URLs. Without JavaScript, paste it into **Private code**. Never log request bodies.

To replace an expired link, open it, enter the original email and select **Request replacement**. Confirm the latest [verification message within 15 minutes](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-orders-postgres/src/guest.rs#L123-L150). A new link goes to the original mailbox and the old one stops working. Erasure revokes links and pending verification. Registration does not claim guest orders. Older binaries reject [Core orders migration `0025`](https://github.com/baskrel/baskrel/blob/9f360f313d9ad3bce472695c2ec3d194da1d6f30/crates/baskrel-orders-postgres/migrations/0025_guest_tracking.sql). When restoring a backup, revoke restored links and proofs before allowing reads.

When updating a theme, copy the `guest` section of [checkout.html](templates/checkout.html) into the checkout form. Keep `email` required only for guests in PostgreSQL and render the optional `tracking` checkbox only when enabled. A missing or invalid guest email returns 400. Retries ignore email case and surrounding whitespace. A different valid normalized address or a change to the tracking choice makes the retry stale (409).

## Local storage

Every shop needs PostgreSQL. For native development on macOS or Linux, install the matching client and server tools before setup. On Windows use [Compose](#keep-a-local-shop-with-compose) or WSL. The project uses a private cluster under `local/pgdata`. Development uses a temporary Unix socket. No existing database credentials or running server are needed. The same catalogue and session rules apply as in [Compose](#keep-a-local-shop-with-compose).

Without those tools, `new`, `dev` and `doctor` stop and tell you what to install. Unset `PGOPTIONS` too: `new`, `dev` and `account-shop` refuse to start with it, while `doctor` never opens the database and still passes. To try a disposable copy of the sample at any time, stop your preview and run `cargo +stable run --locked -- import-demo`. This mode uses embedded assets and resets on restart.

## Make it yours

The container build includes `custom/` so Cargo can compile your feature crates. Keep private data and exports under `local/`, outside the build context. Rebuild after changing Rust code.

A shop made with `baskrel new` gets its own `AGENTS.md`. It says which files belong to the shop, how to add a feature under `custom/` with its own tables and routes, and how to update by hand.

Generated shops also include the opt-in [grouped picker crate and synthetic example](custom/grouped-picker/README.md). It is not connected to the shop; a store must supply and secure its own authoritative host before using it for orders.

Edit [page layouts](templates), [product artwork](src/product_art.rs), [import mapping](src/catalogue.rs), [checkout policy](src/shop.rs) and [HTTP routes](src/web.rs). [Baskrel Core](https://github.com/baskrel/baskrel) provides availability, money and quantity types, pinned in [Cargo.toml](Cargo.toml).

This is a loopback development store. Plan production storage, access controls, taxes, shipping, payments, URL redirects and any extension-specific migration before accepting real orders.

## Verify changes

The `--workspace` flag includes feature crates under [custom](custom/README.md). After adding or changing a crate or dependency, finish the wiring, then run `cargo +stable check --workspace` to refresh `Cargo.lock` before these `--locked` commands.

```sh
cargo +stable fmt --all --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
```

For browser checks, stop your preview and use Node.js 22+, npm and a local Chromium executable. The account and live-edit browser checks and the ignored Rust tests also require the PostgreSQL server tools.

```sh
cargo +stable build --locked
npm ci --prefix tests --ignore-scripts --no-audit --no-fund
export SITE_CHROMIUM=/path/to/chromium
node tests/browser.cjs
node tests/accounts.cjs
node tests/dev.cjs
cargo +stable test --locked --lib --test commands --test database --test features --test storefront --test accounts -- --ignored
```

### Check the Grouped Product picker

Run from the workspace root with stable Rust via rustup, Node.js 22+, npm and installed Chrome. Replace the Chrome path if your executable is not called `google-chrome`.

```sh
npm ci --prefix tests --ignore-scripts --no-audit --no-fund
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo +stable build --locked -p baskrel-grouped-picker --example synthetic
export PICKER_SAMPLE="$CARGO_TARGET_DIR/debug/examples/synthetic"
export SITE_CHROMIUM="$(command -v google-chrome)"
test -x "$SITE_CHROMIUM" && node tests/picker-browser.cjs
```

Expect one passing test. If Chrome fails to launch, check `SITE_CHROMIUM`. If the test asks you to build the example, check `PICKER_SAMPLE` against the build directory. The test starts its own synthetic server on a temporary loopback port. It checks that editing one configuration leaves the other intact, not that a real shop can fulfil the order.

### Check the disposable container

CI gives the container its own job so a slow image build cannot use up the shop checks’ time. From the repository root with Docker running, a POSIX shell, `curl` and `grep`, run:

```sh
docker build -t baskrel-storefront .
sh tests/container.sh docker
```

For Podman, replace `docker` with `podman` in both commands. The script uses a temporary loopback port and removes the container on exit. Exit zero means the demo started, the beanie had two units online and an unexpected Host header returned 403. A nonzero exit after a successful build points to the container run or these probes. This does not test Compose persistence.

The original code is [MIT licensed](LICENSE). Keep the [WooCommerce license and notices](fixtures/LICENSE-WooCommerce.txt) with the sample.

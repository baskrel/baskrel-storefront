# Work on this shop

This is a local development store made from the Baskrel starter. `baskrel-starter.toml` records the starter version and Baskrel Core revision it was created with. Do not edit that record.

## Which files are whose

The shop's own files, yours to change:

- `custom/` holds new features, and `src/features.rs` connects the ones with their own tables or routes.
- `templates/` and `assets/` hold the pages, styles and artwork.
- `baskrel.toml` holds the shop name, catalogue choice and headless setting.
- `local/` holds private data, including native database files and imported catalogues. Git ignores it. Never publish it.

Compose keeps its PostgreSQL orders volume outside the shop folder. The native preview reads a separate order history.

Shared Baskrel files, which a newer starter may change:

- `src/` except `src/features.rs`, `migrations/`, `tests/`, `mcp/` and `fixtures/`
- `Cargo.toml`, `Cargo.lock` and `custom/README.md`
- The Dockerfile, container build exclusions and Compose service definition
- All Baskrel Core dependencies pinned together in `Cargo.toml`: `baskrel-cart`, `baskrel-catalog`, `baskrel-companies`, `baskrel-companies-postgres`, `baskrel-customer-accounts-postgres`, `baskrel-customer-postgres`, `baskrel-oauth`, `baskrel-orders`, `baskrel-orders-postgres`, `baskrel-tax`, `baskrel-values` and the test dependency `baskrel-payments-postgres`

Never hand edit Baskrel Core or its downloaded source, a migration that has already been applied, or a version or revision pin.

## Add a feature

Put it in `custom/<feature>/` as its own crate. Run these from the shop folder:

```sh
cargo +stable new --lib --vcs none custom/<feature>
```

Do not create any other kind of folder in `custom/`. Write the feature and its tests in the new crate, and put any dependencies it needs in its own `Cargo.toml`.

Keep the wiring into shared files minimal:

1. Add one line under `[dependencies]` in `Cargo.toml`: `<feature> = { path = "custom/<feature>" }`.
2. Connect tables and routes in `src/features.rs`, as shown in [Store data](#store-data). The loopback checks cover those routes, in headless shops too.
3. Call any other behaviour, such as a stock rule, from the one place in `src/` that needs it.

Only after all dependencies and wiring are in place, refresh `Cargo.lock`:

```sh
cargo +stable check --workspace
```

Commit the `Cargo.lock` change with the feature. If you change a dependency later, run this again before the checks.

The feature crate cannot depend on the shop crate. Pass it the values it needs. If it needs behaviour that only a change to shared files can give, say so before making that change.

## Store data

Every shop needs PostgreSQL. The starter runs each feature's migrations when the shop starts, then shares one connection pool with their routes. If a migration fails, the shop stops and leaves saved orders alone.

To give a feature its own tables:

1. Add `axum` and `sqlx` to the feature's `Cargo.toml`, copying `sqlx`'s line from the shop's. Use `axum = { version = "0.8", default-features = false }` plus the features you need.
2. Put numbered SQL files in `custom/<feature>/migrations/`, such as `0001_notes.sql`. Create every table in the `store` schema, never in `public`.
3. Add `custom/<feature>/build.rs`. Without it, Cargo does not notice a new migration and the shop silently runs without it.

   ```rust
   fn main() {
       println!("cargo:rerun-if-changed=migrations");
   }
   ```

4. Give the feature these two functions. Name the history table after the feature, using underscores.

   ```rust
   use axum::{Router, extract::State, http::StatusCode, routing::get};
   use sqlx::{PgConnection, PgPool, migrate::MigrateError};

   pub async fn migrate(db: &mut PgConnection) -> Result<(), MigrateError> {
       sqlx::migrate!()
           .dangerous_set_table_name("store._example_migrations")
           .run(db)
           .await
   }

   pub fn routes(pool: PgPool) -> Router {
       Router::new().route("/", get(first_note)).with_state(pool)
   }

   async fn first_note(State(pool): State<PgPool>) -> Result<String, StatusCode> {
       sqlx::query_scalar("SELECT note FROM store.example_notes ORDER BY id LIMIT 1")
           .fetch_one(&pool)
           .await
           .map_err(|_| StatusCode::NOT_FOUND)
   }
   ```

5. Call both from `src/features.rs`. Nest the routes under a path of their own. Two features with the same path stop the shop at startup.

   ```rust
   use axum::Router;
   use sqlx::{PgConnection, PgPool, migrate::MigrateError};

   pub async fn migrate(db: &mut PgConnection) -> Result<(), MigrateError> {
       example::migrate(db).await?;
       Ok(())
   }

   pub fn routes(pool: PgPool) -> Router {
       Router::new().nest("/example", example::routes(pool))
   }
   ```

Then follow these rules:

- Never edit or remove a migration that has been applied. Add another.
- Never write to or lock `pickup_orders` or Baskrel Core's tables from a feature. Checkout blocks the shop's only thread while it saves, so a conflicting lock would hang the shop.
- A feature cannot save in the same transaction as an order. Say so before promising it.
- The `account-demo` and `account-shop` previews do not run features.
- Escape any stored text a feature puts in HTML. Inline styles and scripts are blocked.
- Put tests that need the shop's database in `tests/<feature>.rs`. Keep the app in scope until the response arrives, because it owns the database. `tests/features.rs` already checks that every registered migration applies.
- Do not write to `pickup_orders` directly. `Database::record` bypasses guest email storage and tracking. Keep the PostgreSQL guest checkout path through `Database::record_guest`. For signed-in checkout pass the reviewed purchase and a trusted `BuyerSession` from server authentication to the acceptance transaction, never from the checkout form. `Database::record_for` is for personal purchases only. Use `Database::restore` to rebuild stock once from the journal.
- When adapting `templates/checkout.html`, preserve the required `email` field under `guest` and the optional `tracking` checkbox under `guest` and `tracking`. Use fictional addresses. Never log guest links or request bodies.

For Podman or Docker, follow the README. The standalone image always runs the disposable sample. Compose uses this shop’s settings and keeps orders in a separate PostgreSQL volume. Rebuild after changing feature crates. Keep private files out of the build context.

The optional passwordless previews in [README.md](README.md) under “Try passwordless accounts” require localhost instead of the numeric address below. Use fictional buyers only. The disposable account demo ignores the project catalogue. The PostgreSQL account shop uses the project catalogue but keeps its own cluster, separate from ordinary dev and Compose. Do not read out inbox codes. Only for a requested private history check, follow [the MCP guide](mcp/README.md) with `account-shop --assistants`. Leave each passkey approval to the user. Pass the selected file path to the private connector. Never display, copy or commit its bearer credential.

Leave BASKREL_CONTAINER unset on native hosts. The image sets it to listen on all container interfaces. Publish port 4317 only on host loopback and avoid host networking.

## Set up and run

1. Check Git, stable Rust via rustup and the PostgreSQL server tools. Ask before installing system software.
2. Run `baskrel doctor --json --non-interactive`, then keep `baskrel dev --json --non-interactive` running in a separate terminal. Without the CLI use `cargo +stable run --locked -- verify` and `cargo +stable run --locked -- dev`.
3. Wait for your own process to report its URL. If port 4317 is busy, leave the existing service alone and do not query it.
4. Read the current products, then report the URL, product count and storage mode:

   ```sh
   curl --fail --silent --show-error http://127.0.0.1:4317/products.json
   ```

5. Check stock using a `sku` from that list in place of `<sku>`. If the list is empty, there is no stock to check: skip this and say so.

   ```sh
   curl --fail --silent --show-error --get --data-urlencode 'sku=<sku>' http://127.0.0.1:4317/stock
   ```

Never reset local data to make counts match. Never publish or connect a live store.

## Check the work

Start a behavior change with a failing test, in the feature's crate where possible. Then run all of these:

```sh
cargo +stable fmt --all --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
cargo +stable test --locked --test features -- --ignored
cargo +stable run --locked -- verify
```

Keep cents and stock exact. Keep loopback-only access, escaped imported text, duplicate protection and stock checks. Keep exports and private data out of Git. Use Conventional Commits.

## Check a new Core revision

Read Core's [Update Baskrel](https://github.com/baskrel/baskrel/blob/main/docs/guide/public/update-baskrel.md) before changing the Core revision. To compare the revision this shop pins with a candidate, run this from the shop folder:

```sh
baskrel check --core <core> <revision>
```

`<core>` is a Baskrel Core clone you trust that holds both revisions, and `<revision>` is the candidate. It runs that clone's `scripts/check-store.sh`. The clone's `tools/store-check/README.md` says what the check needs and covers. Exit 0 means nothing unexpected changed, 1 means something did and 2 means the check could not run. Pass your own cases with `--cases` and reviewed changes with `--expected`.

This compares Core with made-up stores. It does not run this shop's features or read its data, and `baskrel doctor` remains the check of this shop's products.

## Update by hand

There is no update command and no automatic merge. Take these steps in order and stop if one fails. Start in the shop folder, and stay there unless a step changes folder. `<shop>` is that folder's name.

1. **Save your work.** Commit it, unless `git status` shows nothing to commit. Check that nothing you meant to keep is left out.

   ```sh
   git status
   git add --all
   git commit -m "chore: save work before update"
   ```

2. **Record how it behaves now.** Run the checks above. For a Compose shop, record the container engine, Compose project name and orders volume. Use that same Compose setup for both comparisons. Start the preview in a second terminal in the shop folder and list the current products:

   ```sh
   curl --fail --silent --show-error http://127.0.0.1:4317/products.json
   ```

   Note the product count. For a few `sku` values from that list, note the stock. If the list is empty, record zero products and skip the stock command.

   ```sh
   curl --fail --silent --show-error --get --data-urlencode 'sku=<sku>' http://127.0.0.1:4317/stock
   ```

3. **Back up.** Stop the native preview with Ctrl+C or stop Compose using the README’s stop command. For Compose, verify the service is stopped and back up its PostgreSQL orders volume separately. The folder copy below excludes that volume. Confirm you can restore the backup before proceeding. Never remove the original volume. Copy the whole folder to a new name, not already in use, outside the shop. Git does not save `local/`, so a commit alone is not a backup.

   ```sh
   cp -Rp . ../<shop>-backup
   ```

4. **Get a newer starter beside the shop.** This installs the latest CLI. Make the fresh shop from the folder that contains yours, then return to your shop:

   ```sh
   cargo +stable install --locked --force --git https://github.com/baskrel/baskrel-storefront.git baskrel
   cd ..
   baskrel new <fresh-shop>
   cd <shop>
   ```

5. **Bring over shared changes.** From your shop folder, not the fresh one, compare the shared files and review every difference. Apply changes only to your shop. Keep your own `src/features.rs`. Copy the fresh one only if your shop has none. `git diff` exits with code 1 when files differ, which is not a failure. For example:

   ```sh
   git diff --no-index src ../<fresh-shop>/src
   ```

   Copy `templates/account.html` from the fresh shop if missing. The binary embeds it even when accounts are disabled. If it already exists, merge the order navigation, filters and purchase list. Merge the responsive list and card styles from `assets/shop.css` and the optional account links from the base and receipt templates. Preserve your own theme. Include `src/web/accounts/history.rs` in the shared source changes.

   Include `src/web/accounts/companies.rs` even when companies are disabled. Merge the company selector and `reviewer` notice in `templates/account.html` and the company label in `templates/base.html`. Before starting `account-shop --companies`, review “Shop for a company” in [the README](README.md). Back up existing company data before migration 0002. Grant `ViewCompanyOrders` only to designated reviewers.

   Keep `templates/purchase.html` even if accounts are disabled. Include `src/web/accounts/purchase.rs` and merge the number links and receipt styles. Keep the orders adapter’s assistant feature (which enables buyers) and payments feature. Include `src/web/accounts/assistants.rs`, `src/web/accounts/assistants/tools.rs` and `mcp/history.mjs`. Merge the Connected assistants section and passkey controls even if the runtime option stays off. The local checkout does not collect payments. In the PostgreSQL account preview, open a signed-in purchase from Orders, check the timeline, then switch contexts or sign out and verify the link no longer opens.

   Merge the fresh `templates/checkout.html` guest section into your checkout form. Keep the required `email` field under `guest`, even when tracking is unavailable, and the optional `tracking` checkbox inside its own condition. PostgreSQL guest checkout returns HTTP 400 without an email. Test with `guest@example.test`.

   Take new pins by copying `Cargo.toml` and `Cargo.lock` from the fresh shop, then add your feature dependency lines again. Bring over the other shared changes, keeping your own. If both sides changed the same code, or the newer starter changes a migration you have applied, stop and ask. Only after every change is in, run `cargo +stable check --workspace` to refresh `Cargo.lock`.

6. **Compare the results.** Before upgrading the journal, read “Keep orders across catalogue edits” in `README.md`. In your shop folder, repeat step 2 with the same SKUs, restarting the preview. For Compose, rebuild the image and use the original engine, project name and volume. Product counts, stock and checkout results should match unless the update says why they differ. If they do not, keep the backup and stop.

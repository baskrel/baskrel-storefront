# Work on this shop

This is a local development store made from the Baskrel starter. `baskrel-starter.toml` records the starter version and Baskrel Core revision it was created with. Do not edit that record.

## Which files are whose

The shop's own files, yours to change:

- `custom/` holds new features.
- `templates/` and `assets/` hold the pages, styles and artwork.
- `baskrel.toml` holds the shop name, catalogue choice and headless setting.
- `local/` holds private data, including saved orders and imported catalogues. Git ignores it. Never publish it.

Shared Baskrel files, which a newer starter may change:

- `src/`, `migrations/`, `tests/`, `mcp/` and `fixtures/`
- `Cargo.toml`, `Cargo.lock` and `custom/README.md`
- Baskrel Core, the `baskrel-catalog` and `baskrel-values` dependencies that `Cargo.toml` pins

Never hand edit Baskrel Core or its downloaded source, a migration that has already been applied, or a version or revision pin.

## Add a feature

Put it in `custom/<feature>/` as its own crate. Run these from the shop folder:

```sh
cargo +stable new --lib --vcs none custom/<feature>
cargo +stable check --workspace
```

The second command records the new crate in `Cargo.lock`. Commit that change with the feature. Do not create any other kind of folder in `custom/`.

Keep the wiring into shared files minimal:

1. Add one line under `[dependencies]` in `Cargo.toml`: `<feature> = { path = "custom/<feature>" }`.
2. Call the feature from the one place in `src/` that needs it. Merge any routes in `src/web.rs` before the `local_only` layer, so the loopback checks cover them.

The feature crate cannot depend on the shop crate. Pass it the values it needs. If it needs behaviour that only a change to shared files can give, say so before making that change.

## Store data

- A feature's tables go in a separate `store` schema, never in `public`. Its migrations live in `custom/<feature>/migrations/`. Never edit one that has been applied. Add another.
- The starter does not yet run feature migrations or give features a database connection. Explain this and agree on the wiring before adding storage.
- Do not use direct SQL on Baskrel's `pickup_orders` table where a Baskrel function does the job. Use `Database::record` and `Database::restore`.

## Set up and run

1. Check Git and stable Rust via rustup. Ask before installing system software.
2. Run `baskrel doctor --json --non-interactive`, then keep `baskrel dev --json --non-interactive` running in a separate terminal. Without the CLI use `cargo +stable run --locked -- verify` and `cargo +stable run --locked -- dev`.
3. Wait for your own process to report its URL. If port 4317 is busy, leave the existing service alone and do not query it.
4. Report the URL, product count and storage mode. Read `/products.json` and, for a SKU you have, stock:

```sh
curl --fail --silent --show-error http://127.0.0.1:4317/products.json
```

Never reset local data to make counts match. Never publish or connect a live store.

## Check the work

Start a behavior change with a failing test, in the feature's crate where possible. Then run all of these:

```sh
cargo +stable fmt --all --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
cargo +stable run --locked -- verify
```

Keep cents and stock exact. Keep loopback-only access, escaped imported text, duplicate protection and stock checks. Keep exports and private data out of Git. Use Conventional Commits.

## Update by hand

There is no update command and no automatic merge. Take these steps in order and stop if one fails.

1. **Save your work.** Commit it. Check that nothing you meant to keep is left out.

   ```sh
   git status
   git add --all
   git commit -m "chore: save work before update"
   ```

2. **Record how it behaves now.** Run the checks above. With the preview running, note the product count and the stock of a few SKUs:

   ```sh
   curl --fail --silent --show-error 'http://127.0.0.1:4317/stock?sku=woo-beanie'
   ```

3. **Back up.** Stop the preview with Ctrl+C. Copy the whole folder to a new name outside the shop. Git does not save `local/`, so a commit alone is not a backup.

   ```sh
   cp -Rp . ../<shop>-backup
   ```

4. **Get a newer starter beside the shop.** This installs the latest CLI. Run `new` from the folder that contains the shop:

   ```sh
   cargo +stable install --locked --force --git https://github.com/baskrel/baskrel-storefront.git baskrel
   baskrel new <fresh-shop>
   ```

5. **Bring over shared changes.** Compare the shared files and review every difference. For example:

   ```sh
   git diff --no-index src ../<fresh-shop>/src
   ```

   Take new pins by copying `Cargo.toml` and `Cargo.lock` from the fresh shop, then add your feature dependency lines again and run `cargo +stable check --workspace`. Keep your own changes in the other shared files. If both sides changed the same code, or the newer starter changes a migration you have applied, stop and ask.

6. **Compare the results.** Repeat step 2. Product counts, stock and checkout results should match unless the update says why they differ. If they do not, keep the backup and stop. A change to the catalogue bytes starts a separate order history.

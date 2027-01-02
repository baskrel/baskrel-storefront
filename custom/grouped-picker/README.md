# Opt-in grouped picker

This crate supplies a reusable grouped-product picker for an application that
implements the `Host` contract below. It is not connected to the default
storefront, catalogue, cart or checkout. The bundled synthetic host is a
disposable demonstration, not a configured shop or a production commerce
engine. Do not use the synthetic host for real orders.

## Run the synthetic example

From the workspace root, use a private build directory and start the example:

```sh
export CARGO_TARGET_DIR="$PWD/local/picker-target"
cargo +stable run --locked -p baskrel-grouped-picker --example synthetic
```

Open the printed loopback URL. The process chooses its own temporary port,
keeps separate in-memory carts, and discards everything when stopped. It has
two synthetic fruit choices and a test-only `POST /control/price` endpoint that
changes the displayed terms. It uses a same-origin check and local sessions
only for the example; a real application must supply its own production
security and persistence.

To try an availability conflict, select Apple and choose **Update quote**.
Before accepting, run this in the example page's browser console:

```js
await fetch("/control/availability", { method: "POST" });
```

This same-origin, test-only control disables Apple for all sessions until
restart. Accepting a pending Apple add or edit now returns HTTP 409 and
leaves the cart unchanged. Reopen the picker or the cart's **Edit** link:
Apple is disabled. Submitting Apple from an old form returns HTTP 422.
Choose Pear, update the quote and accept it instead. Retrying an Apple
request that already succeeded with the same token and session returns
the original result without adding another entry.

For the automated browser scenario, first build the example, install the
browser test dependencies as described in the workspace README, and run:

```sh
cargo +stable build --locked -p baskrel-grouped-picker --example synthetic
export PICKER_SAMPLE="$CARGO_TARGET_DIR/debug/examples/synthetic"
export SITE_CHROMIUM=/path/to/chromium
node tests/picker-browser.cjs
```

The test starts and stops its own example process. It exercises two
configurations, an edit, separate browser sessions, simultaneous retries,
availability conflicts and changed-price reacceptance. It does not verify a Core-backed
host, real stock, payments or checkout.

## Connect an application

An application may mount `router(Arc<dyn Host>)` under its own Axum router.
The application must authenticate the shopper and insert an Axum
`Extension(SessionContext(...))` in middleware before requests reach this
router. The context identifies the shopper's current basket to the host; both
`product` and `quote` receive it so the host can account for that basket's
demand. These routes return 401 when the extension is absent. Never construct
the extension from an unverified header, cookie or other shopper-supplied
value. Authentication, cookie security and CSRF protection remain the host's
responsibility; this crate does not implement them.

The host's `product` method supplies a product name, display price and nested
groups and choices for `GET /{id}`. The route returns 404 when the host returns
`None`. A quantity form sends alternating group and choice IDs to the host's
`quote` method via `POST /{id}/quote`. A successful quote returns a fresh
projection and an opaque host-issued review token. A rejected quote returns
HTTP 422, displays the host's error and retains choices still present in the
projection so the shopper can retry. It instead returns 404 if `product`
returns `None` for a new entry or `edit` returns `None` for an edit, even if
the product itself still exists.

The host must treat every submitted path, quantity, entry ID and token as
untrusted and validate them, including availability and all pricing. The route
does not accept a price from the browser. All displayed host text is HTML
escaped. IDs must be
nonempty and unique among siblings; the path alternates group and choice IDs.
Encoded paths are limited to 64 IDs and 4,096 bytes; longer paths can render
but their submissions return HTTP 400, even when the quantity is zero.

The host supplies each group's requirement and progress text, each choice's
availability text and maximum, and the price breakdown as label/value pairs.
The picker disables a choice with maximum zero. The host must still validate
all submitted choices; disabled HTML is not an authorization check. A
successful `Quote` supplies a separate summary of the exact reviewed selection
and price details, including any base, discounts and tax the host wants to
show. The picker does not calculate any of those commerce values. Progress and
availability reflect the last host projection, not unsubmitted edits; select
**Update quote** to refresh them.

### Configure repeated children independently

A single `Choice` with `max: 2` has one set of nested controls. Use quantity
two when both units share the same configuration. For independent copies,
build a bounded set of sibling choices instead. For example, for product
`10`, group `1`, let `child_20()` build a fresh projection of variant `20`
with group `2` (choose `30` or `40`) and group `3` (choose `50` or `60`).
Set group `1`'s `choices` to:

```rust
vec![
    child_20().into_occurrence("a", "Box 1"),
    child_20().into_occurrence("b", "Box 2"),
]
```

Each call replaces the choice ID and label, prefixes its immediate group
legends with the copy label and caps the maximum at one (zero stays disabled).
The host chooses how many controls to offer. Bound the whole projection;
do not expand stock quantities into controls. Repeat this pattern wherever
deeper children need independent choices. A slot replaces a choice ID, so
the same 64-ID path limit applies.

For two required boxes, the host receives these positive `Selection.path`
values (shown with `/` separators), each with quantity one:

| Slot | Parent | Group 2 | Group 3 | Resolved child |
| --- | --- | --- | --- | --- |
| Box 1 | `1/a` | `1/a/2/30` | `1/a/3/50` | `20(30,50)` |
| Box 2 | `1/b` | `1/b/2/40` | `1/b/3/60` | `20(40,60)` |

Resolve each full path against the trusted projection for this shopper,
product and entry. Both `a` and `b` map to `20` here. They are opaque
placement IDs, not stock keys or canonical recipe IDs. Assemble each
subtree under its own prefix **before** replacing slots with variants.
Swapping `50` and `60` changes the recipe even though totals stay the same.

Never trust posted IDs. Reject unknown, duplicate or stale placements,
missing required slots, children without selected parents, invalid group
choices and quantities above individual or combined limits. Zero quantities
are omitted. Keep slot bindings stable across quote, changed terms and
edit; return the same paths in `Edit` and `Changed`, and bind acceptance
to the reviewed pairing. Do not recycle an old ID for a different placement.
See `tests/nested.rs` (`independent_nested_pairings`) for the router
round trip with a two-recipe fixture, not a production validator.

## Cart contract

`cart` must return only the current session's entries. The picker lists them
at `GET /cart` with edit links. Product ID `cart` is reserved by this route.
`GET /{id}/edit/{entry}` invokes `edit`, which must return an entry only if it
belongs to the current session and product. The default `cart` and `edit`
callbacks return `None`, so those routes return 404 until configured. The
picker passes the requested entry to `quote`; the host must
recheck ownership and account for the current basket when projecting and
quoting. IDs that are empty, `.` or `..` cannot be linked to an edit page.

The host must bind each quote token to the session, product, cart identity and
version, exact selections, all accepted terms and, for edits, the specific
entry and its version. It must enforce those bindings server-side. Tokens are
untrusted input, not proof of a valid review by themselves.

On `POST /{id}/add`, `commit` must atomically recheck the token, session,
ownership, availability and current terms, then apply exactly that add or edit.
It must persist an idempotency result so an exact retry returns the same result
without another mutation, including under concurrent requests. A token used
with another session or product, altered context, or conflicting operation
must fail. Do not implement the operation by trusting the token's contents or
the displayed price. `Changed` must not mutate the cart: return the previous
terms and a fresh review and token, requiring an explicit new acceptance.
`Changed` and `Conflict` return HTTP 409. The default `commit` returns
`Conflict` and therefore HTTP 409. The picker cannot enforce these guarantees
if the host does not implement them.

The cart list and commit response are host projections, not a checkout.
The host must revalidate at checkout. The route does not provide CSRF
protection, persistence or production session management.

The crate does not provide a production cart host or checkout revalidation.
Trusted session context only scopes host calls; it does not by itself
implement session isolation. The example is not a Core integration.

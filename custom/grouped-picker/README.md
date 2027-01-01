# Grouped picker (in progress)

This crate is an opt-in experiment, not a working grouped product picker.
It is not connected to the default storefront, catalogue, cart or checkout.
Do not use it for orders.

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
projection. If the product still exists, a rejected quote returns HTTP 422,
displays the host's error and retains choices still present in the product
projection so the shopper can retry. If the product no longer exists, it
returns 404.

The host must treat every submitted path and quantity as untrusted and validate
them, including availability and all pricing. The route does not accept a
price from the browser. All displayed host text is HTML escaped. IDs must be
nonempty and unique among siblings; the path alternates group and choice IDs.
Encoded paths are limited to 64 IDs and 4,096 bytes; longer paths can render
but their submissions return HTTP 400, even when the quantity is zero.

The interface is provisional. It does not yet support progress, availability
display, cart mutations or checkout revalidation. Trusted session context
only scopes host calls; it does not by itself implement session isolation. Those
features require authoritative host operations before this crate is ready for
an actual shop. The test host is synthetic; it is not a Core integration.

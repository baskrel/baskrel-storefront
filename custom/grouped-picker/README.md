# Grouped picker (in progress)

This crate is an opt-in experiment, not a working grouped product picker.
It is not connected to the default storefront, catalogue, cart or checkout.
Do not use it for orders.

An application may mount `router(Arc<dyn Host>)` under its own Axum router.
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
display, session isolation, cart mutations or checkout revalidation. Those
features require authoritative host operations before this crate is ready for
an actual shop. The test host is synthetic; it is not a Core integration.

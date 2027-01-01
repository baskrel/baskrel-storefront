# Grouped picker (in progress)

This crate is an opt-in experiment, not a working grouped product picker.
It is not connected to the default storefront, catalogue, cart or checkout.
Do not use it for orders.

An application may mount `router(Arc<dyn Host>)` under its own Axum router.
The host's `product` method supplies a product name, display price and choice
labels for `GET /{id}`. The route returns 404 when the host returns `None`.
All displayed host text is HTML escaped. The host controls the display price;
the route does not accept an amount from the browser.

The interface is provisional. It does not yet support group paths, quantities,
quoting, availability, sessions, cart mutations or checkout revalidation.
Those features require authoritative host operations before this crate is ready
for an actual shop. The test host is synthetic; it is not a Core integration.

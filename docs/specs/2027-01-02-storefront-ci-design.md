# Storefront CI: picker and container checks

The `demo` job already installs the browser dependencies and builds the Rust workspace. Reuse those dependencies for the Grouped Product scenario, but resolve Chrome again because shell exports do not survive between steps. Build the locked synthetic example explicitly and derive `PICKER_SAMPLE` from the same target directory. The scenario runs without page JavaScript and fails the step on a browser error, timeout or failed assertion. It exercises the example, not a production catalogue or checkout.

The Docker build needs only a clean checkout. Run it in parallel in `container` with a 15-minute timeout rather than spending the remainder of `demo`’s 10 minutes. Both jobs inherit read-only contents access and neither checkout persists credentials. The smoke test runs only after the build succeeds; a passing probe covers demo stock and Host validation, not durable storage.

Reproduce either check independently using the [picker instructions](../../README.md#check-the-grouped-product-picker) or [container instructions](../../README.md#check-the-disposable-container). Local success does not verify runner tooling or timing. Check both job results on the proposed commit.

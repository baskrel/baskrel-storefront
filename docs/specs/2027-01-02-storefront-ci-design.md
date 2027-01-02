# Storefront CI: picker, generated shop and container checks

The `demo` job already installs the browser dependencies and builds the Rust workspace. Reuse those dependencies for the Grouped Product scenario, but resolve Chrome again because shell exports do not survive between steps. Build the locked synthetic example explicitly and derive `PICKER_SAMPLE` from the same target directory. The scenario runs without page JavaScript and fails the step on a browser error, timeout or failed assertion. It exercises the example, not a production catalogue or checkout.

The Docker build needs only a clean checkout. Run it in parallel in `container` with a 15-minute timeout rather than spending the remainder of `demo`’s 10 minutes. All jobs inherit read-only contents access and no checkout persists credentials. The smoke test runs only after the build succeeds; a passing probe covers demo stock and Host validation, not durable storage.

`tests/custom.cjs` builds a whole generated shop in its own target directory, so it shares little with `demo`. Run it in parallel in `generated-shop`, where an earlier failure in `demo` cannot hide its result.

Both Rust jobs cache compiled dependencies with `rust-cache`, pinned to a commit. Workspace crates are always rebuilt. The container build is not cached. A newer push cancels a pull request’s older run. Each push to `main` has its own concurrency group, so none replaces another.

Reproduce the picker and container checks independently using the [picker instructions](../../README.md#check-the-grouped-product-picker) or [container instructions](../../README.md#check-the-disposable-container). Local success does not verify runner tooling or timing. Check all three job results on the proposed commit.

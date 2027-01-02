# Your features

Give each new feature its own Rust crate in a folder here. Cargo picks it up as a
workspace member, and the `--workspace` checks build and test it.

A feature with its own tables or routes is connected in `src/features.rs`. The steps
are under Store data in a generated shop's `AGENTS.md`, or in `cli/shop-AGENTS.md` if you
cloned the starter itself.

After adding or changing a crate or dependency, finish the wiring, then run
`cargo +stable check --workspace` to refresh `Cargo.lock` before any `--locked` command.

Keep this file. Without it Cargo cannot load the workspace while there are no crates.
Do not add other folders here, including hidden ones.

# Your features

Give each new feature its own Rust crate in a folder here. Cargo picks it up as a
workspace member, and the `--workspace` checks build and test it.

Keep this file. Without it Cargo cannot load the workspace while there are no crates.
Do not add other folders here, including hidden ones.

# Rust patch version

When the selected changes include a Rust source file (`*.rs`), increment the
patch component of `[package].version` in the root `Cargo.toml` once.
Documentation-only commits keep the current version.

Read back the selected manifest version before committing. Create a tag only
when explicitly requested. Include CHANGELOG edits only when already part of the
selected change.

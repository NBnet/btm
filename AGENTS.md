# Working on btm

BTM (Blockchain Time Machine) is a Linux snapshot library and `btm` CLI for
ZFS and Btrfs. It takes hot backups of a data volume at a monotonic index
(block height or any dense counter), lists them, rolls back, and cleans
them. There is no consensus engine here: the safety properties are shell
safety, snapshot identity, destructive-rollback ordering, and retention.

## AI workflows

This file is the shared agent entrypoint. Reusable workflows live in
`.agents/skills/` and require explicit invocation; ordinary requests do
not implicitly authorize commits:

- `$x-review`: vertical category-by-category review (security last) of a revision, N commits, `A..B`,
  `staged`, `worktree`, or `all`. Updates [docs/audit.md](docs/audit.md)
  incrementally and summarizes changes in the response; does not commit.
- `$x-fix`: resolve findings and atomically commit each validated root cause or owned unit vertically by category.
- `$x-bump-version`: check version-bump eligibility and create at most one local bump commit.
  Apply the [Rust patch version rule](.agents/skill-rules/x-bump-version.md).
- `$x-overhaul`: compose `$x-tidy-docs` → `$x-review` → `$x-fix` → `$x-bump-version` over one scope under a single ledger.
- `$x-tidy-docs`: reconcile documentation, examples, and skill metadata with their sources vertically by owning topic, creating an atomic local commit per validated unit (see [.agents/skills/x-tidy-docs](.agents/skills/x-tidy-docs/SKILL.md)); versions unchanged.
- `$x-tidy-code`: merge duplicated and redundant code into its owner cluster by cluster without changing behavior, creating an atomic local commit per validated cluster (see [.agents/skills/x-tidy-code](.agents/skills/x-tidy-code/SKILL.md)); versions unchanged.

See the [repository review rules](.agents/skill-rules/x-review.md) for subsystem checks.

## Layout

```
src/lib.rs            # BtmCfg, SnapMode, SnapAlgo, public snapshot API
src/driver/mod.rs     # SnapDriver, retention (Fair/Fade), rollback target
src/driver/zfs.rs     # ZFS command strings and batched destroy
src/driver/btrfs.rs   # Btrfs command strings; rollback swap ordering
src/driver/external.rs
src/api/              # Unix-socket daemon protocol (Linux only)
src/bins/btm.rs       # CLI: list, rollback, clean, daemon
```

About 1.5K lines of Rust, including unit tests.

## Build & test

```bash
make fmt          # cargo fmt
make lint         # cargo fmt && cargo clippy
make test         # cargo test -- --test-threads=1
```

The crate root is `#![deny(warnings)]` and `#![deny(missing_docs)]`.
Snapshot orchestration needs Linux zfs/btrfs tooling. On other platforms
the library still compiles: `snapshot()` validates, warns once, and
returns `Ok(())`. Rollback, list, and clean are not platform-gated.
The non-Linux binary prints a warning and exits 0.

## Conventions

- No `#[allow(...)]`. Fix warnings at the source.
- No `unsafe`. This crate has none.
- Volume names reach a shell. `BtmCfg::validate_volume` /
  `validate_params` must run before any command string is built or
  executed, including paths that start from a struct literal.
- Public API changes must update the crate docs, `README.md`, and the
  matching guide under `docs/ai/patterns/`.
- Keep repository documentation, instructions, and commit messages in
  English. Respond to the user in their language.

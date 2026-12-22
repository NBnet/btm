# Working on btm

BTM (Blockchain Time Machine) is a Linux snapshot library and `btm` CLI for
ZFS and Btrfs. It takes hot backups of a data volume at a monotonic index
(block height or any dense counter), lists them, rolls back, and cleans
them. It aims to stay simple, practical, and efficient for normal,
non-adversarial local usage on a trusted host — do not add defensive
hardening against malicious local callers. Focus on correctness under
normal operation: valid volume/command handling, snapshot identity,
rollback ordering and cleanup, and retention.

## AI workflows

This file is the shared agent entrypoint. Reusable workflows live in
`.agents/skills/` and require explicit invocation; ordinary requests do
not implicitly authorize commits:

- `$x-review`: compose `$x-review-audit` → `$x-review-record` over the uncommitted changes (`git diff HEAD`), `N` (`git diff HEAD~N`), a commit sha (`git diff <sha>`), or
  `all` (audit, then persist the findings in one registry-only local commit).
- `$x-review-audit`: vertical category-by-category review (security last); strictly read-only, reports structured findings.
- `$x-review-record`: persist review findings and dispositions into [docs/audit.md](docs/audit.md) as one registry-only local commit.
- `$x-fix`: resolve findings and atomically commit each validated root cause or owned unit vertically by category.
- `$x-bump-version`: check version-bump eligibility and create at most one local bump commit.
  Apply the [Rust patch version rule](.agents/skill-rules/x-bump-version.md).
- `$x-overhaul`: compose `$x-tidy` → `$x-review-audit` → `$x-fix` → `$x-review-record` → `$x-bump-version` over one scope under a single ledger.
- `$x-tidy`: conservatively reconcile verified docs and provably safe code duplicates, creating an atomic local commit per validated topic or cluster (see [.agents/skills/x-tidy](.agents/skills/x-tidy/SKILL.md)); versions unchanged.

See the [repository review rules](.agents/skill-rules/x-review-audit.md) for subsystem checks.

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

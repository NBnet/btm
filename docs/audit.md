# Audit Findings

> Maintained by `$x-review-record` and `$x-fix` (and `$x-overhaul` through them).
> Entry format and severities: [review methodology](ai/review-core.md#phase-5-reporting).

## Open

### [HIGH] api: the daemon socket is an unauthenticated abstract Unix socket, so any local process can evict backups
- **Where**: `src/api/server/mod.rs:13-21`, `src/api/model.rs` (`SERVER_US_ADDR`), `src/api/client/mod.rs:7-16`
- **What**: `run_daemon` binds an abstract datagram socket, which has no filesystem permissions, and `tools/btm-daemon.service` sets no `User=`, so the daemon runs as root. It performs `cfg.snapshot(idx)` for the `idx` in every datagram without checking who sent it. An unprivileged local process that sends aligned indexes near `u64::MAX` makes those the newest snapshots. After about `cap + 1` requests Fair or Fade retention destroys every legitimate snapshot. A process that binds the address before the daemon does can answer `success: true` to `External` callers while no snapshot is made. The client does not check the reply's sender.
- **Why**: Trust boundary: a root daemon that accepts mutating requests from an unauthenticated endpoint. Traced from the code; not run live across uids.
- **Fix**: Move to a pathname socket with a restrictive mode or ownership, or check `SO_PEERCRED` on both sides. Reject an `idx` that is not greater than the newest snapshot. Document the trust model in `docs/ai/patterns/cli.md`.

### [HIGH] btrfs: rollback leaves the newer snapshots, so the re-grown chain collides with them and the default target is wrong
- **Where**: `src/driver/btrfs.rs:48-61` (`rollback_cmd`), `src/driver/mod.rs:105-125` (`gen_snapshot`), `src/driver/mod.rs:166-177` (`rollback`), `src/lib.rs:206-211`
- **What**: ZFS `rollback -r` destroys snapshots newer than the target; the btrfs swap destroys none. After a btrfs rollback to height `H`, every aligned index in `(H, old head]` still exists. `gen_snapshot` returns `Snapshot {} already exists!` for each of them, so the resynced chain takes no backups until it passes the old head. The leftover snapshots belong to the abandoned timeline. `rollback(None)` and a lax rollback then select the newest, which is that stale snapshot, so the next default rollback silently restores the abandoned state. The crate docs describe the newer-snapshot destruction only for ZFS.
- **Why**: Snapshot identity and state transitions: the two drivers give `rollback` different outcomes. Traced from the code; there is no btrfs in the test environment.
- **Fix**: Decide whether parity is intended. If so, destroy the snapshots newer than the target after the swap succeeds, reporting failures. If not, document the btrfs semantics in `rollback` and the README, and make the "already exists" and "latest" paths account for them.

### [MEDIUM] btrfs: a crash between `delete <volume>` and `mv` wedges rollback and snapshot until a manual `mv`
- **Where**: `src/driver/btrfs.rs:48-61` (`rollback_cmd`), `src/driver/mod.rs:166-177` (`rollback`), `src/driver/btrfs.rs:7-26` (`list_snapshots_cmd`); docs: `docs/ai/review-core.md` §3.1 and §4.1, `docs/ai/technical-patterns.md` §2.1
- **What**: The command parses as `(A || B) && C && D && E`. After a crash that lands after `delete <volume>` and before `mv`, the volume is missing and `<volume>.btm-rollback-tmp` holds a complete copy of the target. A retry fails before reaching the swap, because `sorted_snapshots` starts with `btrfs subvolume show <volume>`. If the swap were reached, it would delete that temp, re-snapshot it, and then fail at `delete <volume>`. `gen_snapshot` fails the same way, so a daemon takes no backups until an operator runs `mv <volume>.btm-rollback-tmp <volume>`. No data is lost, because the temp and `<volume>@<idx>` stay intact, but nothing in btm can recover. `review-core.md` §4.1 says a leftover temp must be preferred over a missing live volume; §3.1 and `technical-patterns.md` §2.1 say a stale temp is removed first. The code follows the second and the first is not implemented. The unit test only checks that the snapshot step precedes the live delete.
- **Why**: Crash recovery of a multi-step durable transition. Reproduced with a fake `btrfs` shell harness: from the crash state, the listing fails and `rollback_cmd` ends with `delete <volume>` failing while the temp stays.
- **Fix**: Before listing and swapping, restore the live volume when it is missing and the temp exists (`[ -d V ] || [ ! -d T ] || mv T V`). Group the stale-temp cleanup explicitly (`{ [ ! -d T ] || delete T; } && ...`). Add a command-string or fake-`btrfs` test for the leftover-temp case. Reword `review-core.md` §3.1, §3.3, §4.1 and `technical-patterns.md` §2.1 so they agree.

### [MEDIUM] lib: `snapshot()` flushes the volume before the alignment gate, so skipped indexes still pay for it
- **Where**: `src/lib.rs:147-165` (`snapshot`, `sync_volume`), `src/driver/mod.rs:105-115` (`gen_snapshot`)
- **What**: `sync_volume` runs for every index, before `gen_snapshot` decides the index is not aligned. In ZFS mode that is a `zfs get` shell round-trip plus `syncfs`; in Btrfs mode and the fallbacks it is `syncfs(2)` or the global `sync(2)`. With the default `itv = 10`, nine of ten calls from a per-block hot path flush for nothing. `gen_snapshot` says skipped indexes must not pay for a shell round-trip, and `review-core.md` §4.2 names this pattern.
- **Why**: Performance: the alignment check must precede any shell or flush work. The `External` daemon repeats it for every request.
- **Fix**: Check `idx_aligned` in `snapshot()` before `sync_volume`, or move the flush into `gen_snapshot` after the gate. Keep the `External` and non-Linux behavior.

### [LOW] driver: retention runs before the new snapshot, so up to `cap + 1` snapshots exist after `snapshot()`
- **Where**: `src/driver/mod.rs:105-125` (`gen_snapshot`), `src/driver/mod.rs:216-223` (`fair_to_delete`), `src/lib.rs:69` (`cap` docs)
- **What**: Fair and Fade trim the listing taken before the create, keeping `cap`, and then one more snapshot is created. With 100 snapshots and `cap = 100` the trim removes nothing and the result is 101. With `cap = 1` two snapshots exist after every aligned call. `BtmCfg::cap` is documented as the maximum number of snapshots stored, and `review-core.md` §3.1 says Fair keeps `min(cap, CAP_MAX)`.
- **Why**: Boundary condition: the retained newest window is off by one against the documented bound.
- **Fix**: Trim to `cap - 1` before creating, or document that `cap` is the retained count before the new snapshot. Add a `cap = 1` test.

### [LOW] driver: the snapshot parser accepts non-canonical indexes such as `<volume>@007`
- **Where**: `src/driver/mod.rs:65-71` (`parse_exact_snapshot`)
- **What**: `@007` parses as index 7, but btm only ever creates and destroys `<volume>@7`. A manual `<volume>@007` counts toward retention, makes `gen_snapshot(7)` fail with "already exists" although `<volume>@7` does not exist, and makes `destroy` and `rollback` target a path that is not there. It is also collapsed with a real `@7` by `dedup`. The tests do not cover leading zeros.
- **Why**: Snapshot identity: only `<volume>@<canonical decimal>` should be accepted.
- **Fix**: Require `idx.to_string() == digits`, which rejects leading zeros except for `0`, and add `@007` and `@00` cases.

### [LOW] docs: `technical-patterns.md` says commands run under `sh -c`, but `ruc::cmd::exec` uses `bash -c`
- **Where**: `docs/ai/technical-patterns.md:17`
- **What**: `ruc` 11.0.3 `exec` runs `bash -c`. The btrfs listing command depends on bash `shopt -s nullglob`, which fails on dash, the default `/bin/sh` on Debian-family systems. The doc misstates the shell, so a reviewer or a maintainer swapping the executor would miss that requirement.
- **Why**: Documentation alignment with the executor contract.
- **Fix**: Say `bash -c` in the doc, and note in `driver/btrfs.rs` that the listing needs bash.

---

## Won't Fix

> Rechecked after the nix 0.32 / ruc 11.0.3 bump. The rollback command is unchanged.

### [LOW] driver: two rollbacks of the same volume share one temp name
- **Where**: `src/driver/btrfs.rs` `Btrfs::rollback_cmd` (`<volume>.btm-rollback-tmp`)
- **What**: Overlapping rollback calls can delete each other's temp subvolume.
- **Reason**: The library does not take a volume lock. Callers serialize snapshot and rollback on a volume. A unique temp name would still race with `mv` onto the live path.

---

## Rejected

*None.*

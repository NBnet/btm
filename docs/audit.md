# Audit Findings

> Maintained by `$x-review-record` and `$x-fix` (and `$x-overhaul` through them).
> Entry format and severities: [review methodology](ai/review-core.md#phase-5-reporting).

## Open

### [HIGH] api: the daemon socket is an unauthenticated abstract Unix socket, so any local process can evict backups
- **Where**: `src/api/server/mod.rs:13-21`, `src/api/model.rs` (`SERVER_US_ADDR`), `src/api/client/mod.rs:7-16`
- **What**: `run_daemon` binds an abstract datagram socket, which has no filesystem permissions, and `tools/btm-daemon.service` sets no `User=`, so the daemon runs as root. It performs `cfg.snapshot(idx)` for the `idx` in every datagram without checking who sent it. An unprivileged local process that sends aligned indexes near `u64::MAX` makes those the newest snapshots; after `cap` requests Fair or Fade retention destroys every legitimate snapshot. A process that binds the address before the daemon does can answer `success: true` to `External` callers while no snapshot is made, and the client does not check the reply's sender. Reproduced live across uids on real btrfs: with a root `btm daemon` serving a test volume (`itv = 1, cap = 2, mode = btrfs`) holding snapshots `[1, 2]`, an unprivileged process (uid `1003`) sent `{"idx":18446744073709551615}` and `{"idx":18446744073709551614}`, received `success: true` for both, and evicted both legitimate snapshots, leaving only `[18446744073709551614, 18446744073709551615]`.
- **Why**: Trust boundary: a root daemon that accepts mutating requests from an unauthenticated endpoint. Left `Open` because moving to a pathname socket or enforcing `SO_PASSCRED`/`SCM_CREDENTIALS` changes the wire endpoint/deployment or trust policy and requires a maintainer decision.
- **Fix**: Move to a pathname socket with a restrictive mode or ownership, or check peer credentials (`SO_PASSCRED`/`SCM_CREDENTIALS` or `SO_PEERCRED` on a stream socket) on both sides. Optionally reject an `idx` that is not greater than the newest snapshot (or bound jumps). Document the trust model in `docs/ai/patterns/cli.md`.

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

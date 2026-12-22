# Audit Findings

> Maintained by `$x-review-record` and `$x-fix` (and `$x-overhaul` through them).
> Entry format and severities: [review methodology](ai/review-core.md#phase-5-reporting).

## Open

*None.*

---

## Won't Fix

### [HIGH] api: the daemon socket is an unauthenticated abstract Unix socket, so any local process can evict backups
- **Where**: `src/api/server/mod.rs:13-21`, `src/api/model.rs` (`SERVER_US_ADDR`), `src/api/client/mod.rs:7-16`
- **What**: `run_daemon` binds an unauthenticated abstract Unix datagram socket (`SERVER_US_ADDR`) and executes `cfg.snapshot(idx)` for incoming datagrams without checking sender credentials; an unprivileged local process can also bind the address first or send high aligned indexes to evict backups (reproduced live across uids on btrfs).
- **Reason**: Explicit project scope: `btm` prioritizes simplicity, practicality, and efficiency for normal, non-adversarial usage on a trusted single-purpose host, and intentionally does not defend against malicious local callers or add peer-credential / socket-permission hardening over the zero-config abstract Unix socket.

> Rechecked after the nix 0.32 / ruc 11.0.3 bump. The rollback command is unchanged.

### [LOW] driver: two rollbacks of the same volume share one temp name
- **Where**: `src/driver/btrfs.rs` `Btrfs::rollback_cmd` (`<volume>.btm-rollback-tmp`)
- **What**: Overlapping rollback calls can delete each other's temp subvolume.
- **Reason**: The library does not take a volume lock. Callers serialize snapshot and rollback on a volume. A unique temp name would still race with `mv` onto the live path.

---

## Rejected

*None.*

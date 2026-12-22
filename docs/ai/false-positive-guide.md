# BTM False Positive Guide

Before reporting any finding, check it against this guide.

---

## FP-1: Rust Ownership Already Prevents It

**Pattern**: Reporting memory unsafety in safe Rust.
**Rule**: This crate has no `unsafe`. Only report memory unsafety if a new
`unsafe` block appears, and then require a `SAFETY` comment.

## FP-2: Non-Linux `snapshot()` Succeeds

**Pattern**: Reporting that `snapshot()` returns `Ok(())` on platforms other
than Linux.
**Rule**: That no-op is intentional so callers can leave the call on the hot
path. Rollback, list, and clean are not platform-gated; ZFS and Btrfs
shell out, and `External` returns an error. Report only if `snapshot()`
starts shelling out off Linux, or if ZFS/Btrfs rollback returns `Ok(())`
without running a command.

## FP-3: Retention Cleanup Failure Does Not Abort the Snapshot

**Pattern**: Reporting that a failed `destroy` during `clean_outdated` is
logged and ignored.
**Rule**: A failed trim must not block today's snapshot. Report it only if
the new snapshot is skipped, or if the error is swallowed on an explicit
`clean_snapshots()` / rollback path where the caller asked for deletion.

## FP-4: Fade Degenerates When `cap < STEP_CNT`

**Pattern**: Reporting that Fade retention behaves like a plain cap trim
when `chunk_size` is zero.
**Rule**: `fade_to_delete` documents this. `cap` is also clamped by
`CAP_MAX` (4096). Report only if the degeneration deletes snapshots the
plain cap trim would have kept, or if `itv.pow(STEP_CNT)` can overflow
despite `validate_params`.

## FP-5: External Mode Refuses Rollback, List, and Clean

**Pattern**: Reporting that `External` returns an error for rollback, list,
and clean.
**Rule**: External mode only forwards `snapshot()` to the daemon. The CLI
also rejects `External` as a daemon mode. Report only if a path executes a
local zfs/btrfs command while `mode` is `External`.

## FP-6: Global `sync(2)` Fallback

**Pattern**: Reporting that `sync_volume` falls back to `nix::unistd::sync`.
**Rule**: ZFS falls back when the mountpoint is not absolute or `syncfs`
fails. Btrfs falls back when `syncfs` on the volume path fails.
`External` always uses the global sync. Report only if a successful
scoped `syncfs` is ignored, or if the snapshot proceeds with no flush
attempt on Linux.

## FP-7: Unwrap/Expect on Known-Valid State

**Pattern**: Reporting `unwrap()` as a potential panic.
**Rule**: Check whether the value is guaranteed by prior logic or the code
is a test. Report only with a concrete production input that panics.

## FP-8: Clippy or `deny(warnings)` Would Catch It

**Pattern**: Reporting formatting, unused items, or missing docs.
**Rule**: `make lint` plus `#![deny(warnings)]` and `#![deny(missing_docs)]`
already gate those. Focus on semantic bugs.

## FP-9: "Consider" Without a Concrete Downside

**Pattern**: Advisory suggestions with no trigger and no impact.
**Rule**: Every finding needs a concrete input and a concrete bad outcome
(wrong snapshot destroyed, live volume deleted, shell metacharacter
executed, index skipped or double-created).

## FP-10: Test-Only Code Held to Production Standards

**Pattern**: Reporting unwraps or hardcoded volumes inside `#[cfg(test)]`.
**Rule**: Report a test only when the assertion is wrong or it locks in a
dangerous command string.

## FP-11: Strict Parse Rejects Foreign Snapshots

**Pattern**: Reporting that manual snapshots and sibling subvolumes are
ignored.
**Rule**: Listings accept only `<volume>@<canonical decimal>`. A foreign object
that already occupies that exact path is the same trust boundary as the
zfs driver. Report only if a non-exact name is parsed, cleaned, or rolled
back.

## FP-12: Rollback Is Destructive

**Pattern**: Reporting that `zfs rollback -r` or Btrfs rollback destroys
newer snapshots.
**Rule**: That is the documented contract for both drivers (ZFS via `-r`;
Btrfs via batched `destroy_snapshots` after the swap succeeds). Report only
if btrfs rollback deletes the live subvolume or newer snapshots before the
replacement swap succeeds, or if the selected target is not the one
`rollback_target` specifies.

## FP-13: Adversarial Local Callers / Over-Defensive Hardening

**Pattern**: Reporting that an unprivileged or malicious local process can
talk to the abstract Unix daemon socket, squat `SERVER_US_ADDR`, send
forged/hostile indexes, or abuse `tools/install.sh` arguments.
**Rule**: `btm` is designed to be simple, practical, and efficient under
normal, non-adversarial local usage on a trusted host; defending against
malicious local callers is explicitly out of scope. Report only defects
that break normal, non-malicious operation (such as accidentally invalid
paths, wrong retention/rollback behavior, or crash-recovery bugs).

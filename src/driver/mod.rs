pub mod btrfs;
#[cfg(target_os = "linux")]
pub mod external;
pub mod zfs;

use crate::{BtmCfg, STEP_CNT, SnapAlgo};
use ruc::{cmd::exec, *};

/// Trait abstracting filesystem-specific snapshot commands.
/// ZFS and Btrfs each implement this trait; the shared orchestration
/// logic lives in the generic functions below.
pub(crate) trait SnapDriver {
    /// Whether `rollback_cmd` already destroys snapshots newer than
    /// the rollback target (`true` for `zfs rollback -r`; `false` for
    /// btrfs, where `rollback` destroys them after the swap succeeds).
    const ROLLBACK_DESTROYS_NEWER: bool;

    /// Shell command that lists snapshots of the target volume,
    /// one raw entry per line (parsed by `parse_snapshot_line`)
    fn list_snapshots_cmd(cfg: &BtmCfg) -> String;
    /// Extract the snapshot index from one line of `list_snapshots_cmd`
    /// output; `None` for entries that do not belong to btm
    /// (manual snapshots, other subvolumes, etc.)
    fn parse_snapshot_line(cfg: &BtmCfg, line: &str) -> Option<u64>;
    /// Shell command to create a snapshot at the given index
    fn create_snapshot_cmd(volume: &str, idx: u64) -> String;
    /// Shell command to rollback to the given snapshot index
    fn rollback_cmd(volume: &str, idx: u64) -> String;
    /// Shell command that finishes or undoes a rollback interrupted by a
    /// crash, run before `rollback` lists snapshots. Must be a no-op when
    /// nothing was interrupted. `None` when the driver has no multi-step
    /// rollback.
    fn recover_rollback_cmd(_volume: &str) -> Option<String> {
        None
    }
    /// Shell command to destroy a single snapshot
    fn destroy_cmd(volume: &str, idx: u64) -> String;
    /// Read-only shell command that succeeds iff the volume exists
    /// and is managed by this driver; MUST have no side effects
    fn check_volume_cmd(volume: &str) -> String;

    /// Destroy multiple snapshots, reporting how many deletions failed.
    /// Default implementation destroys one at a time.
    fn destroy_snapshots(volume: &str, indexes: &[u64]) -> Result<()>
    where
        Self: Sized,
    {
        deletion_result(destroy_each::<Self>(volume, indexes), indexes.len())
    }
}

/// Destroy snapshots one command at a time, returning how many
/// deletions failed (each failure is logged).
fn destroy_each<D: SnapDriver>(volume: &str, indexes: &[u64]) -> usize {
    let mut failed = 0usize;
    for idx in indexes {
        if info!(exec(&D::destroy_cmd(volume, *idx))).is_err() {
            failed += 1;
        }
    }
    failed
}

/// Turn a failed-deletion count into the shared error report.
fn deletion_result(failed: usize, total: usize) -> Result<()> {
    if failed == 0 {
        Ok(())
    } else {
        Err(eg!("{} of {} snapshot deletions failed", failed, total))
    }
}

/// Shared strict snapshot parser: accept only `<volume>@<canonical
/// decimal>`, the exact form `create_snapshot_cmd` produces (digits
/// without leading zeros, `0` itself allowed). Anything else (manual
/// snapshots such as `@007`, other volumes — even ones sharing the
/// target's basename) belongs to someone else and yields `None`: only
/// the canonical spelling names a path btm can create, destroy, or
/// roll back to.
pub(crate) fn parse_exact_snapshot(volume: &str, line: &str) -> Option<u64> {
    let idx = line.trim().strip_prefix(volume)?.strip_prefix('@')?;
    if idx.is_empty() || !idx.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = idx.parse().ok()?;
    (n.to_string() == idx).then_some(n)
}

/// Upper bound of snapshots deleted per shell command; keeps command
/// lines far below ARG_MAX even with long volume paths.
const DESTROY_BATCH_LIMIT: usize = 64;

/// Chunked batch deletion: try one command per chunk, fall back to
/// per-item deletion for a failed chunk so one stubborn snapshot
/// cannot block the rest.
pub(crate) fn destroy_batched<D: SnapDriver>(
    volume: &str,
    indexes: &[u64],
    batch_cmd: fn(&str, &[u64]) -> String,
) -> Result<()> {
    let mut failed = 0usize;
    for chunk in indexes.chunks(DESTROY_BATCH_LIMIT) {
        if info!(exec(&batch_cmd(volume, chunk))).is_ok() {
            continue;
        }
        failed += destroy_each::<D>(volume, chunk);
    }
    deletion_result(failed, indexes.len())
}

/// Return `true` if the index is aligned to the snapshot interval.
///
/// The counter is anchored at `u64::MAX` instead of zero so that
/// larger `itv` values keep firing on the same phase regardless of
/// where the index sequence started.
#[inline(always)]
pub(crate) fn idx_aligned(idx: u64, itv: u64) -> bool {
    (u64::MAX - idx).is_multiple_of(itv)
}

pub(crate) fn gen_snapshot<D: SnapDriver>(cfg: &BtmCfg, idx: u64) -> Result<()> {
    // degenerate configs must never reach a shell: itv = 0 would
    // silently skip every index, cap = 0 would destroy every existing
    // snapshot, and an unvalidated volume could smuggle shell syntax
    cfg.validate_params().c(d!())?;

    // cheap arithmetic gate next: skipped indexes must not pay
    // for a shell round-trip
    if !idx_aligned(idx, cfg.itv) {
        return Ok(());
    }

    let snaps = sorted_snapshots::<D>(cfg).c(d!())?;
    if snaps.contains(&idx) {
        return Err(eg!("Snapshot {} already exists!", idx));
    }

    // create first and trim afterwards, so `cap` bounds the stored
    // count including the new snapshot, and a failed create never
    // costs an existing backup (with `cap = 1` the old snapshot is the
    // only one there is)
    let cmd = D::create_snapshot_cmd(&cfg.volume, idx);
    exec(&cmd).c(d!())?;
    clean_outdated::<D>(cfg, &with_new_snapshot(snaps, idx)).c(d!())
}

/// Insert `idx` into a newest-first listing, keeping it newest-first.
fn with_new_snapshot(mut snaps_desc: Vec<u64>, idx: u64) -> Vec<u64> {
    let pos = snaps_desc.partition_point(|s| *s > idx);
    snaps_desc.insert(pos, idx);
    snaps_desc
}

pub(crate) fn sorted_snapshots<D: SnapDriver>(cfg: &BtmCfg) -> Result<Vec<u64>> {
    let cmd = D::list_snapshots_cmd(cfg);
    let output = exec(&cmd).c(d!())?;

    let mut res = output
        .lines()
        .filter_map(|l| D::parse_snapshot_line(cfg, l))
        .collect::<Vec<u64>>();
    res.sort_unstable_by(|a, b| b.cmp(a));
    res.dedup();

    Ok(res)
}

/// Select the snapshot to roll back to.
///
/// - `None` => the latest snapshot
/// - `Some(i)`, exact match => that snapshot
/// - `Some(i)`, no exact match, strict => error
/// - `Some(i)`, no exact match, lax => the newest snapshot older than `i`
pub(crate) fn rollback_target(snaps_asc: &[u64], idx: Option<u64>, strict: bool) -> Result<u64> {
    let last = match snaps_asc.last() {
        Some(l) => *l,
        None => return Err(eg!("no snapshots")),
    };

    let idx = match idx {
        Some(i) => i,
        None => return Ok(last),
    };

    match snaps_asc.binary_search(&idx) {
        Ok(_) => Ok(idx),
        Err(_) if strict => Err(eg!("specified height does not exist")),
        Err(0) => Err(eg!("all snapshots are newer than the requested height")),
        Err(i) => Ok(snaps_asc[i - 1]),
    }
}

/// Return the slice of snapshots strictly newer than `target` from an
/// ascending snapshot list.
fn newer_snapshots(snaps_asc: &[u64], target: u64) -> &[u64] {
    let pos = snaps_asc.partition_point(|&s| s <= target);
    &snaps_asc[pos..]
}

pub(crate) fn rollback<D: SnapDriver>(cfg: &BtmCfg, idx: Option<i128>, strict: bool) -> Result<()> {
    // a rollback killed mid-swap leaves the volume missing, which would
    // fail the listing below: restore it first
    if let Some(cmd) = D::recover_rollback_cmd(&cfg.volume) {
        exec(&cmd).c(d!())?;
    }

    // convert to ASC order for `binary_search`
    let mut snaps = sorted_snapshots::<D>(cfg).c(d!())?;
    snaps.reverse();

    let idx = match idx {
        Some(i) => Some(u64::try_from(i).c(d!("snapshot index must be non-negative"))?),
        None => None,
    };

    let target = rollback_target(&snaps, idx, strict).c(d!())?;
    let cmd = D::rollback_cmd(&cfg.volume, target);
    exec(&cmd).c(d!())?;

    // ZFS `rollback -r` destroys newer snapshots atomically; for drivers
    // whose swap leaves them behind (Btrfs), remove them after the swap
    // succeeds so a re-synced chain does not collide with abandoned
    // snapshots and a subsequent `rollback(None)` targets the live line
    if !D::ROLLBACK_DESTROYS_NEWER {
        let newer = newer_snapshots(&snaps, target);
        if !newer.is_empty() {
            D::destroy_snapshots(&cfg.volume, newer).c(d!())?;
        }
    }

    Ok(())
}

pub(crate) fn check<D: SnapDriver>(volume: &str) -> Result<()> {
    let cmd = D::check_volume_cmd(volume);
    exec(&cmd).c(d!()).map(|_| ())
}

/// Destroy all snapshots except the newest `kept` ones.
pub(crate) fn clean_all<D: SnapDriver>(cfg: &BtmCfg, kept: usize) -> Result<()> {
    let snaps = sorted_snapshots::<D>(cfg).c(d!())?;
    if kept < snaps.len() {
        D::destroy_snapshots(&cfg.volume, &snaps[kept..]).c(d!())?;
    }
    Ok(())
}

#[inline(always)]
fn clean_outdated<D: SnapDriver>(cfg: &BtmCfg, snaps_desc: &[u64]) -> Result<()> {
    // failed deletions are logged but never block the new snapshot:
    // keeping today's backup matters more than trimming yesterday's
    match cfg.algo {
        SnapAlgo::Fair => {
            let to_del = fair_to_delete(snaps_desc, cfg.get_cap() as usize);
            if !to_del.is_empty() {
                info_omit!(D::destroy_snapshots(&cfg.volume, to_del));
            }
        }
        SnapAlgo::Fade => {
            let to_del = fade_to_delete(snaps_desc, cfg.itv, cfg.get_cap() as usize);
            if !to_del.is_empty() {
                info_omit!(D::destroy_snapshots(&cfg.volume, &to_del));
            }
        }
    }
    Ok(())
}

/// Keep the newest `cap` snapshots, return the rest for deletion.
pub(crate) fn fair_to_delete(snaps_desc: &[u64], cap: usize) -> &[u64] {
    if cap < snaps_desc.len() {
        &snaps_desc[cap..]
    } else {
        &[]
    }
}

/// Fade retention: split the newest snapshots into `STEP_CNT` chunks of
/// `cap / STEP_CNT`; chunk `n` only keeps snapshots aligned to
/// `itv^(1 + n)`, so density decreases exponentially with age.
/// Everything beyond `cap` is deleted unconditionally.
///
/// # Example
///
/// - itv = 10
/// - cap = 100
/// - chunk_size = 100 / STEP_CNT = 10
///
/// index coverage = chunk_size * (itv^1 + itv^2 ... itv^STEP_CNT),
/// so 100 snapshots can cover ~10^11 indexes.
///
/// NOTE: callers must have validated `itv.pow(STEP_CNT)` against
/// overflow (see `BtmCfg::validate_params`). When `cap < STEP_CNT`,
/// `chunk_size` is zero and fade degenerates to the plain cap trim.
pub(crate) fn fade_to_delete(snaps_desc: &[u64], itv: u64, cap: usize) -> Vec<u64> {
    let chunk_size = cap / STEP_CNT;
    if 1 + chunk_size > snaps_desc.len() {
        return vec![];
    }

    let mut to_del = vec![];

    // 1. clean up unaligned snapshots in each chunk
    let mut pair: (&[u64], &[u64]) = (&snaps_desc[..0], snaps_desc);
    for denominator in (0..STEP_CNT as u32).map(|n| itv.pow(1 + n)) {
        pair = if chunk_size < pair.1.len() {
            pair.1.split_at(chunk_size)
        } else {
            (pair.1, &[])
        };

        pair.0.iter().for_each(|n| {
            if !idx_aligned(*n, denominator) {
                to_del.push(*n);
            }
        });
    }

    // 2. clean up snapshots whose positions exceed `cap`
    to_del.extend_from_slice(fair_to_delete(snaps_desc, cap));

    to_del
}

#[cfg(test)]
mod tests {
    use super::btrfs::Btrfs;
    use super::zfs::Zfs;
    use super::*;
    use crate::SnapMode;

    fn cfg_with_volume(volume: &str, mode: SnapMode) -> BtmCfg {
        BtmCfg {
            itv: 1,
            cap: 100,
            cap_clean_kept: 0,
            mode,
            algo: SnapAlgo::Fair,
            volume: volume.to_owned(),
        }
    }

    #[test]
    fn idx_alignment() {
        assert!(idx_aligned(u64::MAX, 10));
        assert!(idx_aligned(u64::MAX - 10, 10));
        assert!(!idx_aligned(u64::MAX - 5, 10));
        // itv = 1 accepts every index
        (0..100u64).for_each(|i| assert!(idx_aligned(i, 1)));
    }

    #[test]
    fn rollback_target_selection() {
        let snaps = [10u64, 20, 30];

        // empty set
        assert!(rollback_target(&[], None, false).is_err());

        // None => latest
        assert_eq!(30, rollback_target(&snaps, None, true).unwrap());

        // exact match
        assert_eq!(20, rollback_target(&snaps, Some(20), true).unwrap());

        // lax fallback: newest snapshot older than the request
        assert_eq!(20, rollback_target(&snaps, Some(25), false).unwrap());

        // lax fallback: request newer than everything => latest
        assert_eq!(30, rollback_target(&snaps, Some(99), false).unwrap());

        // strict miss
        assert!(rollback_target(&snaps, Some(25), true).is_err());

        // request older than everything: nothing to fall back to
        assert!(rollback_target(&snaps, Some(5), false).is_err());
    }

    #[test]
    fn rollback_newer_snapshots_selection() {
        let snaps = [1u64, 2, 3, 4, 5];
        assert_eq!([3u64, 4, 5].as_slice(), newer_snapshots(&snaps, 2));
        assert_eq!([2u64, 3, 4, 5].as_slice(), newer_snapshots(&snaps, 1));
        assert!(newer_snapshots(&snaps, 5).is_empty());
        assert!(newer_snapshots(&[], 1).is_empty());
        const {
            assert!(Zfs::ROLLBACK_DESTROYS_NEWER);
            assert!(!Btrfs::ROLLBACK_DESTROYS_NEWER);
        }
    }

    #[test]
    fn fair_selection() {
        let snaps = [50u64, 40, 30, 20, 10];
        assert!(fair_to_delete(&snaps, 5).is_empty());
        assert!(fair_to_delete(&snaps, 9).is_empty());
        assert_eq!([20u64, 10].as_slice(), fair_to_delete(&snaps, 3));
        assert_eq!(snaps.as_slice(), fair_to_delete(&snaps, 0));
    }

    #[test]
    fn retention_counts_the_new_snapshot() {
        // trimming runs on the listing that already contains the new
        // snapshot, so `cap` bounds the stored count after `snapshot()`
        assert_eq!(vec![9u64, 7, 5], with_new_snapshot(vec![7, 5], 9));
        assert_eq!(vec![7u64, 6, 5], with_new_snapshot(vec![7, 5], 6));
        assert_eq!(vec![7u64, 5, 1], with_new_snapshot(vec![7, 5], 1));
        assert_eq!(vec![3u64], with_new_snapshot(vec![], 3));

        // cap = 1: the single old snapshot goes, the new one stays
        let snaps = with_new_snapshot(vec![1], 2);
        assert_eq!([1u64].as_slice(), fair_to_delete(&snaps, 1));

        // a full window of 100 sheds its oldest member, leaving 100
        let old: Vec<u64> = (1..=100u64).rev().collect();
        let snaps = with_new_snapshot(old, 101);
        assert_eq!([1u64].as_slice(), fair_to_delete(&snaps, 100));
    }

    #[test]
    fn fade_selection() {
        // itv = 2, cap = 20 => chunk_size = 2, denominators 2, 4, 8, ...
        // u64::MAX is odd, so "aligned to 2" means odd indexes,
        // "aligned to 4" means idx % 4 == 3, and so on.
        let snaps: Vec<u64> = (0..=21u64).rev().collect();
        let mut to_del = fade_to_delete(&snaps, 2, 20);
        to_del.sort_unstable();
        let expected: Vec<u64> = (0..=20u64).filter(|n| ![15, 19].contains(n)).collect();
        assert_eq!(expected, to_del);

        // below one chunk of snapshots: nothing to clean
        assert!(fade_to_delete(&[5, 4], 2, 20).is_empty());

        // itv = 1 keeps every in-cap snapshot and trims the overflow
        let mut to_del = fade_to_delete(&snaps, 1, 20);
        to_del.sort_unstable();
        assert_eq!(vec![0u64, 1], to_del);
    }

    #[test]
    fn zfs_parse_snapshot_line() {
        let cfg = cfg_with_volume("tank/igp24", SnapMode::Zfs);
        let parse = |l| Zfs::parse_snapshot_line(&cfg, l);

        assert_eq!(Some(449), parse("tank/igp24@449"));
        assert_eq!(Some(0), parse("tank/igp24@0"));

        // manual snapshots must not become phantom numeric entries
        assert_eq!(None, parse("tank/igp24@20260706-predeploy"));
        assert_eq!(None, parse("tank/igp24@backup"));

        // child datasets are not ours
        assert_eq!(None, parse("tank/igp24/child@449"));

        // only the canonical spelling: `@007` is not `create_snapshot_cmd(7)`
        assert_eq!(None, parse("tank/igp24@007"));
        assert_eq!(None, parse("tank/igp24@00"));
        assert_eq!(None, parse("tank/igp24@0449"));

        // no sign prefixes, no overflow, no empty index
        assert_eq!(None, parse("tank/igp24@+449"));
        assert_eq!(None, parse("tank/igp24@99999999999999999999999999"));
        assert_eq!(None, parse("tank/igp24@"));
        assert_eq!(None, parse(""));
    }

    #[test]
    fn btrfs_parse_snapshot_line() {
        let cfg = cfg_with_volume("/btrfs/data", SnapMode::Btrfs);
        let parse = |l| Btrfs::parse_snapshot_line(&cfg, l);

        assert_eq!(Some(123), parse("/btrfs/data@123"));

        // snapshots of OTHER subvolumes must not match, even when
        // they share the target volume's basename
        assert_eq!(None, parse("/btrfs/stuff/data@77"));
        assert_eq!(None, parse("/other/data@123"));
        assert_eq!(None, parse("/btrfs/other@123"));

        // snapshots of child subvolumes are not ours
        assert_eq!(None, parse("/btrfs/data/child@449"));

        // manual snapshots must not become phantom numeric entries
        assert_eq!(None, parse("/btrfs/data@2026-predeploy"));

        // only the canonical spelling: `@007` is not `create_snapshot_cmd(7)`
        assert_eq!(None, parse("/btrfs/data@007"));
        assert_eq!(None, parse("/btrfs/data@00"));
        assert_eq!(Some(0), parse("/btrfs/data@0"));
        assert_eq!(Some(u64::MAX), parse("/btrfs/data@18446744073709551615"));

        // no sign prefixes, no overflow, no empty index
        assert_eq!(None, parse("/btrfs/data@+449"));
        assert_eq!(None, parse("/btrfs/data@99999999999999999999999999"));
        assert_eq!(None, parse("/btrfs/data@"));
        assert_eq!(None, parse("garbage"));
        assert_eq!(None, parse(""));
    }

    #[test]
    fn command_strings() {
        let cfg = cfg_with_volume("tank/data", SnapMode::Zfs);
        assert_eq!(
            "zfs list -H -t snapshot -d 1 -o name tank/data",
            Zfs::list_snapshots_cmd(&cfg)
        );
        assert_eq!(
            "zfs snapshot tank/data@7",
            Zfs::create_snapshot_cmd("tank/data", 7)
        );
        assert_eq!(
            "zfs rollback -r tank/data@7",
            Zfs::rollback_cmd("tank/data", 7)
        );
        assert_eq!("zfs destroy tank/data@7", Zfs::destroy_cmd("tank/data", 7));
        // the volume check must be read-only: no `create` fallback
        assert!(!Zfs::check_volume_cmd("tank/data").contains("create"));
        // batch destroy folds every index into one command
        assert_eq!(
            "zfs destroy tank/data@3,2,1",
            super::zfs::batch_destroy_cmd("tank/data", &[3, 2, 1])
        );
        assert_eq!(
            "btrfs subvolume delete /d/v@3 /d/v@2",
            super::btrfs::batch_destroy_cmd("/d/v", &[3, 2])
        );

        let cfg = cfg_with_volume("/btrfs/data", SnapMode::Btrfs);
        assert_eq!(
            "btrfs subvolume show /btrfs/data >/dev/null \
             && shopt -s nullglob \
             && for s in /btrfs/data@*; do printf '%s\\n' \"$s\"; done",
            Btrfs::list_snapshots_cmd(&cfg)
        );
        assert!(!Btrfs::check_volume_cmd("/btrfs/data").contains("create"));

        // listing must address the volume itself, never a derived
        // parent path: a volume that IS the mountpoint used to probe
        // "/", which may not be btrfs at all
        let cfg = cfg_with_volume("/btrfs", SnapMode::Btrfs);
        let cmd = Btrfs::list_snapshots_cmd(&cfg);
        assert!(cmd.contains("btrfs subvolume show /btrfs "));
        assert!(cmd.contains("/btrfs@*"));
        assert!(!cmd.contains("list"));

        // a bare relative volume name works unchanged (glob relative
        // to the CWD), with no parent derivation involved
        let cfg = cfg_with_volume("data", SnapMode::Btrfs);
        let cmd = Btrfs::list_snapshots_cmd(&cfg);
        assert!(cmd.contains("btrfs subvolume show data "));
        assert!(cmd.contains("data@*"));
    }

    #[test]
    fn degenerate_cfg_rejected_before_exec() {
        // these must all fail during validation, BEFORE any shell
        // command runs, so the test is safe on every platform

        // itv = 0 would silently skip every snapshot forever
        let mut cfg = cfg_with_volume("tank/data", SnapMode::Zfs);
        cfg.itv = 0;
        assert!(gen_snapshot::<Zfs>(&cfg, 42).is_err());

        // cap = 0 would mass-delete all existing snapshots
        let mut cfg = cfg_with_volume("tank/data", SnapMode::Zfs);
        cfg.cap = 0;
        assert!(gen_snapshot::<Zfs>(&cfg, 42).is_err());

        // a struct-literal config with a hostile volume must be
        // stopped even though BtmCfg::new was bypassed
        let cfg = cfg_with_volume("tank/data; rm -rf /", SnapMode::Zfs);
        assert!(gen_snapshot::<Zfs>(&cfg, 42).is_err());
        let cfg = cfg_with_volume("-o exec=evil", SnapMode::Btrfs);
        assert!(gen_snapshot::<Btrfs>(&cfg, 42).is_err());
    }

    #[test]
    fn btrfs_rollback_never_deletes_live_volume_first() {
        // the replacement snapshot must be secured (snapshot -> tmp)
        // BEFORE the live subvolume is deleted, and every step must be
        // chained with && so a missing source aborts the whole swap
        let cmd = Btrfs::rollback_cmd("/btrfs/data", 7);
        let create = cmd.find("btrfs subvolume snapshot /btrfs/data@7").unwrap();
        let delete_live = cmd.find("btrfs subvolume delete /btrfs/data ").unwrap();
        assert!(create < delete_live);
        assert!(!cmd.contains("2>/dev/null"));
        assert!(!cmd.contains(';'));
    }

    #[test]
    fn btrfs_rollback_recovers_a_leftover_temp() {
        // after a crash between `delete <volume>` and `mv`, the temp is
        // the only copy: it must be moved into place before listing,
        // and only when the live volume is missing
        let cmd = Btrfs::recover_rollback_cmd("/btrfs/data").unwrap();
        assert_eq!(
            "[ -d /btrfs/data ] || [ ! -d /btrfs/data.btm-rollback-tmp ] \
             || mv /btrfs/data.btm-rollback-tmp /btrfs/data",
            cmd
        );
        assert!(!cmd.contains("delete"));
        // the stale-temp cleanup of the swap itself is grouped explicitly
        let swap = Btrfs::rollback_cmd("/btrfs/data", 7);
        assert!(swap.starts_with(
            "( [ ! -d /btrfs/data.btm-rollback-tmp ] \
             || btrfs subvolume delete /btrfs/data.btm-rollback-tmp ) &&"
        ));
        // ZFS rollback is a single command: nothing to recover
        assert!(Zfs::recover_rollback_cmd("tank/data").is_none());
    }

    #[test]
    fn fade_degenerates_below_step_cnt() {
        // cap < STEP_CNT => chunk_size = 0 => fade cannot thin chunks
        // and degenerates to the plain cap trim
        let snaps: Vec<u64> = (0..10u64).rev().collect();
        let mut to_del = fade_to_delete(&snaps, 2, 4);
        to_del.sort_unstable();
        assert_eq!(vec![0u64, 1, 2, 3, 4, 5], to_del);
    }
}

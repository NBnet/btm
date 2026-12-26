//!
//! Logic of `btm daemon ...`
//!

use crate::{
    BtmCfg, SnapMode,
    api::model::{Req, Resp, SERVER_US_ADDR},
};
use ruc::{uau::UauSock, *};

/// Run `btm daemon ...` server
pub fn run_daemon(cfg: BtmCfg) -> Result<()> {
    if matches!(cfg.mode, SnapMode::External) {
        return Err(eg!("`External` mode is not allowed in `run_daemon`"));
    }
    cfg.validate_params().c(d!())?;

    let s = UauSock::new(SERVER_US_ADDR, None).c(d!())?;
    loop {
        // errors are logged but never kill the daemon loop: a corrupt
        // datagram or a vanished client must not stop future snapshots
        if let Ok((msg, peer)) = info!(s.recv_buf::<128>())
            && let Ok(r) = info!(serde_json::from_slice::<Req>(&msg))
        {
            let success = info!(cfg.snapshot(r.idx())).is_ok();
            info_omit!(s.send(&Resp::new(r.idx(), success).to_bytes(), &peer));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SnapAlgo;

    #[test]
    fn rejects_external_and_invalid_cfg_before_binding() {
        let external = BtmCfg {
            itv: 1,
            cap: 10,
            cap_clean_kept: 0,
            mode: SnapMode::External,
            algo: SnapAlgo::Fair,
            volume: "/btrfs/data".to_owned(),
        };
        assert!(run_daemon(external).is_err());

        let zero_itv = BtmCfg {
            itv: 0,
            cap: 10,
            cap_clean_kept: 0,
            mode: SnapMode::Btrfs,
            algo: SnapAlgo::Fair,
            volume: "/btrfs/data".to_owned(),
        };
        assert!(run_daemon(zero_itv).is_err());

        let trailing_slash = BtmCfg {
            itv: 1,
            cap: 10,
            cap_clean_kept: 0,
            mode: SnapMode::Btrfs,
            algo: SnapAlgo::Fair,
            volume: "/btrfs/data/".to_owned(),
        };
        assert!(run_daemon(trailing_slash).is_err());
    }
}

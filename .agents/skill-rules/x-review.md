# Review btm

Map the diff to the affected operations in the [review guide](../../docs/ai/review-core.md).
Use the matching [subsystem checks](../../docs/ai/patterns/) and
[technical patterns](../../docs/ai/technical-patterns.md) to trace candidates,
then verify their triggers against the [false-positive guide](../../docs/ai/false-positive-guide.md).

Trace changed command builders through every destructive caller. Verify
exact snapshot identity, validation before execution, copy-before-delete
on btrfs rollback, and the retained newest window under Fair and Fade.
For platform changes distinguish Linux, non-Linux and the External driver.

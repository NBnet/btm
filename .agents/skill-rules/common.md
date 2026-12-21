# btm validation and commits

For a review, a repair, or validation before a commit, apply the
[repository review checks](x-review.md) to the affected paths.

## Repair and commit validation

For Rust changes run `make fmt` and `make lint`. For command construction,
retention or validation changes also run `make test`, which exercises the
pure logic and command text without a live snapshot volume.
The [project commands](../../Makefile) define the targets.
Run formatters on an isolated candidate when they could rewrite unrelated files.

Use the repository's commit style and omit co-author trailers.
Apply the [patch version rule](x-commit.md) during standalone `$x-commit`
finalization (or once at the end of a composing `$x-overhaul`).

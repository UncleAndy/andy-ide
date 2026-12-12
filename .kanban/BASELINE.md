# Test baseline

Measured once, on the base commit, in a cache of its own (`CARGO_TARGET_DIR=/home/hermes/.cache/main-check-target`),
on an otherwise idle machine. Every gate compares its own counts with this file: a count that dropped means
tests stopped running, and the green pile proves nothing.

- base commit: `6a6b54b` (`main`, workspace version 0.2.1)
- command: `nix develop --command cargo test --workspace --offline --no-fail-fast`
- exit code: 0
- totals: 41 suites, **1001 passed, 0 failed, 1 ignored**
- `-p andy-ide --bin andy-ide`: 688 passed, 0 failed, 1 ignored, finished in 15.04 s
- the ignored test is pre-existing (`notify::try_the_desk`), not skipped by a gate

## Reference points

- release branch `andy-ide/t_be1d4baa-…` at `18e279a` (0.3.0): `-p andy-ide --bin andy-ide` 706 passed,
  0 failed, 1 ignored, 10.53 s — 18 tests more than the baseline, which is the cycle's own coverage.
- a suite that finishes in a couple of seconds while claiming the `real_*` tests passed is a skip, not a
  run: those tests boot a real rust-analyzer. Compare the counts, not the colour.

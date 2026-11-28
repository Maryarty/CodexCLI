# oracle-0172: the oracle shards carried to the oracle 0.172

Run from the repository root. The re-pin of `codex-rs/tui` (the oracle) from rust-v0.170.0 to rust-v0.172.0
(`docs/rtwk-port/ORACLE_REF`, the whole of `codex-rs` outside `codex-rs/tui-rtwk` equal to the tag's tree);
the port is not carried (no feature work): what the oracle added or changed enters as pending, with its cause.

- `python3 -I tools/rtwk-port/oracle-0172/sync.py [--check]`: the shard files (`tests/oracle/*.rs`) in step with the
  oracle in `../tui`: moved tests get their file and line, the four renames (RENAMES) keep their tests, every new
  test of the scope is a `kit::pending` stub with its cause (CAUSES, by oracle file), the section headers and
  `docs/rtwk-port/test-shards.md` are rewritten. A second run changes nothing. It needs `git` (the 0.170 oracle is
  read with `git archive` of `OLD_REF`) and `tests/oracle/tools/shards.py` (stable assignment: the manifests).
- `python3 -I tools/rtwk-port/oracle-0172/pend.py JUNIT [--apply]`: the reds of an oracle run (`--profile oracle`
  junit) that the oracle's own changes explain (test body, snapshot, renamed file) become `kit::pending` at the
  top of the test; a red nothing explains is listed as UNEXPLAINED and left alone.

# D03 partial-write and delayed-fill experiment

This host-only test exercises the existing D03 Rust candidate with a two-byte write for which the lower storage applies one byte, then reports an error and zero transferred bytes. It checks whether a fill sampled before that write can later be published. Both cases use the same schedule and the D07 oracle records only operations actually accepted by the candidate.

Run from the workspace root:

```text
cargo test --locked --offline -p cache-model --lib bridge94:: -- --nocapture --test-threads=1
```

Lines beginning with `ISSUE94_JSON ` contain the evidence. With no fault, seven child I/Os complete and the origin read and new cache hit return two known bytes, `42 00`. With `LateToken`, D07 detects the stale publication at S6 after three completions; later operations never run. The independent retention guard also has to pass.

The D03 public API supplies status, count, knownness and bytes for caller reads. The test checks those values separately from D07's full-cell commit, which requires additional provenance. Lower routing is inferred from the pinned FakeMedia implementation and successful API calls. This diagnostic does not qualify a Windows storage stack or replace the F08/F09 gates.

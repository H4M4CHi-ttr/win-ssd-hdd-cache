# Portable host development

This checkout contains pure Rust host models, codecs and offline tools. It does not contain a qualified Windows cache driver. Never attach personal disks to test a planned driver; raw-device, installation, Verifier, signing and hardware-fault work require the separate gates and owner-authorized lab.

## Local commands

Install a standard Rust development environment for your OS; Windows builds need the ordinary MSVC linker/build prerequisites, not a WDK or administrator-run tests. The workflow-policy regressions also execute a tiny fixed Bash/grep check (Git Bash on Windows; no WSL required). On Windows they select `%ProgramFiles%/Git/bin/bash.exe` explicitly, never a PATH lookup that could select the WSL launcher. Set `WIN_CACHE_TEST_BASH` to an absolute Git Bash executable path for a nonstandard installation. On Unix, `bash`, `grep` and `cat` must be on PATH. The repository pins Rust **1.99.1**, edition 2024, rustfmt and clippy. Use Cargo.lock; do not update dependencies merely to get a green result.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo xtask check-planning
```

With dependencies already fetched, the first three accept `--offline` as appropriate. Unit/integration tests exercise in-memory data and temporary ordinary files only. Some targets have no unit tests of their own: require a nonzero total of applicable integration/unit tests, not a misleading zero-test success. Actual platform-specific test counts can differ. Offline command examples are under [status](../examples/status/README.md) and [benchmarks](../examples/benchmarks/README.md).

The [F06 replay guide](evidence/F06.md) documents the independent-history host model:

```sh
cargo run --locked -p cache-model --example replay -- --trace tests/fixtures/replay/origin-read.json
```

It accepts only an explicit bounded ordinary file and outputs payload-free evidence. Exit0 means the trace passed observed checks; exit2 is inconclusive, exit3 is a detected model failure and exit1 is input/usage/IO failure. `--fault early_ack` on `tests/fixtures/replay/early-ack.json` is deliberately exit3, not a passing candidate. `--bin cache-replay` is the same CLI used by process tests. Reports currently carry null provenance and cannot be used as release-gate proof. No device or Windows APIs are involved.

## Offline capture projection audit

[P01 evidence](evidence/P01.md) and the [capture contract](contracts/capture-envelope-v1.md) describe a separate post-collection checker:

```sh
cargo run --locked -p cache-cli --bin cache-capture-audit -- --input tests/fixtures/capture-audit/complete-synthetic.json
```

Only an explicit ordinary file is read (1 MiB/4,096-record bounds). Exit0 means **internally complete supplied records**, not truthful capture, authorization, mutation coverage or D01 PASS; all verification flags remain false. Exit4 is incomplete evidence with JSON reasons, exit2 is usage/format/value/UTF-8/limit failure and exit3 is ordinary-file I/O failure. Errors are fixed codes, not source text. Do not run elevated. This P01 CLI has no kernel collector or live device source, and the existing `cargo run -p cache-cli -- status ...` default remains unchanged. The separate [P04 observer/collector source](../experiments/stack-trace/probe/README.md) passed its November build milestone. The [December observations](evidence/P04.md#dec-versions) used separately authorized, target-bound builds in a disposable Windows guest. Running these host commands does not install or load a driver.

[P03's explicit version2](contracts/capture-envelope-v2.md) additionally retains
an observed completion whose numeric Information is unknown. The key is required
but can be null; completion status must still be a nonnull u32 decimal string.
Run the literal fixture below to get exit4 and `UNKNOWN_INFORMATION`, with a
correctly paired request rather than an invented zero or a lost completion:

```sh
cargo run --locked -p cache-cli --bin cache-capture-audit -- --input tests/fixtures/capture-audit-v2/unknown-read.json
```

Version1 validation and golden bytes remain unchanged. The v2 report retains
version2, original counters/order and all four false flags. This is still an
offline supplied-evidence check, not a producer/collector or quiescence proof;
see [P03 implementation evidence](evidence/P03.md) for actual acceptance status.

## Host CI policy

The [workflow](../.github/workflows/host-tests.yml) is intentionally written in the JSON subset of YAML. Its [closed policy](../xtask/src/workflow.rs) rejects any unreviewed key, command, action, event, runner or condition. [Mutation tests](../xtask/tests/workflow_policy.rs) validate the real file and reject duplicate JSON keys, privilege/trigger/credential expansion, missing OS/checks, masked failures, altered commands and zero-test guard removal. This is not a general-purpose YAML validator.

- Only `push` to main and ordinary `pull_request`; no `pull_request_target`, `workflow_run`, reusable or manual workflow.
- GitHub-hosted `ubuntu-24.04` and `windows-2025`, x64; no self-hosted runner, container or service. Windows Server host tests do **not** qualify the Windows 11 driver target. Image contents evolve even with named runner labels.
- Workflow token permissions are only `contents: read`. Checkout uses the automatically supplied job token with `persist-credentials: false`; no configured repository/org/environment secrets, PAT, SSH or signing material are injected. “No secrets” does not mean checkout is unauthenticated.
- Only `actions/checkout`, pinned to canonical **v7.0.1** commit [3d3c42e5aac5ba805825da76410c181273ba90b1](https://github.com/actions/checkout/commit/3d3c42e5aac5ba805825da76410c181273ba90b1). On 2026-11-02 the canonical GitHub tag and action definition were checked: Node 24, ordinary hosted-runner checkout. No third-party Rust setup action is needed.
- Exact `rustup toolchain install 1.99.1 ... --no-self-update`, bounded 20-minute jobs, no `continue-on-error`. Both OS entries run fmt, clippy, actual tests and planning validation.
- A Bash `set -euo pipefail` discovery step checks test presence, but discovery alone can include ignored tests. The actual `cargo test --locked` execution is therefore also recorded via `tee` under `pipefail` and must contain an anchored successful harness result with at least one **passed** test. Zero/all-ignored execution is refused; a failing Cargo command cannot be masked by `tee`. Grep reads complete input, and behavioral shell fixtures test zero, ignored, positive and failed cases. `.gitattributes` keeps checked-in text fixtures LF on either platform.

The policy is an audit aid, not a security sandbox. It does not prove arbitrary Rust source, build scripts, procedural macros, dependencies or runner images harmless. Changing the policy and workflow together still requires independent review. There is no signing/release/deployment pipeline; do not widen this PR job to add one. Update the verified action SHA and the pinned recipe together under a reviewed dependency change.

Check [F10 evidence](evidence/F10.md) and the linked Actions run for actual execution. A workflow file or local Linux success is not Windows evidence.

## D01 user-mode checks in the separate P04 workflow

The existing [P04 job](../.github/workflows/probe-build-proof.yml) verifies the pinned kit before [running the D01 fixtures](../experiments/stack-trace/probe/tools/d01-host.mjs). Its text receipt `d01-host-receipts.txt` records the host sources and selected includes, the six expected veto messages, hold-v2 cases 0 through 32 in fresh processes and all 13 SDK results. It also checks the issuer and view fixtures, the [synthetic topology check](../experiments/d01-direct-open/topology-test.cpp), all three [extension roles](../experiments/d01-ntfs-veto/README.md#registered-extend) with substituted callbacks, the seven fixed [WDK request envelopes](../experiments/stack-trace/host/dsm_owner.txt) and the [range projection](../experiments/stack-trace/host/test_dsm_range.c). Only the portable replay uses the retained [sender history](../experiments/d01-ntfs-veto/source_owner.txt) in CI. The live pipe control is opt-in. Process failures, timeouts, missing or reordered output and an incomplete final receipt fail the job. Only the existing text/JSON evidence paths are uploaded.

Three additional Windows steps exercise [paired image receipts](../experiments/d01-ntfs-veto/test-image.ps1), the [inventory predicates](../experiments/stack-trace/tools/test-pair-inventory.ps1) on synthetic inputs and [the test build of the issuer](../experiments/d01-ntfs-veto/check_extend_window.py) with the live transport excluded. Require a unique matching load for both test names in the synthetic XML, all three inventory receipts and the exact issuer receipt. The Linux job includes the pair, media and offline bundle suites. No workflow executes the guest program or queries a device. The independently compiled WDK-only range object, private ETL reader, extension driver binaries and the real local pipe race remain local checks.

The host runner can be tested separately in a non-elevated x64 MSVC developer environment with an already verified kit, English compiler diagnostics and Node.js. Use `node experiments/stack-trace/probe/tools/d01-host.mjs --kit <absolute-kit-root>`. The root contains `Include/10.0.26100.0/{km,shared,um,ucrt}`. The runner does not fetch packages. It compiles named user-mode fixtures into a fresh temporary directory. It never runs a native driver or the guest workload. The guarded P04 build entry remains exclusive to its Windows Actions runner.

Use `node --test --test-reporter=tap experiments/stack-trace/probe/tools/test-build-contract.mjs` on either host OS for the receipt rejection checks. The ordinary Cargo host workflow already covers the D01 regression tests registered with Cargo. None of these jobs qualifies a live capture or selects a product driver.

For the optimized D01 replay on both P04 hosts, use `cargo test --release --locked -p cache-model --test replay_contract`. Pass the unfiltered test output to `node experiments/stack-trace/probe/tools/result-proof.mjs d01 <log>`. This single-target check requires the named admission, ownership, ordering and DSM decisions as well as a complete passing Rust summary. It does not prove byte identity. When replaying archived sources with preserved timestamps, use a fresh Cargo target directory for each revision and verify the source manifest separately. During local verification a reused release directory produced an older passing suite without the new admission and two-pair cases.

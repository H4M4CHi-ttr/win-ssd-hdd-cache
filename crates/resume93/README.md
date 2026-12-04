# Resume decisions for synthetic host/guest trials

The `resume93` library evaluates a plan, approvals and a bounded ledger. It returns a proposed next step with its evidence. It has no VM executor, notification sender, durable lock or reservation writer. The JSON consumer reads a single UTF-8 document of at most 512 KiB from standard input. Its output is a decision, never authority to execute it.

Run the tests or inspect the prepared fixture from the workspace root (PowerShell):

```powershell
cargo test --locked --offline -p resume93
Get-Content -Raw -LiteralPath crates/resume93/fixtures/a02-prepared.json |
    cargo run --quiet --locked --offline -p resume93 --bin resume93-check
```

`progress` can propose work. `track` follows an operation that may already have run. `wait_for_human` identifies an outstanding human step; `question_needed` states whether a new notice is appropriate. `hold` means the available evidence is insufficient, and `closed` requires the recovery observations. The CLI exits with code 2 for a hold or invalid transport input. Consumers must inspect the JSON decision before acting.

The supplied identities, approval statements and independently confirmed checkpoint are synthetic inputs. An actual adapter would have to authenticate them and atomically reserve any external action. A shared read or manual-action grant with ambiguous per-item consumption yields `ApprovalScopeUnsupported`. Replaying an input does not consume a grant or send a notice.

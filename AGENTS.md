# Agent instructions

Read README.md, docs/README.md, docs/agent-routing.md, and the assigned issue before changing code.

## Non-negotiable
- Primary implementation: Rust. Future Windows GUI: unprivileged Rust client using egui and eframe (ADR-020). Use C/WDK or another SDK only at justified Windows/OCF boundaries with an ADR.
- Portable host implementation has started. Do not claim a production driver, verified Windows support, or completed hardware tests.
- HDD remains the only authoritative copy. Initial product is clean read cache / Write-Invalidate, not write-back. No persistent cache reuse.
- Follow INV-01 through INV-12 in the design. A read cache can still corrupt the origin indirectly by returning stale filesystem metadata.
- Never change a failing test's expected data just to match the implementation.
- No raw-disk write, formatting, driver installation, boot-setting change, Verifier, hardware fault injection, certificate purchase or public release without separate explicit lab/owner authorization.
- Do not disable Secure Boot/HVCI as the normal product path.
- Pure host crates forbid unsafe. Kernel/FFI unsafe requires a documented ownership/IRQL/aliasing contract and independent review.
- Pin/Arc/Drop do not prove DMA or device I/O completion.
- Do not implement blocked or decision-pending issues until the required contracts and evidence exist.
- Agent labels are minimum difficulty, not a prohibition on a more capable model completing a task. Review must remain independent.
- Backlog schema v2 separates owner-required work from actual approval. Evidence URLs do not themselves grant authority: inspect the owner's identity, exact scope and conditions. Never mark an existing pending owner decision approved by inference.
- Follow issue ownership/review labels. Escalate undefined safety semantics; do not improvise them.
- Preserve unrelated work. Never force-push or remove user labels automatically.

## Optional local source navigation
- If `.codex/tools/code-intel/bin` exists in this checkout, prepend it to the current PowerShell process only with `$env:Path = (Resolve-Path .\.codex\tools\code-intel\bin).Path + ';' + $env:Path`. Do not require these tools for builds or CI.
- Start with `ast-grep outline <file-or-directory>` for structure and `ast-grep run` for syntax patterns. Inspect the relevant source lines before editing.
- Use the local CodeGraph MCP or `codegraph callers <symbol>` to find candidate callers and dependencies. Check `codegraph status` and run `codegraph sync` if stale. Keep the index local to each checkout.
- Confirm WDK macros, FFI, function-pointer registrations and indirect calls in source and relevant tests or traces. For example, a graph edge to `probe/host/ddi_fake.c` describes a host stub. Missing edges do not prove a path is absent. Never infer safety or gate acceptance from a graph.

## Work unit and validation
- One bounded issue per PR; record dependencies and exact commands/results.
- Red test -> minimal implementation -> passing test -> independent review.
- Cargo workspace/shared manifests are integration points: avoid concurrent conflicting edits.
- No network, Windows API, privileged operations or real device access in the pure model/test tools.
- Keep host model, candidate engine and actual Windows qualification evidence distinct.
- Before merging, update docs/contracts and affected issues when a reviewed contract changes.
- No build/test command is considered successful when it was not run or when it ran zero applicable tests.

## Policy decisions
License, repository visibility, signing identity/costs and human release approval belong to the owner. See GOV01/D08. Do not silently choose them on the owner's behalf.


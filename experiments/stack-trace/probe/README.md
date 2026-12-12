# P04 capture-only candidate

This is experimental observer/collector **source**, not an SSD cache, installer,
or permission to attach a filter. No cache hits, fills, SSD writes or originated
storage requests are implemented here. The existing HDD is not modified by a
test. Local host-memory checks exist; consult the
[evidence](../../../docs/evidence/P04.md) for actual independent review and hosted
build status, rather than inferring success from the presence of these files.

The primary implementation remains Rust. The complete but narrowly scoped C17
WDK observer is the justified exception in
[ADR018](../../../docs/adr/0018-capture-probe-language-boundary.md).
Its [contract](../../../docs/contracts/upper-candidate-probe-v1.md) is normative.

## Boundaries

| Component | Responsibility | Not established by this component |
|---|---|---|
| `common/wire.c`, `common/recorder.c` | Fixed little-endian frames;64 contexts/256 records; checked loss counters | Windows callback lifetime or capture coverage |
| `wdk/driver.c` | Exact-target optional attachment, bounded scalar observations, remove holds, PnP/power and FileObject-bound control | Safe deployment, correct real stack position, actual Windows runtime |
| `host/` | Same driver TU with isolated fake DDIs, guard pages and deterministic thread barriers | Real IRQL, PnP sequencing, hardware or HVCI qualification |
| Rust `cache-probe-core` | Strict archives, retained-history checks and conservative P03 v2 projection | Authenticity, authority, target address space, complete I/O coverage |
| Rust `cache-probe-collector` | Bounded offline CLI; compile-time and command-line gated fixed-endpoint transport | Permission to run live capture |
| `tools/build.ps1` | Hosted-only source/hash/include verification and never-loaded WDK link | Installation, registration, attachment or loading |

An unknown Information value is not zero. Missing replies are not fabricated
producer drops. Archive terminal receipt is not capture qualification; every
projection keeps unverified provenance and boundaries explicit. A valid emitted
report/projection returns exit4, not an operating-success endorsement.

## Safe host verification

From the repository root, with the pinned ordinary Rust toolchain, Node and a C17
compiler (GCC on Linux; VS amd64 developer shell for the Windows host harness):

```sh
cargo test -p cache-probe-core -p cache-probe-collector --locked
cargo test -p cache-probe-core -p cache-probe-collector --release --locked
node experiments/stack-trace/probe/tools/test-host.mjs --suite all
node --test experiments/stack-trace/probe/tools/test-build-contract.mjs
node experiments/rust-wdk/tools/test-pe.mjs
```

These commands use memory, fixed synthetic files and fake transports. They do
not open the observer control device. The Linux feature-enabled collector build
does not compile the Windows FFI module and must not be cited as Windows proof.

The [P04 workflow](../../../.github/workflows/probe-build-proof.yml) runs ordinary
hosted Linux and Windows jobs with read-only repository permissions. On Windows,
it tests the fake-DDI source, compiles/links the explicitly enabled Win32 collector
without invoking it, verifies the pinned Microsoft package hashes/signatures,
and builds the actual four kernel TUs without fake headers. The image stays in
the disposable runner; only text/JSON evidence is uploaded. No INF, catalog,
registration, boot-setting change, signing or loading step is provided.

## Before real Windows work

Use the [read-only inventory handoff](../../../docs/handoff/2026-11-03-windows-next-step.md)
on a specifically designated environment first. Device identity, effective ACL,
special-use exclusions, attachment position, approved workload and recovery must
be established separately. The selector and live command-line switch are guards,
not authorization. The deliberate nonzero-InPath usage veto is not blanket I/O
transparency; it does not make attachment to an existing special-use path safe.

The product driver, cache-engine integration, service, management UI, signing,
installation, performance and runtime qualification remain separate work. No
D01/D04/D10/F08/F09/G1 or owner approval follows from a successful source build.

### Check whether a disk model can be singled out

Before designing a device-specific Models entry, check whether Windows reports a hardware ID for the proposed disk that matches only that disk in the current PnP inventory. Run this on the designated lab Windows computer, with Python 3.9 or later and an ordinary user token. PnPUtil must support `/enum-devices /deviceids /format xml` and `/deviceid`. From the repository root:

```powershell
python -B experiments/stack-trace/probe/tools/disk_model_scope.py --survey
$verifiedDiskInstanceId | python -B experiments/stack-trace/probe/tools/disk_model_scope.py --target-stdin
```

The first command prints counts for the connected disks. For the second, supply the exact instance ID already privately bound to the lab specimen, its volume and its use. Pass exactly one line via a private pipe. The target instance ID stays out of command arguments. Candidate hardware IDs are passed to the local PnPUtil process and may appear in local process auditing. Do not share raw logs. The tool selects no physical disk by model, disk number or drive letter.

For each examined disk, the check compares literal enumerator-qualified hardware IDs with **both** ID arrays of every other registered disk, including disconnected entries. For a remaining candidate it asks Windows for matching devices across classes. A witness requires just the intended instance in that response and matching disk inventories at the beginning and end. Only aggregate counts are printed. In target mode, `with_singleton_hardware_id: 1` supports considering one model for further design. A zero count means the check found no witness among the IDs it considered. Exit 2 or `inconclusive` supplies no decision. Exit 0 only reports a completed observation.

A repeated model, replug or a later install can change applicability. Two equal snapshots do not lock PnP or other installers. This check supplies no NTFS, HDD, boot-use, INF applicability, attachment-order or runtime evidence. Select and bind the intended data disk independently before using the result. Keep any existing NO-GO intact. There is no filter, package staging or restart operation in this tool. [Microsoft's Models matching rules](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/inf-models-section) and [PnPUtil syntax](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax#enum-devices).

## Synthetic fixed-selector build

The lab build defines `P04_LAB_FIXED_SELECTOR` and links one extra data object.
The fixed source names a fictional device instance. Its single read-only PE
section, `.p04id`, contains two little-endian 32-bit fields (REG_SZ type and byte
count including the terminator), then 512 UTF-16 code units. `AddDevice`
validates the record and passes its text in place to `RtlEqualUnicodeString`.
The default build continues to use the service's existing registry selector.

On an existing Windows x64 MSVC developer host, from this directory:

```text
node --test tools/test-read-fixed-selector.mjs
node tools/test-fixed-host.mjs
```

The independent reader checks the linked image layout, section permissions,
expected fixture ID, bounds, length and terminator. The host comparison spy
checks the actual pointer against image base + the independently extracted
payload RVA. Linking an alternate data object changes the accepted synthetic
PDO from A to B with the same executable code bytes. Malformed data controls
must produce zero attachments and zero control devices.

The Windows build-only job also checks the fixed native SYS and records its
hash and reference evidence. SYS images are kept inside the ephemeral job.
This experiment has no real device ID input. Real-device model matching,
catalog membership, signing, registration, attachment order and recovery
require separate evidence.

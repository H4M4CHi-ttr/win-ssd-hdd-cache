# D01 NTFS pre-operation veto experiment

**Isolated test guest only.** The [first run](../../docs/evidence/P04.md#dec-veto-first) reached a verified load and stopped before manual attachment. The [second run](../../docs/evidence/P04.md#dec-veto-89f5cd2d) recorded four pre-forward denials. Its whole-window verdict stayed on hold. See [ADR-021](../../docs/adr/0021-d01-ntfs-veto-experiment.md). The original build denies two requests. See the [paired extension roles](#registered-extend) for the separate pass and witness builds. It is separate from the [observation-only P04](../stack-trace/README.md). Neither the source nor any host test is authority to install, sign, load or run a driver. The [third run](../../docs/evidence/P04.md#dec-hold-eb2e6753) and [fourth run](../../docs/evidence/P04.md#dec-cancel-9cef6af8) used a separate [one-query version](hold-v2/README.md). The synchronous source in this directory keeps its original identity.

## Exact scope and ownership

| Stage | Allowed actions and invariants |
|---|---|
| Load | Demand start only. At PASSIVE_LEVEL, snapshot the two bounded target names once from [shared service state](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ne-wdm-driver_regkey_type), after the controller verifies the mount. Leave the INF-provisioned parameters unchanged. Register a private, payload-free ETW provider and the filter. Abort on missing input or registration failure. Unwind only resources successfully acquired. |
| Instance setup | Require manual attachment to NTFS on a local disk and both volume names. Use the [supported GUID lookup](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltgetvolumeguidname) only after mounting. Reject boot volumes, unmatched names, unknown setup flags and repeat instances. No automatic or class-wide attachment. The external controller must independently map this mount to the sole authorized LU before requesting attachment. |
| Pre-operation | In the veto builds, for user FS requests and kernel calls, reject every LOCK and DISMOUNT on the instance, including reissues. Set only IoStatus.Status and Information. Return FLT_PREOP_COMPLETE with no completion context. Do not read untrusted buffers, request another I/O, pend a request, allocate, take a lock, wait or queue work. Other operations pass through. The [two diagnostic roles](#registered-extend) pass every operation. |
| Lifetime | The callback borrows Filter Manager's data only during the call. No completion routine, stored callback pointer or cancel owner. No delayed code, control device or communication port. Use resident, fixed-size event data and interlocked accounting. Teardown and unload leave no late worker. Unregister the filter before releasing the ETW registration. |
| Evidence | An independent consumer checks the event sequence, terminal counts and failures, the unique verified instance and the P04 pre-forward WRITE events against every native WRITE. Cross-provider order needs the same verified clock and collection interval. Missing information cannot be inferred from an API error. |

The candidate is limited to one prepared guest, one approved RAM LU and one measured application call. The guest must be recoverable even if the API ignores a denial or the filter detaches. No test of the async queue, hardware or cache is authorized by this document.

<a id="file-only-query"></a>
## File-only BypassIO query

The [SDK control](bypass_query.c) creates one new empty NTFS file in an isolated working directory with delete-on-close. It can request only QUERY with storage-stack queries suppressed. It accepts no path or operation arguments. Use the wrapper to keep the binary receipt, potentially including diagnostic text, out of the console. This is independent of the lab filter and never requests activation.

* Offline tests from this directory use `python -I -B test_bypass_query.py`. To recheck an existing 388-byte private receipt, pipe the original bytes into `python -I -B check_bypass_query.py --audit-stdin`.
* Only when a new host check is intended, use `python -I -B check_bypass_query.py --query-new-temp-file` in the x64 developer shell. The wrapper builds the SDK helper, runs it once, checks the file is gone and reports only numeric results, scope and a digest. Exit 4 denotes an unqualified report even on a failed API call. Exit 2 gives no usable report.

The fixed receipt contains the 24-byte input, three little-endian DWORDs (API success, Win32 error, byte count) and the 352-byte SDK output buffer. Only successful calls with the complete expected layout can supply operation results in this experiment. An NTFS file query cannot independently establish a disk route. See the [measured control](../../docs/evidence/P04.md#dec-bypass-file-query).

## Build and rehearsal

The Windows build uses the SDK and WDK in [the existing pins](../rust-wdk/tools/pins.json), MSVC x64 and kit headers 10.0.26100.0. Use an empty private output directory. Use the compiler's normal user-mode headers and libraries for `host_test.c` with WDK `km` and `shared` first. For the native object, use the kit's `km`, `km\crt`, `shared` and the SDK's `shared`. Do not include the host shim in the driver build. The WDK header's intentional structure padding is scoped to the header. Warnings in the lab source remain errors.

```text
cl /nologo /TC /std:c17 /W4 /WX /D_AMD64_ /DAMD64 /D_WIN32_WINNT=0x0A00 /DNTDDI_VERSION=0x0A00000C /D_CRT_SECURE_NO_WARNINGS host_test.c
host_test.exe
cl /nologo /c /TC /std:c17 /kernel /GS /Zl /W4 /WX /O2 /D_AMD64_ /DAMD64 /D_WIN32_WINNT=0x0A00 /DNTDDI_VERSION=0x0A00000C D01Veto.c
link /DRIVER /SUBSYSTEM:NATIVE /KERNEL /NODEFAULTLIB /MACHINE:X64 /ENTRY:GsDriverEntry /INCREMENTAL:NO /RELEASE /DYNAMICBASE /NXCOMPAT /OPT:REF /OPT:ICF /Brepro /OUT:D01Veto.sys D01Veto.obj ntoskrnl.lib hal.lib fltMgr.lib bufferoverflowfastfailk.lib libcntpr.lib
```

Compile the sources by their actual paths. The host substitutions exercise the callbacks with WDK types and synthetic names, startup failures and loss. They do not model Filter Manager scheduling or prove a live unload. Convert the INF template to UTF-16LE with BOM and CRLF in private staging. The candidate passed InfVerif `/w` and generated an unsigned catalog for the same 10_25H2_X64 tool target as P04. These checks do not certify the guest build or production Windows.

Build with assertions enabled. [The host replay](host_test.c) dispatches the 23 control codes in observed order through the pre-operation function actually supplied to the registration stub. It checks each disposition, caller data and event fields, including the extended DASD control between two LOCK/DISMOUNT pairs. Substituting an NTFS query code for that control in a disposable logging-only mutant preserved the total counts. The replay rejected its first mismatched event at sequence 12. No guest code or recorded input is changed by this test.

The same host test calls the registered teardown-start callback with the volume-dismount flag after a clean bind, with no intervening controls. A fresh simulated volume using the same names does not acquire an automatic or a second manual instance in that load. This tests the one-shot binding, without actually mounting or dismounting a volume. See [the two variants and limits](../../docs/evidence/P04.md#dec-teardown-window).

### Extension refusal candidate in the host fixture only

The [host test](host_test.c) first checks that the original registered callback passes both EXTEND_VOLUME control minors. For the comparison it copies one registration entry **on the host**, substitutes a local pre-operation callback and models delivery only to the bound volume and instance. The new callback does not inspect the input payload, pend the request, wait for a lock or modify the original driver. Other controls delegate to the original callback. The route and the next-layer counts are simulated, including the deliberate gap after teardown.

Both control minors return `FLT_PREOP_COMPLETE`, access denied, zero information and a null completion context. The test keeps the parameter block and synthetic buffer unchanged, includes a short length and missing buffer, and puts the same numeric value in the union for mount and verify. It checks a query, the two earlier refusal cases, a disk control and three missed routes separately. This is not a deployable filter or an observation of NTFS media effects. The original binaries and their evidence remain unchanged.

### Synthetic mounted-volume device controls

For [#112](../../docs/evidence/P04.md#dec-volume-entrance) the host translation unit separately constructs a local `IRP_MJ_DEVICE_CONTROL` entry. It exercises the WDK common and fast I/O forms with synthetic codes only. Its two negative controls model reissue as an IRP and loss of the instance before reissue. The original callback table is unchanged. This deliberately restrictive sample policy is unsuitable for deployment. `D01 volume preview` is an additional required message in the offline build receipt.

## What the records mean

The independent provider emits ID 3, version 1 with 32 bytes. The fields in order are a 64-bit sequence and six 32-bit scalars for kind, minor, control or teardown flags, decision status, loss and reserved zero. Start, bind, pass, deny, teardown and end are kinds 1 through 6. A pass is a forwarding decision only. The first 1,024 events are bounded, followed by an end record. Lost events or an absent end block a complete-window inference. The kernel does not export names, handles or pointers.

Require the same mounted instance at both ends, surrounding NTFS queries, zero losses, both READ markers, and all native requests and completions. Join all minor-zero WRITEs to their P04 session, request ID and stack flags. Preserve failed calls, repeated denials, interleaving and writes outside the marker interval. A denial can coexist with earlier writes or successful re-creation. In either case this pair of controls alone cannot establish the required pre-change stop. No result here substitutes for an independent physical-disk or adapter boundary.

## Host-only check of the loader reports

Run the following from the repository root in Windows PowerShell 5.1. The test creates synthetic XML in a temporary file. It makes no call to a driver, VM or trace session.

```powershell
powershell.exe -NoProfile -NonInteractive -File .\experiments\d01-ntfs-veto\test-image.ps1
```

[TrialImageRead.cs](TrialImageRead.cs) scans the complete report, one event at a time. It requires a single matching Image/Load filename, an exact provider and opcode, and explicit zero lost-event and lost-buffer counts. The caller still checks the exact image path, held file identity and SHA-256. Unknown targets, conflicting evidence, malformed or oversized reports and a second matching basename at any path must stop admission. This check reduces time spent reading XML inside the existing watchdog interval. It cannot demonstrate attachment or rejection.

<a id="pending-host"></a>
## Pending Windows operations without a driver

Run `python -I -B experiments/d01-ntfs-veto/check_pending.py` from an x64 Visual Studio developer shell with a local NTFS temporary directory. The [runner](check_pending.py) uses the existing Windows SDK. Each child gets a fresh directory and a deadline. [The child](pending.c) opens only newly created test objects. No volume handle, FSCTL, driver or VM is required.

An exclusive byte-range lock on a disposable zero-length file keeps a second [LockFileEx](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfileex) pending on another opening. Two independent directory notifications must finish before the holder unlocks. One is cancelled, the other receives a single file creation. The program checks both orders. A third case cancels the queued lock itself. Each operation has a distinct event and OVERLAPPED. [CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) never counts as retirement. A failed [completion-port dequeue](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatus) with a matching pointer is a terminal error. A timeout without a packet is not.

The lock has already reached NTFS. Only the follow-up metadata query is withheld by the caller. The independent lock check must see a conflicting lock after grant and no conflict after cancellation. Timestamps describe observations on the calling thread. They do not measure device completion or prove kernel-level interception. See [the Windows evidence](../../docs/evidence/P04.md#dec-pending-host).

The same runner also checks a separate stop during a 4 KiB read on a fresh delete-on-close NTFS file. A second opening has a pending exclusive byte lock immediately beyond the data. The test waits for a READ signal before stopping admission in the two discard cases. A matched READ completion alone cannot authorize the write. The caller must discard the uncommitted sample and collect the cancellation terminal for the independent lock, in either order. In the third case a result committed before the stop remains an immutable snapshot.

On Windows, all three READ submissions returned 997 and all three lock cancellations completed with 995. The two fallback reads returned the new pattern and the committed snapshot retained the old pattern. The test deliberately delays result disposition in user mode. It does not establish an outstanding physical READ at the stop, an SSD lease, or a product driver barrier.

<a id="share-release"></a>
### Does releasing a sharing restriction drain other operations?

Run `python -I -B experiments/d01-ntfs-veto/check_pending.py --share-release` in
the same SDK environment. The two children each initialize a new temporary
file with 4 KiB. A dedicated read handle shares reads and deletion, keeping
the delete-on-close fixture alive while excluding new write access. The
test uses [ReOpenFile](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-reopenfile)
on the original file. It never writes through the newly admitted RW handle.

Both cases complete a READ into private storage and leave a second request
for a byte lock just beyond EOF pending. `share-early` drops the restriction
first and requires an incomplete lock both before and after the RW open.
`share-drained` requires sharing violation 32 even after the lock's cancellation
terminal, then drops the private result and unlocks before releasing the guard.
The runner checks event order, the unchanged file and the empty directory.
Use `python -I -B experiments/d01-ntfs-veto/test_pending.py` to exercise the
receipt checks without Windows I/O. See [observations and limits](../../docs/evidence/P04.md#dec-share-release).

Two independent opt-in cases check a READ itself. Run these separately.

```text
python -I -B experiments/d01-ntfs-veto/check_pending.py --share-read
python -I -B experiments/d01-ntfs-veto/check_pending.py --share-separate
```

The first reads the guarded file, the second a distinct fresh file on the
same volume. The code checks open file identities. It samples the same
1 MiB READ immediately before guard release, after release and after a
successful RW open. No data is written through that opening. A pending
submission alone does not count. Exit 0 requires Win32 996 at all three
checks, a matched full terminal, discarded bytes and an untouched 4 KiB
caller buffer. Exit 3 means the READ was already complete by the last
check. Failure or a missing receipt cannot establish either outcome.
The displayed timestamps refer to emission after the checks. See the
[measured distinction](../../docs/evidence/P04.md#dec-read-at-release).

<a id="ordered-flush"></a>
### Shared mapping during a byte-range lock

Use `check_pending.py --mapped-lock` with the same compiler and temporary
directory conditions. This opt-in case creates a new 12 KiB delete-on-close
NTFS file. It closes the writer and mapping handles but retains a writable
view. The middle 4 KiB are locked through a different opening. Compare two
ordinary READ conflicts, a change via the view, the lock owner's full read
before view flush, and the independent read after unlock. Both full reads
check the middle block and both guards. The restrictive reopen omits write
sharing but permits delete sharing. No volume lock or physical I/O is tested.
See the [Windows result](../../docs/evidence/P04.md#dec-mapped-lock).

### Dependent flush with an earlier asynchronous writer

From this directory use `python -I -B check_pending.py --flush-order` or `--flush-withdraw` in the x64 developer shell. Both modes use a new delete-on-close NTFS file of 1 MiB plus two blocks. Setup writes the initial pattern and flushes it. The measured operation starts with a nonbuffered overlapped 1 MiB WRITE on a reopened handle. A second 4096-byte change to the next block is held by the caller. The final 4096-byte block is a guard.

The caller asks its gate for a dependent flush before checking the first WRITE with a nonwaiting probe. A fast completion is inconclusive (exit 3 after receipt and cleanup, no second WRITE or measured flush). On a pending probe, one mode applies the held change after the first terminal. The other withdraws it before collecting the terminal. In both cases the measured [FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers) call uses the original synchronous handle and is allowed once. The caller checks all bytes via a separate nonbuffered handle. Initial records are printed after the probe. `flush_request` is a caller decision, not an OS submission. See the [limits of the observation](../../docs/evidence/P04.md#dec-flush-host).

For the two-thread claim case use `--flush-race`. After the incomplete probe, a worker applies the second block on the synchronous handle while the original thread collects the first packet. Each publishes its own completion bit via InterlockedOr. A manual-reset event lets both contend for one transition from 3 (both ready) to 7 (claimed). The winner calls FlushFileBuffers on the synchronous handle. A failed call keeps the claim spent. The final report emits each role's captured values after join. The order of these rows and their print times do not determine arrival order. This case demonstrates competing issuance rights in a single test process, with no proof of simultaneous physical WRITEs or kernel synchronization.

After a wait, signal or worker write failure, stop bit 8 prevents a later arrival from acquiring a new claim. A stop after 3 → 7 cannot cancel or refund an existing claim. To check either order without issuing file operations, compile `test_flush_claim.c` using `cl /nologo /TC /std:c17 /O2 /W4 /WX /D_WIN32_WINNT=0x0A00 test_flush_claim.c` in a separate output directory with the source path adjusted. Require exit 0 and `D01_FLUSH_CLAIM_PASS`. This stub shares the [host gate](flush_claim.h) with the ordinary-file caller. The Windows build-only CI step runs just this stub for the flush claim.

### Stop with an outstanding ordinary-file READ

#### Cancellation and withdrawal on temporary NTFS files (2026-12-16)

Run `python -I -B experiments/d01-ntfs-veto/check_pending.py --two-cancel` or `--two-expire` separately in the x64 developer shell. Both are opt-in. After the first matching IOCP packet, require a nonblocking probe of the remaining READ to report incomplete. A faster completion skips the overwrite and exits 3. The timestamps are log emission times, including deferred logging through the probe and cancellation or wait.

* `--two-cancel` requests [CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) for the remaining READ. In the observed run, the 4 KiB packet arrived first, the 1 MiB probe returned 996 and cancellation was accepted. The second [IOCP packet](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatus) reported **success with all 1048576 bytes**. The caller kept both destinations private and checked the output sentinel twice. Only then did it overwrite and read back the first block. A cancelled packet with zero bytes is a separate offline control. Cancellation of a READ does not withdraw the proposed write.
* `--two-expire` polls the remaining READ's event with a zero wait budget. After the 4 KiB terminal and 1 MiB incomplete probe, the poll returned WAIT_TIMEOUT. The caller withdrew the proposed write, drained the successful 1 MiB packet and tried the write gate again. No overwrite occurred. All 1 MiB read back as the initial value. A signaled poll is inconclusive and exits 3 after cleanup. This is a poll boundary, not elapsed production timer evidence.

The first run preceded addition of the expiry option. Its saved receipt was checked with the combined parser. Neither run measured a filter callback, SSD or DMA. The output sentinel is sampled, not continuously monitored.

Host observations (December 2026). In the two-read run, the 4 KiB completion arrived first. The 1 MiB probe still returned 996. Both private checks passed before the overwrite and fallback. Reverse completion order was tested only by transcript replay.

A separate WDK host simulation used the trial 8 callbacks. The original selector tracked the 1 MiB READ only, so it could continue the zero without a post for a 4 KiB READ at offset 65536. A host-only variant required both selected posts and both successful suppression records. It forwarded once for each of the four submission/completion orderings. Injecting a second post during the first record exposed premature forwarding if that record failed. Waiting for both record calls to succeed prevented forwarding in that case. These are simulated callbacks, with no proof of ETW delivery, kernel concurrency or physical retirement. Private reproduction archive SHA-256: `ded6b8d88cdc5102ae3a2ca03a04cd6e82d30161695af773f5a7e2215cc60d3c`.

Run `python -I -B experiments/d01-ntfs-veto/check_pending.py --inflight` from the same x64 developer shell. This separate, timing-sensitive case uses a new 1 MiB NTFS file. It samples [GetOverlappedResult](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getoverlappedresult) without waiting after closing the result gate. A pending submission alone is insufficient. If already complete, the runner drains and discards the result, skips the overwrite and exits 3. No automatic retry. Use `python -I -B experiments/d01-ntfs-veto/test_pending.py` for offline receipt checks. See the [measured scope](../../docs/evidence/P04.md#dec-inflight-host).

For the reverse order, use `--revoke-first` instead. The caller permanently rejects delivery of the old read before probing it. Revoking delivery does not free the buffer. The same matching IOCP packet is still required before inspecting or discarding the data. The two modes test opposite orders in a single-threaded caller.

Use `--two` to submit overlapping 4 KiB and 1 MiB READs into separate private slices. The caller revokes both results, consumes either matching IOCP packet, attempts to advance the write gate and immediately probes the other READ. A completed probe skips the write and exits 3 after draining. Ticks through the probe reflect delayed logging. Each full old value must arrive privately while the designated output block retains its sentinel at both checks. Only after both completions may the caller reuse storage, overwrite the first block and read the new value into the output. This tests one host process with separate destinations. It cannot establish kernel buffer isolation or SSD lease retirement.

<a id="source-owner"></a>
### When can the source of a fill relinquish its request?

[This additional Windows control](source_owner.c) uses a private, single-instance [named pipe](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew) with a random name, no remote clients and both endpoint process IDs checked. It opens no storage target. The Python runner uses an empty temporary build directory, five separate processes and a 15-second process limit. Each process gives the same diagnostic numbers (generation 1, parent 9) to **one** fresh request. No cross-process key is implied.

Run `python -I -B experiments/d01-ntfs-veto/check_source_owner.py` from an x64 MSVC developer shell. It compares stdout with a fixed schedule and the [retained Windows receipt](source_owner.txt). The [portable replay](../../crates/cache-model/tests/replay_contract/d01_stop/windows_source.rs) also checks the claims and the competing early-release decisions without making any OS calls.

The producer rechecks its permission under an exclusive lock at issue. The local asynchronous [ReadFile](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-readfile) must return pending on the empty pipe. A [zero-time dequeue](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatus) returns no packet. The other thread can subsequently observe either the producer's final reference release or the matching packet first. The producer stays alive after relinquishing its reference until the coordinator releases it. A successful 4 KiB packet must identify that exact request and contain the fixed pattern. A [cancellation request](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) cannot discharge it.

The four bits after `probe` report whether the Windows record would be reusable, the old source could stage its next store, the held change could be claimed and the simulated dependent FLUSH could proceed. The three numbers at `end` count READ submissions, matching terminal packets and bytes copied into the private next stage. The normal control must actually copy all 4096 bytes. Every stopped case must leave the entire destination sentinel intact. `claim` and `lower` are simulated with earlier writers already finished. The pipe writes only deliver fixture bytes.

The buffer and OVERLAPPED stay allocated for the lifetime of the process. This measures the decision to reuse, not physical reuse. A source read holds no SSD slot. The sender can still own the request after the API returns. Completion before the API returns, cancellation races on a real device, firmware completion and DMA remain untested. Never port the lock held across this isolated pipe call to a kernel forwarding path.

The separate `python -I -B check_source_owner.py --late-cancel` case writes one pattern to the local pipe after the stop. It simulates loss of the sender's authority, waits on an ordinary unsuppressed event, then checks [CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) for ERROR_NOT_FOUND. The packet must still be dequeued and the last producer reference released. The old successful result must not be copied. The checker requires an actual successful 4096-byte completion and no change claim. Other outcomes are held. This is an opt-in Windows test outside the pinned five-case receipt. It never starts or kills a management service.

<a id="registered-extend"></a>
### #114. Paired NTFS extension and refusal

For the subsequent [measured A and offline reanalysis](../../docs/evidence/2026-12-18-extend-replay.md), distinguish prefix observations from an accepted control. [ADR-021](../../docs/adr/0021-d01-ntfs-veto-experiment.md) defines two simultaneous service instances on one disposable volume. No installation or live call belongs to a host check. The [original host-only alternative](#extension-refusal-candidate-in-the-host-fixture-only) is insufficient for this decision.

| Role | Add to the native C17 command above | Image, private ETW event, template |
| --- | --- | --- |
| A, unprotected upper | `/DD01_LAB_EXTEND /DD01_LAB_PASS` | D01Veto.sys, 6, D01Veto.inf.in |
| B, refusing upper | `/DD01_LAB_EXTEND` | D01Veto.sys, 4, D01Veto.inf.in |
| Both, lower witness | `/DD01_LAB_EXTEND /DD01_LAB_WITNESS` | D01Witness.sys, 5, [D01Witness.inf.in](D01Witness.inf.in) |

Use separate empty output directories. For the witness change both the object and image output names in the compile and link commands. Stage the two templates privately with UTF-16LE BOM and CRLF. Verify each INF with InfVerif /w. The two uppers never coexist. Use the [image reader](TrialImageRead.cs) on each required load, including D01Witness.sys. Verify the actual path and held-image digest independently. Run the [XML controls](test-image.ps1) in Windows PowerShell 5.1. The pinned guest program is the same for both arms. A protected run requires a fresh LU, a restored guest and a fresh boot after the complete positive control. No arm retries an uncertain call.

#### Building and checking without a lab

From this directory in an x64 developer shell with the pinned kit and the .NET Framework 4 compiler, use the following commands with a private output directory for the two build-only files. Linux can run the Python test suites. The simulated issuer compiles its own test executable with `D01_EXTEND_FAKE` only.

```text
python -I -B test_extend_evidence.py
python -I -B test_extend_pair.py
python -I -B test_extend_media.py
python -I -B test_extend_bundle.py
python -I -B test_extend_history.py
python -I -B test_extend_overlap.py
python -I -B check_extend_window.py
cl /nologo /TC /std:c17 /MT /W4 /WX /O2 /DD01_LAB_EXTEND /DD01_LAB_PAIR_READER /Fe:read-extend.exe hold-v2\read-hold.c /link /Brepro advapi32.lib
csc /nologo /target:library /warnaserror+ /optimize+ /platform:x64 /define:D01_EXTEND_GUEST /out:ExtendWindow.dll ExtendWindow.cs ExtendInstances.cs
```

The two [passive builds](host_extend_pass.c) and [refusal build](host_extend_test.c) are also exercised as user-mode translation units by the [host runner](../stack-trace/probe/tools/d01-host.mjs). These exercise the callback registered by each build. They do not connect to Filter Manager.

#### Separately authorized Windows procedure

1. Reuse the nested management route, exact VM identifiers, network isolation, OS exclusion, budget accounting, independent L1 stop and private pre-restore custody. A and B each require a separate new 64 MiB TGT RAM LU. Reuse the verified AC3 image `D50D016B`, whose two serial challenges sample the actual open backing file. The basic target image without those challenges cannot supply that evidence. Require one isolated connection, one target, one fixed all-class match, the pinned issuer/decoder and manual-only test packages. Verify source-to-loaded-image digests and runtime stack order independently for each arm.
2. In the guest, prepare a 32 MiB primary partition at 1 MiB, with NTFS, 512-byte logical sectors, 4 KiB clusters and no format TRIM. Verify one volume, current boot, identity, no system/special use, the exact GUID link and NT name. Hold the same process and thread throughout the [issuer](ExtendWindow.cs). Call `Prepare` once with its closed set of inputs (volume GUID path without trailing slash, NT device name, fresh lowercase 32-hex challenge, verified boot ticks, guarded flag). It opens just this volume and records the anchor. Issue one independently gated, partition-only GROW of 1 MiB during preparation. Verify a 33 MiB extent, the same partition, volume and open object, and no NTFS expansion. Do not substitute an operation that also resizes the filesystem. Missing gap, remount, invalid identity or failure ends that arm.
3. Use a dedicated sequential raw-QPC trace for the two control providers, separate from P04 scalar events and packet capture. Start before loading either minifilter. Publish only the verified volume GUID and NT name to each service using the existing lab binding. Both Start events must precede `StartAttach()`. After that call, attach D01Witness manually, then D01Veto. Call `Attached()`. It reads the live [instance list](https://learn.microsoft.com/en-us/windows/win32/api/fltuser/nf-fltuser-filtervolumeinstancefindfirst) and checks the [aggregate records](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltuserstructures/ns-fltuserstructures-_instance_aggregate_standard_information). Require the adjacent upper and witness, same frame and NTFS volume, descending altitudes 226487.931 and 226487.930. Hold on unsupported records or topology drift. Keep independent lifetime monitoring active.
4. Obtain a complete P04 native archive and a separate complete iSCSI history on the verified LU. Begin the wire capture before the login needed for that history. Do not silently splice a mid-session trace into a login-based decoder. Account for all setup traffic, including any writes. If the acquisition cannot isolate the prepared window or establish coverage, keep the media result unknown. Use fresh marker READs on the verified disk outside the partition at 56 and 60 MiB, 4 KiB each. **Order** — start acknowledged, first marker completed, helper PRE response, issuer released, issuer returned, helper POST response, last marker completed, stop acknowledged. Record all eight gates on one L1 monotonic clock with request/acknowledgement ordering. The target hashes do not traverse iSCSI. No cross-machine clock subtraction.
5. Between PRE and POST only, call `Measure()` once. Require two successful 96-byte NTFS queries around the single synchronous [FSCTL_EXTEND_VOLUME](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_extend_volume). The eight-byte input proposes 67,584 total sectors, following the [reference caller](https://github.com/veracrypt/VeraCrypt/blob/VeraCrypt_1.26.24/src/ExpandVolume/ExpandVolume.c#L108-L151). A successful A must confirm that interpretation. No LOCK, DISMOUNT, file write or second GROW in this window. After POST call `StartUnload()` to recheck the extent and actual order. Unload the upper then the lower using [FilterUnload](https://learn.microsoft.com/en-us/windows/win32/api/fltuser/nf-fltuser-filterunload), checking each return and its termination. Require [teardown reason 2](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nc-fltkernel-pflt_instance_teardown_callback), not manual detach. Call `Seal()` only after both unloads. Save the result and always dispose of the held handle. On error retain partial fields, return codes and ETLs. An unconfirmed process or request blocks reissue.
6. Stop only owned sessions, check losses and transfer the complete evidence set to L1 before restoring the pre-existing checkpoint. Verify test NIC identity before removal. Remove the trial LU, helper and switch, restore once, check the empty Driver Store entries for all test packages, services, test trust, portals and sessions, L2 Off and L1 Running. Check all original bytes and hashes again on L0. Failure to preserve data or confirm safe cleanup means hold the stopped guest and any resources of uncertain identity. Stop after A unless the following preconditions all hold.

#### Offline decision and inputs

The [control input experiment](control_input.h) is a separate offline
projection for the [held A window](../../docs/evidence/2026-12-18-extend-replay.md).
The published P04 source and archive v1 are unchanged. No guest producer
is installed or enabled. This is not a new pass condition for B.

* The caller must independently own the exact current, uncompromised IRP
  and readable buffered input, on the bound non-OS LU before forwarding.
  The input, stack and recorder storage are disjoint and stable. Only the
  scalar return survives the call. Sample at PASSIVE_LEVEL outside the
  recorder spin lock. No input may be read while the lock raises IRQL,
  after handoff or at completion. A non-null address alone proves nothing.
  No log contains an address, arbitrary bytes, returned identifier or
  serial number. The C routine never forwards, completes or changes the IRP.
* [Synthetic Windows fixture](host_control_input.c) uses the kit layouts
  and the existing recorder. The real serialized submission provides the
  native session, accepted request ID and the attempted count immediately
  after that exact submit, minus one. Do not infer order from an ID or
  use the count after releasing the lock. Reject dropped or incomplete
  histories. The fixture uses only the relative positions of the seven
  controls. Their real input values were not recorded.
* [Synthetic output](synthetic-control-input.json) lists the native
  session, ID, submit sequence, public control code, stack flags, input
  length, output capacity and shape tag per control in submit order.
  Tag 0 is unresolved. Tags 1 and 2 require the no-input writable query
  and geometry query with exact capacities 0 and 24 respectively. Tags
  3 and 4 require a buffered 12-byte standard device or alignment request,
  all four trailing bytes zero, exact property and output capacity
  (0/4096 or 6/28). The tag covers every input byte in those two cases.
  No output is interpreted. Other shapes remain unresolved.
* [Join](control_input.py) only after external verification of the complete
  decoder output, measured scope, operation lifetimes, image identity and
  custody. Supply the bound trial scope and independently verified projection
  digest. Compare the 64-bit native session from the audited archive
  separately from the trial identifier. An unclassified row stays in the
  native census without a matching witness. Use `inspect_controls` for
  individual findings and `native_control` for the A census. Non-success
  remains a hold even for an identified query. This does not establish the
  actual lower effect, media state, or absence of unobserved changes.


The external custodian must verify authorization, role and target, unique load bindings, before/after instance identity and continuity, caller/boot/trace session, raw hashes, clock and losses, passage of the markers, all transport frames and P04 records, and recovery. The input files are **not self-authenticating**. Keep them private. The checker cannot issue any operation.

- Export `app.json` from `Result` as UTF-8 JSON without BOM, with no field selection. The three geometry pairs carry Base64 single extents and NTFS buffers. The ten issuer QPC values bracket attachment, the first query, EXTEND, the second query and unloading. Use the same native thread. Save every independent process result.
- Run the paired SDK reader on the original control ETL only, accepting exit 0, the complete clock/header and footer, matching buffers and no losses or errors. Save raw stdout bytes as `controls.jsonl` without shell string conversion. Vector mode cannot produce the footer. Supply `binding.json` with independently verified `role` (`pass` or `deny`), `session`, `boot`, lower-case SHA-256 of the two files (`app_sha256`, `projection_sha256`), and `before`/`after` arrays of [filter name, altitude string, frame number] from the full `BeforeOrder` and `AfterOrder` snapshots, top down. Preserve the original instance queries too. Do not derive these from the requested INF.
- [Control check](check_extend_pair.py) — `python -I -B check_extend_pair.py --control <A>`. Require `ready_for_comparison`, upper ID 6 pass, exactly one lower EXTEND, API success, same extent and volume, an increase to 67,583 or 67,584 sectors and more clusters. Also require complete original custody, independently verified lower activity, no ambiguity and successful recovery before authorizing B. Receipt alone never starts B.
- [Pair check](extend_pair.py) — `python -I -B check_extend_pair.py --compare <A> <B>`. Separate boot and session. Both providers must record Start/Bind, both query sentinels in order on the caller thread, teardown and End. The lower filter must be present before upper bind and until after upper End. For B require upper ID 4 Deny, status 0xC0000022, declared length 8, API failure 5 and zero bytes, unchanged NTFS geometry and no intervening visit on the lower filter. A lower visit in B contradicts the zero-visit hypothesis. A gap, ambiguous event, lost provider, incomplete control, missing sentinel or mismatched lifetime cannot establish zero. Lower means the pre-operation of D01Witness, never NTFS's own terminal status.
- [Media check](extend_media.py) — if available, bind `media.json` with `media_sha256`. Supply the same role, boot and session, `order` (the eight L1 ticks above), original `PRE` and `POST` AC3_STATE lines, `layout` and `boundary` from [d01_layout](../../crates/cache-probe-core/examples/d01_layout.rs) on the same P04 archive with default markers and `--stop-boundary`, and `wire` from the complete AC3 task census. Independently verify login, LU identity and capacity replies, contiguous transport, completion and loss counters before supplying the census. A differing backing digest establishes a difference, never its cause. A matching digest alone cannot exclude an intervening change. Require the same nonzero allocated block count and clean complete native and wire histories, including outside both markers. A background WRITE, unknown candidate, Data-Out, gap or contested endpoint blocks a positive unchanged finding. The old attach-only zero image and zero allocated blocks are not a formatted-volume reference.
- Exit 4 reports a bounded comparison or positive control. Inspect each field independently. Exit 2 is a hold. Preserve any available individual facts even when the comparison is incomplete. `qualified` remains false. Neither result authorizes cache admission, a product policy, or any inference about disk GROW or reformatting.

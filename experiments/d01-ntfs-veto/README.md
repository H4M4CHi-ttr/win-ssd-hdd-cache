# D01 NTFS pre-operation veto experiment

**Isolated test guest only.** The [first run](../../docs/evidence/P04.md#dec-veto-first) reached a verified load and stopped before manual attachment. The [second run](../../docs/evidence/P04.md#dec-veto-89f5cd2d) recorded four pre-forward denials. Its whole-window verdict stayed on hold. See [ADR-021](../../docs/adr/0021-d01-ntfs-veto-experiment.md). This experiment deliberately denies two requests. It is separate from the [observation-only P04](../stack-trace/README.md). Neither the source nor any host test is authority to install, sign, load or run a driver. The [third run](../../docs/evidence/P04.md#dec-hold-eb2e6753) and [fourth run](../../docs/evidence/P04.md#dec-cancel-9cef6af8) used a separate [one-query version](hold-v2/README.md). The synchronous source in this directory keeps its original identity.

## Exact scope and ownership

| Stage | Allowed actions and invariants |
|---|---|
| Load | Demand start only. At PASSIVE_LEVEL, snapshot the two bounded target names once from [shared service state](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ne-wdm-driver_regkey_type), after the controller verifies the mount. Leave the INF-provisioned parameters unchanged. Register a private, payload-free ETW provider and the filter. Abort on missing input or registration failure. Unwind only resources successfully acquired. |
| Instance setup | Require manual attachment to NTFS on a local disk and both volume names. Use the [supported GUID lookup](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltgetvolumeguidname) only after mounting. Reject boot volumes, unmatched names, unknown setup flags and repeat instances. No automatic or class-wide attachment. The external controller must independently map this mount to the sole authorized LU before requesting attachment. |
| Pre-operation | For user FS requests and kernel calls, reject every LOCK and DISMOUNT on the instance, including reissues. Set only IoStatus.Status and Information. Return FLT_PREOP_COMPLETE with no completion context. Do not read untrusted buffers, request another I/O, pend a request, allocate, take a lock, wait or queue work. Other operations pass through. |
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
### #114. Independent NTFS extension candidate

The [earlier preview](#extension-refusal-candidate-in-the-host-fixture-only) substituted a callback on a copy of the registration table. The new opt-in build uses the [registered pre-operation](D01Veto.c) itself. Define `D01_LAB_EXTEND` explicitly on the C17/WDK build and on the [offline reader](hold-v2/read-hold.c). Only this variant adds the synchronous refusal. The default driver retains ID 3/version 1 and the existing hold reader retains ID 3/version 2. Do not install either variant as part of these checks.

`host_extend_test.c` uses the host compiler flags above with `/DD01_LAB_EXTEND` and no test registration replacement. For the native object add the same define to the compile line in a separate empty directory. Link with the same WDK libraries. For the reader use the user-mode SDK.

```text
cl /nologo /TC /std:c17 /MT /W4 /WX /O2 /DD01_LAB_EXTEND /Fe:read-extend.exe hold-v2\read-hold.c /link /Brepro advapi32.lib
python -I -B test_extend_evidence.py -v
```

Every refusal in the candidate returns [FLT_PREOP_COMPLETE](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/completing-an-i-o-operation-in-a-preoperation-callback-routine), access denied, zero information and no completion context. Filter Manager specifies no forwarding below that operation. This does not establish what happened at an earlier filter. The [control union](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/flt-parameters-for-irp-mj-file-system-control) is read only for the two control minors. The extension event uses ID 4/version 1 and the existing 32-byte scalar layout. Its last DWORD reports the declared input length only on a denied EXTEND. Missing or dropped events cannot authorize an operation or support a complete history. Keep the ETL, process/thread IDs and raw output private.

The separate future comparison would require its own approval. Use two fresh, isolated 64 MiB RAM LUs with the same verified identity rules. Create a 32 MiB primary partition at 1 MiB and prepare one NTFS volume (512 B sectors, 4 KiB clusters). Grow **only the partition** to 33 MiB during setup, outside the measured interval. Do not issue a second request if the first result is uncertain. Rebind and measure the extent and [NTFS sector and cluster counts](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-ntfs_volume_data_buffer). Stop on automatic extension or any unexpected difference.

The [application checker](extend_evidence.py) accepts only one 32-byte extent and the 96-byte NTFS reply from the same verified volume. It requires a real gap, never unused space at the end of the disk. A proposed input of 67,584 total sectors in eight bytes follows this [public caller](https://github.com/veracrypt/VeraCrypt/blob/VeraCrypt_1.26.24/src/ExpandVolume/ExpandVolume.c#L108-L151). [Microsoft specifies](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_extend_volume) the minimum one-cluster increase and permits an unlocked live volume. Verify the sector-count interpretation with the pass control first. The SDK layout check alone cannot establish that the filesystem accepts this request.

* **Pass control.** A single permitted EXTEND on an unprotected, disposable volume must grow the filesystem and leave the partition unchanged. Stop if it does not. No baseline disk trial substitutes for this.
* **Refusal arm.** Same prepared dimensions on a new LU. Mount exactly one instance manually after the gap is established. Obtain an NTFS query before and after one synchronous EXTEND on the same verified volume handle. No LOCK, DISMOUNT or second GROW. Collect private PID/TID and ten raw QPC values. In order these are the start and end of attachment, the first query, EXTEND, the second query and unloading. Each control event must lie inside its own call, clear of both one-tick boundaries. Use `review_denial` only with an independently complete event stream, proper loss-free clock and no competing controls. An API error, a local denial and unchanged filesystem geometry are three different observations.
* Check the original P04 archive and all potential changes across the entire interval, both markers and the independent lower evidence separately. To assess media effects, preserve the full before/after RAM contents and account for background NTFS writes. Geometry alone cannot prove the underlying bytes unchanged. Preserve and restore after each arm using the full lab procedure. A teardown, remount, earlier consuming handler or uncertain ownership prevents reliance on this placement.

The trial and its lower witness have not run. The reader and receipt constraints are preparation only. No tested route through the file system establishes a control point for a [disk GROW](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_grow_partition).

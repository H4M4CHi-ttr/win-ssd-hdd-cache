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

### Stop with an outstanding ordinary-file READ

Host observations (December 2026). In the two-read run, the 4 KiB completion arrived first. The 1 MiB probe still returned 996. Both private checks passed before the overwrite and fallback. Reverse completion order was tested only by transcript replay.

A separate WDK host simulation used the trial 8 callbacks. The original selector tracked the 1 MiB READ only, so it could continue the zero without a post for a 4 KiB READ at offset 65536. A host-only variant required both selected posts and both successful suppression records. It forwarded once for each of the four submission/completion orderings. Injecting a second post during the first record exposed premature forwarding if that record failed. Waiting for both record calls to succeed prevented forwarding in that case. These are simulated callbacks, with no proof of ETW delivery, kernel concurrency or physical retirement. Private reproduction archive SHA-256: `ded6b8d88cdc5102ae3a2ca03a04cd6e82d30161695af773f5a7e2215cc60d3c`.

Run `python -I -B experiments/d01-ntfs-veto/check_pending.py --inflight` from the same x64 developer shell. This separate, timing-sensitive case uses a new 1 MiB NTFS file. It samples [GetOverlappedResult](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getoverlappedresult) without waiting after closing the result gate. A pending submission alone is insufficient. If already complete, the runner drains and discards the result, skips the overwrite and exits 3. No automatic retry. Use `python -I -B experiments/d01-ntfs-veto/test_pending.py` for offline receipt checks. See the [measured scope](../../docs/evidence/P04.md#dec-inflight-host).

For the reverse order, use `--revoke-first` instead. The caller permanently rejects delivery of the old read before probing it. Revoking delivery does not free the buffer. The same matching IOCP packet is still required before inspecting or discarding the data. The two modes test opposite orders in a single-threaded caller.

Use `--two` to submit overlapping 4 KiB and 1 MiB READs into separate private slices. The caller revokes both results, consumes either matching IOCP packet, attempts to advance the write gate and immediately probes the other READ. A completed probe skips the write and exits 3 after draining. Ticks through the probe reflect delayed logging. Each full old value must arrive privately while the designated output block retains its sentinel at both checks. Only after both completions may the caller reuse storage, overwrite the first block and read the new value into the output. This tests one host process with separate destinations. It cannot establish kernel buffer isolation or SSD lease retirement.

# D01 one-query hold, version 2

**Isolated experiment, no installation authority.** [ADR-021](../../../docs/adr/0021-d01-ntfs-veto-experiment.md) limits this variant to a single manually selected NTFS instance in a disposable guest. The [first hold case](../../../docs/evidence/P04.md#dec-hold-eb2e6753) continued one read-only NTFS query after a directory notification completed as cancelled at this instance. The [second hold case](../../../docs/evidence/P04.md#dec-cancel-9cef6af8) cancelled that query in the queue and only then cancelled the notification. The [parent experiment](../README.md) is the separate synchronous veto version. Both use the same test service name and must never be combined in one installation.

## Source identity

The separate source snapshot keeps both observed builds reproducible without changing the original pre-operation callback. These SHA-256 values match the fixed inputs of the third run.

| Input or output | SHA-256 |
|---|---|
| [WDK entry and manual binding](D01Veto.c) | `BE16E1AF745685E32167A96B80A3E6737D220658F910CCA03C7EFD05D2A8D7B1` |
| [Queue and notification callbacks](hold.h) | `A217DA4829D00599EFB5DA6CB6317F04E6E4F53FB094867488572DD502B742FE` |
| [Offline event decoder](read-hold.c) | `92C86A4A70A710C2CDAE55DF6674B43FFE8F8FDD2C5873DBEF1C2D98D8EECEFA` |
| SYS, catalog-signed in the guest | `7904E5EABA7FFDC7621E5DA49E9FEFD78D749A9DADDC377356E7570C82CC2503` |
| Private caller source, Hold.cs | `1051669D443887613FA15B6E2CAF71ED058E6F2AE74350A811E03B94061F12DE` |

The [INF template](D01Veto.inf.in) and driver use the same kit and native build flags as the parent version. Keep the header beside the C source. The application, machine identity, signing material, controllers, binaries and original traces remain in the private lab.

## What identifies the outcome

One load accepts at most one manual attachment. A process check, per-trial value, operation type and two derived buffer lengths distinguish a single directory notification and a single query. No buffer contents are used by the driver. The notification is passed with a post callback. The query alone can enter the [cancel-safe queue](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltcbdqinitialize). The queue, a worker, timeout and teardown compete for exclusive responsibility for the same operation. A work item carries no callback-data pointer. Only a successful removal after the earlier notification's non-draining cancellation post can lead to forward. Expiration or failed scheduling must not grant permission to continue.

The dedicated provider's ID 3, version 2 has one 64-bit sequence and eight 32-bit fields. In order they are kind, minor, code or size, status, loss, trial value, information or decision age, and reserved zero. Reject incompatible versions, loss, gaps and uncertain lifetimes. Do not splice version 1 events into this stream.

| Path | Required events between the surrounding samples | Caller evidence |
|---|---|---|
| Forward, observed | NoticeBegin 7 → Offer 8 → Queued 9 → NoticeDone 10 → Taken 11 → Forward 12 → Reply 13 | The notification is cancelled. The query succeeds with the matching byte count and volume identity. |
| Cancel in queue, observed | NoticeBegin 7 → Offer 8 → Queued 9 → Local 14 → NoticeDone 10 | The query finishes cancelled with zero bytes **before** the notification cancellation is requested. Each operation needs its own terminal packet. |

A local decision can also come from the worker after removal. A cancellation status alone does not locate it in the queue. A timer failure is a different result. The observed release condition was the notification post, independent of the order in which user mode dequeued the two packets. The recorded interrupt-time delta is not a high-resolution latency measurement.

## Offline checks

Run `python -I -B experiments/d01-ntfs-veto/test_hold_evidence.py` at repository root. The [checker](../hold_evidence.py) accepts decoded scalar fields, once the caller has independently validated the image, target, trace ownership, absence of loss, native markers, before/after identity and recovery. The forward fixture changes the trial identifier, its two lengths and the clock origin together. It preserves all 19 decisions and relative times. The recorded cancellation fixture preserves the 17 events and their relative times under the same normalization. Separate synthetic cases exercise ambiguous results.

Compile [host_test.c](host_test.c) in a separate output directory using the [parent host command](../README.md#build-and-rehearsal) with the pinned WDK headers. In PowerShell run each schedule in a new process.

```powershell
foreach ($case in 0..32) {
    $result = & .\host_test.exe $case
    if ($LASTEXITCODE -ne 0 -or $result -cne "ok $case") { throw "Failed case $case" }
}
```

The [host shim](host_ddi.h) supplies the WDK services. Cases 28 and 29 replay the observed forward and in-queue cancellation sequences. Cases 8 and 9 distinguish a queue cancellation from timer expiry. Case 16 cancels after the notification post but before the worker takes the query. Cases 19 and 20 test cancellation and timeout after worker ownership. These are ordered simulations. They do not establish a racing Windows cancellation, safe transfer of a mutation, completion of a physical SSD child or acceptance of D01.

Cases 30–32 exercise [the interval around instance teardown](../../../docs/evidence/P04.md#dec-teardown-window). In 30 the worker is posted but the query is still in the queue. In 31 the worker has returned the request for continued processing and the post receives a draining copy. In 32 only the simulated write of the Forward event fails. Each case also tests a new volume offer after teardown start. The counters count returns to the Filter Manager substitute, not observed lower I/O.

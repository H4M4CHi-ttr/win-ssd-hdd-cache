# D01 #113 — One host-only stop and return to cold operation

This is a finite experiment on a proposed **decision point**. It assumes an upstream component can hold or reject one known change before its first effect. It cannot establish that such a component exists on Windows. The existing [I/O requirements](../../../../../docs/contracts/io-coverage.md#d01-choice-20261216) and [trace v1](../../../../../docs/contracts/trace-v1.md) remain in force. Nothing here is linked into a driver or a production library.

## What is missing from the existing model?

The [original counterexample](../d01_drain.rs) ends with two identical `Drained` reports. Retiring the rejected declaration leaves the older fill able to submit its first read. Also, trace v1 establishes a FLUSH frontier only when the caller admits its parent. It cannot reconstruct order lost **before** admission. The existing [oracle](../../../../../docs/contracts/oracle-v1.md) still checks actual applied effects when given the corresponding lower history.

## Experimental contract

One target, one stop cycle, one initially valid slot, separate byte-sized request and blocker IDs without reuse (even a rejected hit/fill declaration spends its ID), one previously admitted origin writer, one held mutation and one FLUSH ordered behind both. No ordering is imposed on unrelated handles. The prior writer is an ordering obligation, not a test of overlapping hit eligibility before the stop. The byte projection uses disjoint positions for that writer and the discard. Each [gate](gate.rs) step is a proposed indivisible decision. No waiting occurs inside a step. The test driver supplies attempts and independent completion inputs. An accepted send denotes one call at this boundary. An unsuccessful attempt (`Wait`) emits no requested call or reply. It does not promise a later retry.

| Point | Required behavior |
| --- | --- |
| Admission | Give a hit or fill one right by parent ID. A source terminal can advance the same fill to its store stage, never create a new parent. The cache child terminal input denotes actual, successful completion. An unsignalled or untrusted terminal stays absent. Revoke acts on that ID. |
| Reservation | Check the right and register the child together. An SSD reservation already owns the slot, shared for hits and exclusive for a store. If the stop wins before send, the reservation needs a confirmed unsent withdrawal. After send, only its matching terminal retires it. |
| Stop | A blocker, the held change, or management exit closes hit/fill admission and removes issuing and publication rights. The old read may not publish later even if its terminal arrives after the stop. Blocking reasons may precede the management request. A repeated release of a blocker cannot remove another blocker. Existing caller deliveries are immutable. Cancellation requests do not complete children. |
| Reclaim and transfer | Reclaim the slot only after its last user. Also wait for all other reservations, children, the origin writer and each independent blocker before claiming the change. Never wait for that change itself or its dependent FLUSH. |
| Interrupt | Cancellation, deadline or management exit before the irreversible claim gives one local reply. After claim, even before lower submission, the original owner must continue exactly once and preserve the actual result. Missing evidence never refunds the claim. A later blocker still prevents re-entry. |
| FLUSH | Only a definitive local withdrawal or the mutation's lower terminal can release the FLUSH, and the earlier writer still has to finish. Applied changes remain relevant even when the lower result reports zero bytes. |
| Cold entry | Require external revalidation, a live service, all blockers clear, no child or reservation outstanding, the slot reclaimed, the reply settled and FLUSH completed. The empty slot requires a new fill. Old IDs do not regain authority. An exit can leave the cache off indefinitely. Re-entry consumes the one recovery opportunity. The final fresh fill/hit checks ID separation and empty-cache behavior only. |

The writer and dependent FLUSH have separate progress paths. Cache publication here models permission to expose an old result, not a read buffer, fallback or a new freshness algorithm. The revalidation input is an assumption about the same target and ownership, not an identity checker. No retry, unbounded wait recovery, real clock, simultaneous kernel execution, second management mutation, teardown owner, power-loss hardware or DMA proof follows.

## Independent checks

[The monitor](oracle.rs) reads only the sequence of external commands and their observed effects. It reconstructs outstanding obligations by ID and history, including the parent's original admission. It has no gate fields, controller counters, fault selector or shared release predicate. [The tests](mod.rs) drive the same inputs through normal and intentionally faulty candidates and require the first wrong effect to be identified. They also require successful publication, forwarding, replies and restart when their prerequisites exist. A controller that simply denies everything fails.

- The exact earlier F06 prefixes are reused. Only a send by the tested controller adds a source read. An additional test puts a delayed terminal between stop and cold entry to catch resurrection of an older parent.
- Stop is inserted at every boundary of a hit and a two-stage fill. The six independent releases are two reader terminals, one unsent withdrawal, one writer terminal and two blocker releases. All 720 permutations run with no interruption, or with each of three interruptions at 11 positions. The 24,480 schedules cover this product of choices only.
- In a separate replay, the harness projects the actually admitted origin calls into F06. The first byte is written, then a two-byte discard is applied fully or partially in the forwarding cases. Error and cancellation both report zero in the partial case. Omitting the applied discard from persistence must fail at FLUSH. Deliberately admitting FLUSH too early instead hides that dependency from D07, and the earlier history check must reject it. No device is accessed.

From the repository root, run:

```text
cargo test --offline --locked -p cache-model --test replay_contract d01_stop:: -- --nocapture --test-threads=1
```

## Reusing IDs across independent stops

[The second experiment](rounds.rs) reuses the same child transitions. It stamps each attempt **before** submission and admits a new generation only after the previous one has settled. The first fixture starts warm. Every later generation starts without a visible value. Parent IDs are retired for one generation, including denied declarations. The same numeric ID in another generation is a different authority. One physical slot can be reused only after its owners terminate. A duplicate notification after a restart represents a previously completed operation, never a real child still using memory.

- Each generation begins with two earlier, independent origin writers owing a send and a terminal each. These may progress during the stop. As in the first experiment their data is disjoint from the cached range. Admission of new overlapping writers is outside this model.
- The caller may order an independent FLUSH after the two writers and before any hold. Even with no holds, this obligation blocks cold re-entry until its successful terminal. When the caller requested no synchronization the fixture inserts none. Re-entry always requires an explicit fresh check. Each of up to two holds reserves both a management operation and its dependent FLUSH. The ordering comes from caller arrival, even with reversed numeric IDs. A transfer claim needs both writers, the cache drain, released reasons and all **earlier** FLUSH terminals. A locally withdrawn change never forwards. The FLUSH following it still waits for its own predecessors. A lower terminal can release a FLUSH before the caller collects the reply. The end of a FLUSH is an input, including its actual status.
- Local interruption before claim determines one later reply. Exit leaves irrevocably owned work with the original owner. Reconnection only prepares the next cold generation. A fresh external check is required. This is an experimental extension of the single-stop fixture’s permanent exit, not a change to the product contract. Ordinary origin progress and admission of cache work remain independent.
- A failed cache child is a witnessed terminal. A missing one is not. Cache failure, unsuccessful synchronization or exhaustion of the two reason records (including retired IDs) latches this fixture off. A third reason closes admission without allocating another record. Already owned calls and replies still have to finish. A generation counter at 255 cannot wrap. These are logical limits, not evidence of allocation or timing guarantees in a kernel.
- The [history check](rounds/history.rs) derives the generation from acknowledged boundaries and reconstructs the ordered predecessor set from accepted holds, writer receipts and FLUSH results. It projects the first closure and actual child events into the original lease checker. It cannot see the [candidate](rounds/control.rs) state. Silent changes caused by old notifications are tested by trying the operation they would wrongly enable.
- Four two-step chains represent hit terminals, fill obligations, writer terminals and reason releases in a second generation. All 2,520 interleavings preserve the order **within** each chain. All eight single-omission controls stop early. This is a finite schedule, with explicit attempts, not a fairness or general liveness proof.

Run `cargo test --offline --locked -p cache-model --test replay_contract d01_stop::rounds::` to select this extension. No original D02 trace, actual disk status, crash durability guarantee or Windows acceptance is implied.

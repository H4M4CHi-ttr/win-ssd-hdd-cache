//! No hardware. These fixtures deliberately differ from the C++ decoder tests.
use super::*;
use crate::common::{archive, frames, set32, set64};

fn encode(rows: &[Row]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|x| x.to_le_bytes())
        .collect()
}
fn history(query: u32) -> Vec<u8> {
    let mut f = frames();
    let mut drain = f[1][..144].to_vec();
    for (i, major) in [0, 14, 18, 2].into_iter().cycle().take(12).enumerate() {
        let mut req = [0; 96];
        let mut end = [0; 96];
        let id = (i + 1) as u64;
        set64(&mut req, 0, 2 * id - 2);
        set64(&mut end, 0, 2 * id - 1);
        set64(&mut req, 8, id);
        set64(&mut end, 8, id);
        set32(&mut req, 16, 1);
        set32(&mut end, 16, 2);
        set32(&mut req, 24, major);
        if major == 14 {
            set32(&mut req, 36, 1);
            set32(&mut req, 44, query);
        }
        if major == 18 {
            set32(&mut end, 64, 0xc0000010);
        }
        drain.extend(req);
        drain.extend(end);
    }
    // The v1 wire accepts at most sixteen records per drain.
    let mut tail = f[1][..144].to_vec();
    tail.extend(drain.split_off(144 + 16 * 96));
    set32(&mut drain, 16, 144 + 16 * 96);
    set32(&mut drain, 24, 16);
    set32(&mut tail, 16, 144 + 8 * 96);
    set32(&mut tail, 24, 8);
    f[1] = drain;
    f.insert(2, tail);
    for (i, frame) in f.iter_mut().enumerate().skip(1) {
        set64(frame, 48, (i + 1) as u64);
        let produced = if i == 1 { 16 } else { 24 };
        set64(frame, 80, produced);
        set64(frame, 96, produced);
    }
    archive(&f, true)
}

#[derive(Clone)]
struct Test {
    issuer: Vec<Row>,
    etw: Vec<Row>,
    native: Vec<u8>,
    stopped: Row,
    post: Row,
}
impl Test {
    fn pack(&self) -> Vec<u8> {
        let parts = [
            self.native.clone(),
            encode(&self.issuer),
            encode(&self.etw),
            encode(&[self.stopped]),
            encode(&[self.post]),
        ];
        let mut data = b"D01OP001".to_vec();
        for v in &parts {
            data.extend((v.len() as u32).to_le_bytes());
        }
        data.extend(0u32.to_le_bytes());
        for v in parts {
            data.extend(v);
        }
        data
    }
    fn check(&self) -> Check<Value> {
        analyze(self.pack().as_slice())
    }
    fn mark(&mut self, role: u64, step: u64, payload: [u64; 5]) -> u64 {
        let i = self.issuer.len() as u64 + 1;
        let t = i * 100;
        let mut r = [1, t, 70, 80, 612, 613, 7, i, role, step, 0, 0, 0, 0, 0, 0];
        r[10..15].copy_from_slice(&payload);
        self.issuer.push(r);
        r[15] = t + 1;
        self.etw.push(r);
        t
    }
    fn dispatch(&mut self, t: u64, major: u64, fo: u64, irp: u64) {
        let mut time = t + 2;
        let mut push = |op, receiver, uid, maj, handle, extra| {
            time += 1;
            self.etw.push([
                op,
                time,
                70,
                80,
                irp,
                handle,
                uid,
                receiver,
                maj,
                extra,
                if op >= 64 { 3 } else { 2 },
                0,
                0,
                0,
                0,
                0,
            ]);
        };
        if major == 0 {
            push(64, 0, 80, 0x01000020, fo, 3);
        }
        for (layer, id) in [(4, 1), (1, 2), (6, 3)] {
            push(34, layer, id, major, fo, 0);
        }
        push(52, 6, 9, 0, 0, 0);
        push(37, 2, 9, 0, 0, 0);
        push(53, 0, 9, 0, 0, 0);
        for id in [3, 2, 1] {
            push(35, 0, id, 0, 0, 0);
        }
        push(76, 0, 0, 0, 0, 0);
    }
    fn transcript() -> Self {
        let mut a = Self {
            issuer: vec![],
            etw: vec![],
            native: history(NUMBER),
            stopped: [
                0xd011, 1, 820, 0, 0, 0, 24, 0x06800305, 48, 0x02000001, 612, 613, 0, 0, 0, 0,
            ],
            post: [0xd012, 1, 7, 34, 612, 613, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        a.mark(0, 1, [1, 0, 1, 10_000_000, 1]);
        for role in 1..=3 {
            let file = role + 9;
            let t = a.mark(role, 2, [0xc0000000, 3, 3, 0x20000000, 0]);
            a.dispatch(t, 0, file, role * 2);
            a.mark(role, 3, [1, 0, 0, 0, 0]);
            a.mark(role, 4, [1, 3, 0, 0, 0]);
            a.mark(role, 5, [1, 0, 0, 0, 0]);
            let t = a.mark(role, 6, [NUMBER.into(), 12, 0, 0, 0]);
            a.dispatch(t, 14, file, role * 2 + 1);
            a.mark(role, 7, [1, 0, 12, 7, 1 + (u64::from(role == 3) << 32)]);
            if role == 2 {
                a.mark(role, 8, [2, 0, 0, 0, 0]);
                a.mark(role, 9, [1, 0, 1, 0, 0]);
                a.mark(role, 10, [1, 3, 0, 0, 0]);
                a.mark(role, 11, [0; 5]);
                a.mark(role, 12, [1, 0, 0, 0, 0]);
            }
            let t = a.mark(role, if role == 2 { 13 } else { 11 }, [0; 5]);
            for op in [65, 66] {
                a.etw.push([
                    op,
                    t + op,
                    70,
                    80,
                    op + role * 10,
                    file,
                    80,
                    0,
                    0,
                    0,
                    3,
                    0,
                    0,
                    0,
                    0,
                    0,
                ]);
            }
            a.mark(role, if role == 2 { 14 } else { 12 }, [1, 0, 0, 0, 0]);
            a.mark(role, 16, [0; 5]);
        }
        a.mark(0, 15, [0; 5]);
        a.etw.push([
            99,
            1,
            10_000_000,
            8,
            1,
            0,
            0,
            24,
            24,
            a.etw.len() as u64,
            0,
            34,
            6,
            1,
            0,
            1638400,
        ]);
        a
    }
}

#[test]
fn arrivals_are_separate_from_first_effect_and_handle_retirement() {
    let t = Test::transcript();
    let (a, _) = checked_history(&t.native).unwrap();
    recording_boundaries(&a).unwrap();
    let v = t.check().unwrap();
    assert_eq!(v["routes"].as_array().unwrap().len(), 3);
    assert_eq!(v["projection"], "ordered_dispatch");
    for a in v["routes"].as_array().unwrap() {
        assert_eq!(a["create"]["position"], "observed_after_another_call");
        assert_eq!(a["query"]["position"], "observed_after_another_call");
        assert_eq!(a["cleanup_and_close"], true);
        assert_eq!(a["first_effect"], "unknown");
    }
    assert_eq!(v["native_assignment"], "sequence_compatible_only");
    assert_eq!(v["cross_source_request_id_proven"], false);
    assert_eq!(v["effects_settled"], false);
    assert_eq!(v["routes"][1]["duplicated"], true);
    assert_eq!(v["product_qualified"], false);
}

fn held(t: &Test) {
    if let Ok(result) = t.check() {
        assert_eq!(result["projection"], "partial");
        assert_eq!(result["product_qualified"], false);
        assert_eq!(result["native_assignment"], "not_established");
    }
}
#[test]
fn stop_query_is_distinct_from_the_retired_reply() {
    let mut t = Test::transcript();
    assert_eq!(t.check().unwrap()["stop_receipt"]["version"], 1);
    t.stopped[7] = 0;
    assert_eq!(t.check().err(), Some(BAD_SESSION));
    t.stopped[12..].copy_from_slice(&[REQUIRED_FLAGS, 48, 0x0280_0001, 1]);
    assert_eq!(t.check().err(), Some(BAD_SESSION));
    t.stopped[1] = 2;
    let v = t.check().unwrap();
    assert_eq!(v["stop_receipt"]["version"], 2);
    assert_eq!(v["stop_receipt"]["query_flags"], REQUIRED_FLAGS);
    assert_eq!(v["stop_receipt"]["stop_flags"], 0);
    assert_eq!(v["projection"], "ordered_dispatch");
    assert_eq!(v["product_qualified"], false);
    for (field, invalid) in [
        (1, 3),
        (3, 1),
        (4, 1),
        (5, 1),
        (6, 0),
        (7, REQUIRED_FLAGS | 2),
        (8, 47),
        (9, 0x0200_0002),
        (9, 0x0200_0005),
        (9, 0x0200_0009),
        (10, 0),
        (11, 0),
        (12, REQUIRED_FLAGS ^ 1),
        (12, 0),
        (13, 47),
        (14, 0x0200_0003),
        (14, 0x0200_0005),
        (14, 0x0200_0009),
        (14, 1),
        (15, 0),
        (15, 2),
    ] {
        let mut bad = t.clone();
        bad.stopped[field] = invalid;
        assert_eq!(bad.check().err(), Some(BAD_SESSION), "word {field}");
    }
    t.stopped[7] = REQUIRED_FLAGS;
    assert_eq!(t.check().unwrap()["projection"], "ordered_dispatch");
    t.issuer.fill([0; 16]);
    assert!(t.check().is_err());
}

#[test]
fn unmatched_caller_session_and_early_or_missing_etw_end_are_not_usable() {
    let baseline = Test::transcript();
    for i in 0..baseline.issuer.len() {
        let mut t = baseline.clone();
        t.issuer[i][4] ^= 1;
        // The leading nonce is also bound to the stop and post receipts.
        // Later issuer rows must still agree with that first nonce.
        assert_eq!(
            t.check().err(),
            Some(if i == 0 { BAD_SESSION } else { BAD_MARK })
        );
        let mut t = baseline.clone();
        t.etw.iter_mut().filter(|r| r[0] == 1).nth(i).unwrap()[4] ^= 1;
        assert_eq!(t.check().err(), Some(BAD_LINK));
        let mut t = baseline.clone();
        t.issuer.remove(i);
        assert_eq!(t.check().err(), Some(BAD_PACKET));
    }
    for k in [0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
        let mut t = baseline.clone();
        t.stopped[k] = if t.stopped[k] == 0 { 1 } else { 0 };
        held(&t);
    }
    for k in 0..16 {
        let mut t = baseline.clone();
        let seal = t.etw.last_mut().unwrap();
        seal[k] = if seal[k] == 0 { 1 } else { 0 };
        held(&t);
    }
    for n in [0, 7, 31, 32, 100, baseline.pack().len() - 1] {
        assert_eq!(analyze(&baseline.pack()[..n]).err(), Some(BAD_PACKET));
    }
    let mut t = baseline.pack();
    t.push(1);
    assert_eq!(analyze(t.as_slice()).err(), Some(BAD_PACKET));
    let mut t = baseline.clone();
    t.native.pop();
    held(&t);
    let mut t = baseline.clone();
    t.post[2] = 8;
    held(&t);
}
#[test]
fn driver_return_missing_callback_and_wrong_entry_have_no_positive_assignment() {
    for op in [34, 35, 37, 52, 53, 64, 65, 66, 76] {
        let mut t = Test::transcript();
        let i = t.etw.iter().position(|r| r[0] == op).unwrap();
        t.etw.remove(i);
        t.etw.last_mut().unwrap()[9] -= 1;
        held(&t);
    }
    let t = Test::transcript();
    for (op, col, value) in [
        (34, 4, 999),
        (34, 5, 13),
        (34, 9, 1),
        (34, 2, 32),
        (35, 6, 42),
        (37, 7, 3),
        (37, 7, 0),
        (52, 4, 2_048),
        (53, 6, 18),
        (64, 6, 120),
        (64, 5, 0),
        (66, 5, 33),
        (76, 8, 1),
    ] {
        let mut x = t.clone();
        x.etw.iter_mut().find(|r| r[0] == op).unwrap()[col] = value;
        held(&x);
    }
    let mut x = t.clone();
    let e = x.etw.iter_mut().find(|r| r[0] == 34 && r[7] == 1).unwrap();
    e[7] = 5;
    held(&x);
    let mut x = t.clone();
    x.native = history(0x002d1084);
    held(&x);
    let mut x = t.clone();
    let w = x.etw.iter().position(|r| r[0] == 34).unwrap();
    x.etw[w + 1][1] = x.etw[w][1];
    held(&x);
    let mut x = t.clone();
    let w = x.etw.iter().position(|r| r[0] == 35).unwrap();
    x.etw.swap(w, w + 1);
    held(&x);
}
#[test]
fn an_independent_dispatch_without_p04_is_reported_without_claiming_nonpassage() {
    let mut t = Test::transcript();
    t.etw.retain(|r| {
        !(r[4] == 2 && ((r[0] == 34 && r[7] == 1) || (r[0] == 35 && r[6] == 2) || r[0] == 37))
    });
    t.etw.last_mut().unwrap()[9] -= 3;
    let v = t.check().unwrap();
    assert_eq!(v["projection"], "partial");
    assert_eq!(v["routes"][0]["create"]["position"], "no_candidate_sample");
    assert_eq!(v["routes"][0]["first_effect"], "unknown");
    assert_eq!(
        v["routes"][1]["create"]["position"],
        "observed_after_another_call"
    );
}
#[test]
fn a_copy_is_not_a_second_create_and_unknown_is_not_a_zero_grant() {
    let base = Test::transcript();
    let mut missing = base.clone();
    for r in missing
        .etw
        .iter_mut()
        .chain(missing.issuer.iter_mut())
        .filter(|r| r[0] == 1 && r[9] == 10)
    {
        r[10] = 0;
        r[11] = 0;
    }
    let value = missing.check().unwrap();
    assert_eq!(value["routes"][1]["copy_grant_recorded"], false);
    assert_eq!(value["routes"][1]["original_grant_recorded"], true);
    for (role, step, field, wrong) in [
        (2, 9, 12, 0),
        (2, 10, 11, 1),
        (1, 5, 10, 0),
        (3, 7, 14, 1),
        (1, 7, 12, 40),
        (1, 7, 13, 8),
        (2, 6, 10, 0x002d1084),
        (1, 3, 10, 0),
        (2, 4, 11, 1),
        (3, 2, 10, 0),
        (3, 2, 11, 1),
        (1, 12, 10, 0),
        (2, 14, 10, 0),
    ] {
        let mut v = base.clone();
        for r in v
            .etw
            .iter_mut()
            .chain(v.issuer.iter_mut())
            .filter(|r| r[0] == 1 && r[8] == role && r[9] == step)
        {
            r[field] = wrong;
        }
        assert_eq!(v.check().err(), Some(BAD_MARK));
    }
}
#[test]
fn a_mixed_completer_or_unobserved_gap_cannot_silently_repair_the_chain() {
    let t = Test::transcript();
    let mut x = t.clone();
    let loc = x.etw.iter().position(|r| r[0] == 37).unwrap();
    x.etw.insert(loc, x.etw[loc]);
    x.etw.last_mut().unwrap()[9] += 1;
    held(&x);
    let mut x = t.clone();
    let loc = x.etw.iter().position(|r| r[0] == 34).unwrap();
    let mut other = x.etw[loc];
    other[4] = 42;
    x.etw.insert(loc, other);
    x.etw.last_mut().unwrap()[9] += 1;
    held(&x);
    let mut x = t.clone();
    x.etw.iter_mut().find(|r| r[0] == 76).unwrap()[1] += 500;
    held(&x);
}

#[test]
fn sibling_layer_must_not_be_the_destination_of_a_returned_call() {
    let mut t = Test::transcript();
    // Move P04's return before the next class call. Keep exact call IDs
    // and monotone times. A flat module list still looks identical.
    let call = t.etw.iter().position(|r| r[0] == 34 && r[7] == 6).unwrap();
    let ret = t.etw.iter().position(|r| r[0] == 35 && r[6] == 2).unwrap();
    let row = t.etw.remove(ret);
    t.etw.insert(call, row);
    for i in call..=ret {
        t.etw[i][1] = t.etw[i - 1][1] + 1;
    }
    held(&t);
}
#[test]
fn unrelated_or_late_completion_cannot_be_bound_to_the_caller() {
    for invalid in [0, 8, 109] {
        let mut t = Test::transcript();
        t.etw.iter_mut().find(|r| r[0] == 37).unwrap()[6] = invalid;
        held(&t);
    }
    let mut t = Test::transcript();
    let pos = t.etw.iter().position(|r| r[0] == 37).unwrap();
    let end = t.etw.iter().position(|r| r[0] == 76).unwrap();
    let mut terminal = t.etw.remove(end);
    terminal[1] = t.etw[pos][1];
    t.etw.insert(pos, terminal);
    for i in pos + 1..=end {
        t.etw[i][1] = t.etw[i - 1][1] + 1;
    }
    held(&t);
}
#[test]
fn other_p04_completions_and_nonmatching_controls_prevent_a_unique_join() {
    let mut t = Test::transcript();
    let idx = t.etw.iter().position(|r| r[0] == 37 && r[4] == 3).unwrap();
    let mut background = t.etw[idx];
    background[3] += 1;
    background[4] += 123;
    t.etw.insert(idx, background);
    t.etw.last_mut().unwrap()[9] += 1;
    held(&t);
    let mut t = Test::transcript();
    // A different P04 control is compatible with the same driver major.
    let offset = 64 + 144 + 144 + 4 * 96;
    set32(&mut t.native, offset + 24, 14);
    set32(&mut t.native, offset + 36, 1);
    set32(&mut t.native, offset + 44, 0x002d1084);
    assert!(checked_history(&t.native).is_ok());
    held(&t);
}

#[test]
fn child_denial_keeps_completed_parent_windows_without_acquiring_a_child() {
    let mut t = Test::transcript();
    let pos = t
        .issuer
        .iter()
        .position(|r| r[8] == 3 && r[9] == 3)
        .unwrap();
    let when = t.issuer[pos][1];
    for r in t
        .issuer
        .iter_mut()
        .chain(t.etw.iter_mut())
        .filter(|r| r[0] == 1 && r[8] == 3 && r[9] == 3)
    {
        r[10] = 0;
        r[11] = 5;
    }
    t.issuer[pos + 1..].fill([0; 16]);
    let mut seal = t.etw.pop().unwrap();
    t.etw.retain(|r| r[1] <= when);
    seal[9] = t.etw.len() as u64;
    seal[11] = (pos + 1) as u64;
    t.etw.push(seal);
    // No success receipt may be presented for a partial actor.
    assert!(t.check().is_err());
    let mut v = t.pack();
    v.truncate(v.len() - 128);
    set32(&mut v, 24, 0);
    let report = analyze(v.as_slice()).unwrap();
    assert_eq!(report["projection"], "partial");
    assert_eq!(report["routes"].as_array().unwrap().len(), 2);
    for i in 0..2 {
        assert_eq!(report["routes"][i]["cleanup_and_close"], true);
    }
    assert_eq!(
        report["routes"][0]["create"]["position"],
        "observed_after_another_call"
    );
    assert_eq!(report["interruption"]["alias"], "partition_interface");
    assert_eq!(report["interruption"]["observed_error"], 5);
    assert_eq!(
        report["interruption"].get("refusal_by_candidate"),
        Some(&Value::Null)
    );
    let raw = issuer(encode(&t.issuer).as_slice()).unwrap();
    assert_eq!(
        raw["interruption"].get("refusal_by_candidate"),
        Some(&Value::Null)
    );
    assert_eq!(report["effects_settled"], false);
    assert_eq!(report["native_assignment"], "not_established");
    let mut damaged = v;
    let at = 32 + t.native.len() + (pos + 2) * WIDTH;
    damaged[at] = 1;
    assert!(analyze(damaged.as_slice()).is_err());
}

#[test]
fn no_partition_interface_is_a_terminal_hold_not_a_failed_open() {
    let mut t = Test::transcript();
    let idx = t.issuer.iter().position(|r| r[8] == 3).unwrap();
    t.issuer[idx][9] = 17;
    t.issuer[idx][10..].fill(0);
    assert!(issuer(encode(&t.issuer).as_slice()).is_err());
    t.issuer[idx + 1..].fill([0; 16]);
    let rep = issuer(encode(&t.issuer).as_slice()).unwrap();
    assert_eq!(rep["completed_routes"], 2);
    assert_eq!(rep["interruption"]["interface_unavailable"], true);
    assert_eq!(
        rep["interruption"].get("refusal_by_candidate"),
        Some(&Value::Null)
    );
    assert!(rep["interruption"]["observed_error"].is_null());
    assert_eq!(rep["position"], "unknown");
    t.issuer[idx][8] = 1;
    assert!(issuer(encode(&t.issuer).as_slice()).is_err());
}

fn solo_partition_dispatch() -> Test {
    let mut t = Test::transcript();
    t.etw
        .retain(|r| r[4] != 2 || !(matches!(r[0], 34 | 35) && r[6] != 1 || r[0] == 37));
    let n = t.etw.len();
    t.etw[n - 1][9] = n as u64 - 1;
    // The address on 52 is NOT evidence of the caller. Leave it as the
    // class library to make the positive depend only on the bracket.
    t
}

#[test]
fn only_a_nested_completion_is_inside_a_single_observed_call() {
    let t = solo_partition_dispatch();
    let a = t.check().unwrap();
    let c = &a["routes"][0]["create"];
    assert_eq!(c["entries"], json!(["partmgr"]));
    assert_eq!(
        c["dispatch_evidence"],
        "completion_inside_only_observed_call"
    );
    assert_eq!(c["position"], "no_candidate_sample");
    assert_eq!(c["receiver_terminal_proven"], false);
    assert_eq!(
        a["routes"][0]["query"]["dispatch_evidence"],
        "p04_nested_handoff"
    );
    assert_eq!(a["routes"][0]["first_effect"], "unknown");
    assert_eq!(a["native_assignment"], "not_established");
    for op in [52, 53] {
        for index in [2, 3] {
            let mut v = t.clone();
            v.etw.iter_mut().find(|r| r[0] == op).unwrap()[index] += 1;
            let value = v.check().unwrap();
            assert_eq!(value["routes"][0]["create"]["dispatch_evidence"], "partial");
        }
    }
    for op in [52, 53] {
        let mut late = t.clone();
        let start = late.etw.iter().position(|r| r[0] == op).unwrap();
        let end = late.etw.iter().position(|r| r[0] == 35).unwrap();
        let base = late.etw[start][1];
        late.etw[start..=end].rotate_right(1);
        for i in start..=end {
            late.etw[i][1] = base + (i - start) as u64;
        }
        let v = late.check().unwrap();
        assert_eq!(v["routes"][0]["create"]["dispatch_evidence"], "partial");
    }
    let mut short = t.clone();
    short.etw.iter_mut().find(|r| r[0] == 76).unwrap()[8] = 1;
    let b = short.check().unwrap();
    assert_eq!(b["routes"][0]["create"]["position"], "unknown");
}

#[test]
fn a_prior_sibling_is_not_an_ancestor_and_a_grant_is_not_desired_access() {
    let mut t = Test::transcript();
    let second = t.etw.iter().position(|r| r[0] == 34 && r[6] == 2).unwrap();
    for a in &mut t.etw[second..] {
        if a[4] == 2 {
            a[1] += 2
        }
    }
    let mut call = t.etw[second];
    call[1] -= 2;
    call[6] = 10;
    call[7] = 5;
    let mut end = call;
    end[0] = 35;
    end[1] += 1;
    end[5] = 0;
    end[7] = 0;
    t.etw.splice(second..second, [call, end]);
    t.etw.last_mut().unwrap()[9] += 2;
    let v = t.check().unwrap();
    let c = &v["routes"][0]["create"];
    assert_eq!(
        c["entries"],
        json!(["partmgr", "disk", "p04_dispatch", "classpnp"])
    );
    assert_eq!(c["p04_ancestors"], json!(["partmgr"]));
    assert_eq!(c["p04_direct_child"], "classpnp");
    assert_eq!(c["dispatch_evidence"], "p04_nested_handoff");
    assert_eq!(v["routes"][0]["requested_access"], 0xc0000000u32);
    assert_eq!(v["routes"][0]["granted_access"], 3);
    assert_eq!(v["routes"][1]["duplicate_granted_access"], 3);
    assert!(v["routes"][0]["candidate_desired_access"].is_null());
    assert_eq!(v["native_controls"][1]["control"], NUMBER);
    assert_eq!(v["native_controls"][1]["id"], "2");
}

#[test]
fn a_missing_create_event_retains_raw_counts_but_cannot_join() {
    let mut t = Test::transcript();
    t.etw.retain(|r| r[0] != 64 || r[4] != 2);
    t.etw.last_mut().unwrap()[9] -= 1;
    let v = t.check().unwrap();
    let r = &v["routes"][0];
    assert_eq!(r["create"]["window_samples"]["calls_on_thread"], 3);
    assert_eq!(r["create"]["window_samples"]["file_create_on_thread"], 0);
    assert_eq!(r["create"]["position"], "unknown");
    assert_eq!(r["query"]["position"], "unknown");
    assert_eq!(
        r["query"]["window_samples"]["p04_shared_entry_on_thread"],
        1
    );
    assert_eq!(v["projection"], "partial");
}

#[test]
fn file_activity_and_driver_addresses_are_independent_observations() {
    // The FileIo provider may carry a FILTER_MANAGER activity pointer.
    // Retain a real driver bracket even when that number never coincides.
    let mut t = Test::transcript();
    for r in t.etw.iter_mut().filter(|r| matches!(r[0], 64 | 76)) {
        r[4] += 700;
    }
    let v = t.check().unwrap();
    assert_eq!(v["projection"], "partial");
    assert_eq!(v["native_assignment"], "not_established");
    let r = &v["routes"][0];
    assert_eq!(r["first_effect"], "unknown");
    assert_eq!(r["create"]["position"], "unknown");
    assert_eq!(r["unassigned_p04_completions_in_calls"], 2);
    assert!(r.get("other_p04_completions_in_calls").is_none());
    let diagnostic = &r["window_only"];
    assert_eq!(diagnostic["same_driver_file_label"], true);
    assert_eq!(diagnostic["file_create"]["matching_end"], true);
    assert_eq!(diagnostic["file_create"]["same_file_label"], true);
    assert_eq!(
        diagnostic["file_create"]["same_numeric_request_label"],
        false
    );
    for op in ["create", "query"] {
        assert_eq!(diagnostic[op]["active_ancestors"], json!(["partmgr"]));
        assert_eq!(diagnostic[op]["next_observed"], "classpnp");
        assert_eq!(diagnostic[op]["tracked_callback"], true);
        assert_eq!(diagnostic[op]["bound_to_issuer_operation"], false);
    }
    let mut wrong = t.clone();
    wrong.etw.iter_mut().find(|r| r[0] == 76).unwrap()[8] = 1;
    assert_eq!(
        wrong.check().unwrap()["routes"][0]["window_only"]["file_create"]["matching_end"],
        false
    );
    let mut broken = t.clone();
    broken.etw.iter_mut().find(|r| r[0] == 35).unwrap()[6] = 1000;
    let bad = broken.check().unwrap();
    assert_eq!(
        bad["routes"][0]["window_only"]["create"]["reason"],
        "unmatched_return"
    );
    assert!(bad["routes"][0]["window_only"]["same_driver_file_label"].is_null());
    assert_eq!(
        bad["routes"][0]["window_only"]["query"]["next_observed"],
        "classpnp"
    );
}

#[test]
fn direct_dispatch_may_have_no_file_activity_or_a_different_object() {
    let mut t = Test::transcript();
    t.etw.retain(|r| !matches!(r[0], 64..=66 | 76));
    t.etw.last_mut().unwrap()[9] = t.etw.len() as u64 - 1;
    for r in t.etw.iter_mut().filter(|r| r[0] == 34 && r[4] == 3) {
        r[5] = 888;
    }
    let v = t.check().unwrap();
    let r = &v["routes"][0];
    assert_eq!(v["projection"], "partial");
    assert_eq!(r["cleanup_and_close"], false);
    assert!(r["window_only"]["file_create"].is_null());
    assert_eq!(r["window_only"]["same_driver_file_label"], false);
    assert_eq!(r["window_only"]["query"]["tracked_callback"], true);
    assert_eq!(r["query"]["position"], "unknown");
    // A second candidate of the same major on the issuer thread revokes
    // even the independent driver observation.
    let idx = t.etw.iter().position(|r| r[0] == 34).unwrap();
    let mut other = t.etw[idx];
    other[4] += 1000;
    t.etw.insert(idx, other);
    t.etw.last_mut().unwrap()[9] += 1;
    let v = t.check().unwrap();
    assert!(v["routes"][0]["window_only"]["create"]["active_ancestors"].is_null());
}

// A raw system logger may report no issuer for *all* driver events.
// Keep clock samples for inspection without binding them to the caller.
#[test]
fn missing_sender_is_diagnostic_even_with_unambiguous_matching_labels() {
    let mut t = Test::transcript();
    for r in &mut t.etw {
        if matches!(r[0], 34 | 35 | 37 | 52 | 53) {
            r[2..4].fill(u64::from(u32::MAX));
        }
    }
    for row in t.etw.iter_mut().filter(|r| r[0] == 34 && r[4] == 3) {
        row[5] = 99;
    }
    // Return times tie in one sample. Never recover an order from row order.
    let first = t.etw.iter().position(|r| r[0] == 35 && r[4] == 3).unwrap();
    t.etw[first + 1][1] = t.etw[first][1];
    let v = t.check().unwrap();
    let outer = &v["routes"][0];
    assert_eq!(outer["query"]["position"], "unknown");
    assert!(!outer["cleanup_and_close"].as_bool().unwrap());
    assert_eq!(
        outer["window_only"]["query"]["reason"],
        "no_matching_dispatch"
    );
    let s = &outer["unattributed_intervals"];
    assert_eq!(s["bound_to_issuer_operation"], false);
    assert_eq!(s["query"]["major_calls"], 3);
    assert_eq!(s["query"]["all_ones_sender"], 3);
    assert_eq!(s["query"]["p04_entries"], 1);
    assert_eq!(
        s["query"]["bracket"]["entries"],
        json!(["partmgr", "p04_dispatch", "classpnp"])
    );
    assert_eq!(s["query"]["bracket"]["tied_returns"], true);
    assert_eq!(s["query"]["bracket"]["same_label_as_create"], false);
    assert_eq!(s["file_cleanup_close_sample"], true);
    assert_eq!(v["projection"], "partial");
    assert_eq!(v["native_assignment"], "not_established");
    assert_eq!(v["cross_source_request_id_proven"], false);
    assert_eq!(v["product_qualified"], false);
    let mut reversed = t.clone();
    reversed.etw.swap(first, first + 1);
    assert_eq!(
        reversed.check().unwrap()["routes"][0]["unattributed_intervals"],
        *s
    );
    // Contradictions must suppress even the unassigned bracket.
    for (op, id, field, bad) in [
        (34, 1, 3, 80),
        (34, 1, 4, 400),
        (34, 1, 5, 0),
        (34, 1, 8, 0),
        (34, 2, 6, 1),
        (34, 2, 1, 603),
        (34, 2, 1, 601),
        (34, 3, 7, 1),
        (35, 1, 1, 605),
        (35, 2, 6, 42),
        (35, 1, 1, 608),
        (37, 9, 7, 6),
        (37, 9, 6, 77),
        (52, 9, 4, 88),
        (53, 9, 1, 603),
    ] {
        let mut bad_input = t.clone();
        let r = bad_input
            .etw
            .iter_mut()
            .find(|r| r[4] == 3 && r[0] == op && r[6] == id)
            .unwrap();
        r[field] = bad;
        let report = bad_input.check().unwrap();
        assert!(
            report["routes"][0]["unattributed_intervals"]["query"]["bracket"].is_null(),
            "op {op} id {id} field {field}"
        );
        assert_eq!(report["projection"], "partial");
    }
    let mut rival = t.clone();
    let mut extra = rival.etw[first];
    extra[0] = 34;
    extra[4] = 902;
    extra[8] = 14;
    extra[5] = 99;
    extra[7] = 6;
    rival.etw.insert(first, extra);
    rival.etw.last_mut().unwrap()[9] += 1;
    let report = rival.check().unwrap();
    assert_eq!(
        report["routes"][0]["unattributed_intervals"]["query"]["major_calls"],
        4
    );
    assert!(report["routes"][0]["unattributed_intervals"]["query"]["bracket"].is_null());
    let mut early = t.clone();
    early
        .etw
        .iter_mut()
        .find(|r| r[0] == 65 && r[5] == 11)
        .unwrap()[1] = 2104;
    assert_eq!(
        early.check().unwrap()["routes"][1]["unattributed_intervals"]["file_cleanup_close_sample"],
        false
    );
}

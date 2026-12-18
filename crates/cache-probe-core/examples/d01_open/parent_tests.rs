use super::*;
use serde_json::Value;

fn sample() -> Value {
    json!({
    "schema":1, "scope":[11,12,21,22,31,41,42,1], "guard":501,
    "devices":[[1,31,"filesystem",101],[2,31,"candidate",102],[3,31,"disk",103]],
    "p04":[2,102,3,113],
    "sites":[[122,"device",0],[123,"share",1]],"delivery":"from_manager",
    "events":[
        [1,42,{"issue":[41,91,0xc0000000u32,3,3,0x20000000]}],
        [2,42,{"bind":[72,52,81,0xc0000000u32,0,3]}],
        [3,42,{"check":["device",122,52,81,0,3,1,2,0]}],
        [4,42,{"send":[0,1,72,52,0,91,111]}],
        [5,42,{"enter":[1,101,72,52,0,91]}],
        [6,42,{"check":["share",123,52,81,1,2,1,2,0]}],
        [7,42,{"send":[1,2,72,52,0,92,112]}],
        [8,42,{"enter":[2,102,72,52,0,92]}],
        [9,42,{"send":[2,3,72,52,0,93,113]}],
        [10,42,{"enter":[3,103,72,52,0,93]}],
        [11,42,{"consume":[3,72,52,0,1]}],
        [12,42,{"unwind":[3,72,113,0]}],
        [13,42,{"unwind":[2,72,112,0]}],
        [14,42,{"unwind":[1,72,111,0]}],
        [15,42,{"terminal":[72,52,0,1]}],
        [16,42,{"dispatch_return":[3,0]}],
        [17,42,{"dispatch_return":[2,0]}],
        [18,42,{"dispatch_return":[1,0]}],
        [19,42,{"sys_return":[41,91,44,0,1]}],
        [20,77,{"held_file":[41,44,52,3,103]}],
        [21,42,{"closed":[41,44,104,105]}]
    ]})
}

fn actor() -> Vec<u8> {
    let s = include_str!("../../../../experiments/d01-direct-open/parent-fixture.hex").trim();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn run(doc: Value) -> Result<Value, &'static str> {
    let mut bytes = actor();
    bytes.extend(serde_json::to_vec(&doc).unwrap());
    inspect(&bytes[..])
}

fn renumber(rows: &mut [Value]) {
    for (i, v) in rows.iter_mut().enumerate() {
        v[0] = json!(i + 1);
    }
}

#[test]
fn lifetime_is_not_grant_or_veto_proof() {
    let result = run(sample()).unwrap();
    assert_eq!(result["first"], "filesystem");
    assert_eq!(result["path"], json!(["filesystem", "candidate", "disk"]));
    assert_eq!(result["decision_sites"], json!(["device", "share"]));
    assert_eq!(result["added_before_candidate"], 1);
    assert_eq!(
        result["access_changes"],
        json!([["device", "earlier", 1], ["share", "earlier", 0]])
    );
    assert_eq!(result["actual_rw"], true);
    assert_eq!(result["handle_bound"], true);
    assert_eq!(result["candidate"], "observed");
    assert_eq!(result["qualified"], false);
    assert_eq!(result["can_veto"], Value::Null);
    assert_eq!(result["first_effect"], Value::Null);
    let s = result.to_string();
    for k in [
        "pid",
        "tid",
        "slot",
        "handle_value",
        "irp",
        "file_object",
        "boot",
        "session",
    ] {
        assert!(!s.contains(k));
    }
}

#[test]
fn first_missing_does_not_cancel_a_successful_handle_match() {
    let mut d = sample();
    d["delivery"] = json!("prefix_unknown");
    let result = run(d).unwrap();
    assert_eq!(result["first"], Value::Null);
    assert_eq!(result["candidate"], "observed");
    assert_eq!(result["handle_bound"], true);
    let mut d = sample();
    let ev = d["events"].as_array_mut().unwrap();
    ev.drain(2..3); // no device decision recorded
    ev.remove(4); // no share check either
    renumber(ev);
    let result = run(d).unwrap();
    assert_eq!(result["decision_sites"], json!([]));
    assert_eq!(result["added_before_candidate"], Value::Null);
    assert_eq!(result["handle_bound"], true);
    let mut d = sample();
    let ev = d["events"].as_array_mut().unwrap();
    ev.remove(5);
    ev.remove(2);
    ev[1][2]["bind"] = json!([72, 52, 0, 0, 0, 0]);
    renumber(ev);
    let report = run(d).unwrap();
    assert_eq!(report["handle_bound"], true);
    assert_eq!(report["added_before_candidate"], Value::Null);
}

#[test]
fn local_requires_positive_consumption_and_an_unbroken_prefix() {
    let mut d = sample();
    let ev = d["events"].as_array_mut().unwrap();
    ev.drain(6..10);
    ev[6][2]["consume"][0] = json!(1);
    ev.drain(7..9);
    ev.drain(9..11);
    renumber(ev);
    assert_eq!(run(d.clone()).unwrap()["candidate"], "outside_this_create");
    let local = run(d.clone()).unwrap();
    assert_eq!(local["access_changes"][0][1], "not_applicable");
    assert_eq!(local["added_before_candidate"], Value::Null);
    let mut switched = d.clone();
    switched["events"][7][1] = json!(97);
    assert!(run(switched).is_err());
    d["delivery"] = json!("prefix_unknown");
    assert_eq!(run(d.clone()).unwrap()["candidate"], "unknown");
    let ev = d["events"].as_array_mut().unwrap();
    ev.remove(6);
    renumber(ev);
    assert!(run(d).is_err());
}

#[test]
fn pending_and_completion_on_another_thread() {
    let mut d = sample();
    let ev = d["events"].as_array_mut().unwrap();
    for row in &mut ev[10..15] {
        row[1] = json!(93);
    }
    for row in &mut ev[15..18] {
        row[2]["dispatch_return"][1] = json!(0x103);
    }
    ev[10..18].rotate_right(3);
    renumber(ev);
    let r = run(d.clone()).unwrap();
    assert_eq!(r["pending_returns"], 3);
    assert_eq!(r["handle_bound"], true);
    d["events"][10][2]["dispatch_return"][1] = json!(0);
    assert!(run(d).is_err());
}

#[test]
fn identity_scope_dispatch_and_lifetime_faults_are_held() {
    let paths = [
        ("/scope/2", 22),
        ("/scope/3", 99),
        ("/devices/1/1", 32),
        ("/guard", 52),
        ("/events/0/1", 41),
        ("/events/0/2/issue/0", 42),
        ("/events/1/2/bind/0", 0),
        ("/events/1/2/bind/3", 1),
        ("/events/1/2/bind/3", 0x40000000),
        ("/events/1/2/bind/5", 1),
        ("/events/2/2/check/3", 82),
        ("/events/2/2/check/6", 0),
        ("/events/5/2/check/6", 3),
        ("/events/6/2/send/0", 0),
        ("/events/6/2/send/2", 73),
        ("/events/6/2/send/4", 14),
        ("/events/7/2/enter/1", 999),
        ("/events/7/2/enter/5", 999),
        ("/events/6/2/send/6", 0),
        ("/events/2/2/check/1", 123),
        ("/events/2/1", 43),
        ("/events/12/2/unwind/2", 404),
        ("/sites/0/2", 2),
        ("/events/7/2/enter/3", 501),
        ("/events/8/0", 20),
        ("/events/9/2/enter/2", 121),
        ("/events/10/2/consume/3", 259),
        ("/events/11/2/unwind/0", 2),
        ("/events/12/2/unwind/1", 11),
        ("/events/14/2/terminal/3", 2),
        ("/events/15/1", 93),
        ("/events/18/2/sys_return/1", 90),
        ("/events/18/2/sys_return/2", 45),
        ("/events/19/2/held_file/0", 99),
        ("/events/19/2/held_file/2", 501),
        ("/events/19/2/held_file/3", 7),
        ("/events/19/2/held_file/4", 104),
        ("/events/20/2/closed/1", 45),
        ("/events/20/2/closed/3", 103),
    ];
    for (path, x) in paths {
        let mut d = sample();
        *d.pointer_mut(path).unwrap() = json!(x);
        assert!(run(d).is_err(), "{path}");
    }
    for index in [0, 1, 3, 4, 6, 7, 10, 11, 14, 15, 18, 19, 20] {
        let mut d = sample();
        let ev = d["events"].as_array_mut().unwrap();
        ev.remove(index);
        renumber(ev);
        assert!(run(d).is_err(), "missing {index}");
    }
}

#[test]
fn malformed_or_ambiguous_feeds_never_bind() {
    let mut d = sample();
    d["extra"] = json!(1);
    assert!(run(d).is_err());
    for index in [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
    ] {
        let mut a = actor();
        a[8 * index..8 * index + 8].fill(0);
        a.extend(serde_json::to_vec(&sample()).unwrap());
        assert!(inspect(&a[..]).is_err(), "wrong issuer word {index}");
    }
    let mut d = sample();
    let ev = d["events"].as_array_mut().unwrap();
    ev.insert(5, json!([1,42,{"ioctl":[72,52]}]));
    renumber(ev);
    assert!(run(d).is_err());
    assert!(inspect(&vec![0; 131073][..]).is_err());
}

#[test]
fn ambiguous_slot_or_reused_node_and_spurious_permission_are_held() {
    // Both dispatch and completion can agree with one another and still
    // disagree with the fixed unarmed image + installed lower device.
    for wrong in [0, 112, 129] {
        let mut d = sample();
        d["events"][8][2]["send"][6] = json!(wrong);
        d["events"][11][2]["unwind"][2] = json!(wrong);
        assert!(run(d).is_err());
    }
    for (idx, wrong) in [(0, 1), (1, 101), (2, 1), (3, 102)] {
        let mut d = sample();
        d["p04"][idx] = json!(wrong);
        assert!(run(d).is_err());
    }
    let mut d = sample();
    let ev = d["events"].as_array_mut().unwrap();
    ev.drain(8..10);
    ev[8][2]["consume"][0] = json!(2);
    ev.remove(9);
    ev.remove(12);
    renumber(ev);
    assert!(
        run(d).is_err(),
        "successful local completion at passive P04"
    );
    let mut d = sample();
    d["events"][6][2]["send"][5] = json!(91);
    d["events"][7][2]["enter"][5] = json!(91);
    assert!(run(d).is_err());
    let mut d = sample();
    d["events"][5][2]["check"] = json!(["share", 123, 52, 81, 1, 2, 3, 0, 0]);
    assert!(run(d).is_err());
    let mut d = sample();
    d["sites"]
        .as_array_mut()
        .unwrap()
        .push(json!([122, "device", 0]));
    assert!(run(d).is_err());
    let mut d = sample();
    d["devices"][2][2] = json!("candidate");
    assert!(run(d).is_err());
}

#[test]
fn known_rights_without_a_transition_do_not_identify_a_new_grant() {
    let mut d = sample();
    d["events"][1][2]["bind"] = json!([72, 52, 81, 0xc0000000u32, 1, 2]);
    d["events"][2][2]["check"] = json!(["device", 122, 52, 81, 1, 2, 1, 2, 0]);
    let report = run(d).unwrap();
    assert_eq!(report["added_before_candidate"], 0);
    assert_eq!(report["first_effect"], Value::Null);
}

#[test]
fn active_p04_never_grants_rights_or_rewrites_the_lower_return() {
    for i in [15, 16] {
        let mut d = sample();
        d["events"][i][2]["dispatch_return"][1] = json!(0x103);
        assert!(run(d).is_err(), "changed return {i}");
    }
    let mut d = sample();
    d["sites"]
        .as_array_mut()
        .unwrap()
        .push(json!([124, "device", 2]));
    let rows = d["events"].as_array_mut().unwrap();
    rows.insert(8, json!([0,42,{"check":["device",124,52,81,1,2,3,0,0]}]));
    renumber(rows);
    assert!(run(d).is_err());
}

#[test]
fn rights_outside_the_mapped_request_or_real_grant_are_held() {
    for extra in [0x10000, 0x80] {
        let mut d = sample();
        d["events"][1][2]["bind"] = json!([72, 52, 81, 0x12019f, 0, 3 | extra]);
        d["events"][2][2]["check"] = json!(["device", 122, 52, 81, 0, 3 | extra, 1 | extra, 2, 0]);
        d["events"][5][2]["check"] = json!(["share", 123, 52, 81, 1 | extra, 2, 1 | extra, 2, 0]);
        assert!(run(d).is_err());
    }
}

#[test]
fn unwinding_without_a_continuous_completion_thread_is_not_a_witness() {
    for pos in 10..=14 {
        let mut d = sample();
        d["events"][pos][1] = json!(82);
        assert!(run(d).is_err(), "thread changed in unwinding {pos}");
    }
}

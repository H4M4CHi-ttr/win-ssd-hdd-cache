//! One metadata-only guest receipt. No cross-boot join, device path or grant.
//! The caller verifies the actual file digest, operator and recovery ledger.
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;

const BAD: &str = "D01_OPEN_TOPOLOGY";
const LIMIT: u64 = 65_536;
const PROGRAM: &str = "15E49468FA8BC9AC840F6433B182C180CC1293E8DDB3D7E26B062E5EB2717F70";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Receipt {
    case: String,
    done: bool,
    before: bool,
    after: bool,
    boot_ticks: u64,
    #[serde(rename = "Error")]
    _null_error: (),
    phase: String,
    disk: u32,
    #[serde(rename = "OS")]
    os: u32,
    #[serde(rename = "MBR")]
    mbr: bool,
    partition: bool,
    #[serde(rename = "NTFS")]
    ntfs: bool,
    offset: u64,
    length: u64,
    attempts: [String; 4],
    started: bool,
    exited: bool,
    timed_out: bool,
    exit_code: i32,
    stdout: String,
    stderr: String,
    digest: String,
    read_checks: u32,
    serial_bytes: u32,
    before_number: i32,
    after_number: i32,
    confirmed: bool,
    detached: bool,
    start_utc: String,
    end_utc: String,
}

impl Receipt {
    fn completed(&self) -> bool {
        // Wall-clock strings are retained by the caller. They do not
        // establish call order, identity, or the supervisory deadline.
        self.case == "topology-only1"
            && self.digest == PROGRAM
            && self.phase == "post"
            && self.done
            && self.before
            && self.after
            && self.confirmed
            && self.detached
            && self.boot_ticks > 0
            && (self.disk, self.os, self.read_checks) == (1, 0, 2)
            && matches!(self.serial_bytes, 14 | 36)
            && matches!(self.before_number, -1 | 0)
            && self.after_number == 0
            && self.mbr
            && self.partition
            && self.ntfs
            && (self.offset, self.length) == (1 << 20, 65_011_712)
            && self.attempts == ["mbr", "partition", "format", "metadata"]
            && self.started
            && self.exited
            && !self.timed_out
            && self.exit_code == 4
            && !self.start_utc.trim().is_empty()
            && !self.end_utc.trim().is_empty()
            && self.stderr.is_empty()
    }
}

fn diagnostic(line: &str) -> Option<Value> {
    let mut fields = line
        .strip_suffix("\r\n")?
        .strip_prefix("D01_TOPOLOGY_V1 ")?
        .split(' ');
    let mut count = |key: &str| {
        let text = fields.next()?.strip_prefix(key)?;
        let n = text.parse::<u16>().ok()?;
        (n < 128 && n.to_string() == text).then_some(n)
    };
    let returned = count("returned=")?;
    let removed = count("removed=")?;
    let inactive = count("inactive=")?;
    let disk = count("disk_node=")?;
    let other = count("other_parent=")?;
    let direct = count("direct=")?;
    if direct > 1 || returned != removed + inactive + disk + other + direct {
        return None;
    }
    let hint = fields.next()?.strip_prefix("flt_name_only=")?;
    if fields.next().is_some()
        || !matches!(
            hint,
            "no_exact_name" | "ambiguous" | "detached" | "raw" | "ntfs" | "other" | "unknown"
        )
    {
        return None;
    }
    let selection = match (returned, direct) {
        (0, _) => "empty_present_set",
        (_, 0) => "no_direct_match",
        _ => "direct_candidate_only",
    };
    Some(json!({
        "schema":"d01-open-topology-1",
        "partition":{"returned":returned,"removed":removed,"inactive":inactive,
            "disk_node":disk,"other_parent":other,"direct":direct,"selection":selection},
        "flt_name_only":hint,
        "partition_path_absence":"unproven",
        "can_issue_child_open":false,"operation_bound":false,
        "first_effect":"unknown","product_qualified":false
    }))
}

pub(super) fn inspect(input: impl Read) -> Result<Value, &'static str> {
    let mut bytes = Vec::new();
    input
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| BAD)?;
    if bytes.len() as u64 > LIMIT || !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(BAD);
    }
    let r: Receipt = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
    if !r.completed() {
        return Err(BAD);
    }
    diagnostic(&r.stdout).ok_or(BAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_guest_object_yields_diagnostics() {
        // Synthetic receipt, not a hardware observation. The diagnostic
        // process can return 4 even when the name comparison was unavailable.
        let sample = json!({
            "Case":"topology-only1","Done":true,"Before":true,"After":true,"BootTicks":1,
            "Error":null,"Phase":"post","Disk":1,"OS":0,"MBR":true,"Partition":true,
            "NTFS":true,"Offset":1048576,"Length":65011712,
            "Attempts":["mbr","partition","format","metadata"],
            "Started":true,"Exited":true,"TimedOut":false,"ExitCode":4,
            "Stdout":line("0","0","0","0","unknown"),"Stderr":"","Digest":PROGRAM,
            "ReadChecks":2,"SerialBytes":36,"BeforeNumber":0,"AfterNumber":0,
            "Confirmed":true,"Detached":true,"StartUtc":"2026-01-01T00:00:00.0000000Z",
            "EndUtc":"2026-01-01T00:00:00.1000000Z"
        });
        let parse = |v: &Value| inspect(v.to_string().as_bytes());
        let accepted = parse(&sample).unwrap();
        assert_eq!(accepted["partition"]["selection"], "empty_present_set");
        assert_eq!(accepted["flt_name_only"], "unknown");
        for k in sample.as_object().unwrap().keys() {
            let mut v = sample.clone();
            v.as_object_mut().unwrap().remove(k);
            assert_eq!(parse(&v), Err(BAD), "missing {k}");
        }
        for (k, bad) in [
            ("Confirmed", json!(false)),
            ("TimedOut", json!(true)),
            ("Digest", json!("unverified")),
            ("ExitCode", json!(0)),
            ("Disk", json!(0)),
            ("AfterNumber", json!(1)),
            ("Detached", json!(false)),
            (
                "Attempts",
                json!(["mbr", "format", "partition", "metadata"]),
            ),
            ("Error", json!({"At":"post"})),
            ("Stdout", json!("")),
        ] {
            let mut v = sample.clone();
            v[k] = bad;
            assert_eq!(parse(&v), Err(BAD), "{k}");
        }
        let raw = sample.to_string();
        let duplicate = format!("{{\"Done\":true,{}", &raw[1..]);
        assert_eq!(inspect(duplicate.as_bytes()), Err(BAD));
        assert_eq!(inspect(format!("{raw}{raw}").as_bytes()), Err(BAD));
        let mut padded = raw.into_bytes();
        padded.resize(65_536, b' ');
        assert_eq!(inspect(&padded[..]).unwrap(), accepted);
        padded.push(b' ');
        assert_eq!(inspect(&padded[..]), Err(BAD));
        // serde also supports structs in declaration order as sequences.
        // No Windows receipt producer in this experiment uses that shape.
        let order = "Case Done Before After BootTicks Error Phase Disk OS MBR Partition NTFS Offset Length Attempts Started Exited TimedOut ExitCode Stdout Stderr Digest ReadChecks SerialBytes BeforeNumber AfterNumber Confirmed Detached StartUtc EndUtc";
        let array = Value::Array(
            order
                .split_whitespace()
                .map(|k| sample[k].clone())
                .collect(),
        );
        assert_eq!(parse(&array), Err(BAD));
    }

    fn line(n: &str, same: &str, other: &str, direct: &str, hint: &str) -> String {
        format!(
            "D01_TOPOLOGY_V1 returned={n} removed=0 inactive=0 disk_node={same} other_parent={other} direct={direct} flt_name_only={hint}\r\n"
        )
    }

    #[test]
    fn names_never_fill_a_missing_child_or_authorize_an_open() {
        for (n, same, other, child, selection) in [
            ("0", "0", "0", "0", "empty_present_set"),
            ("1", "1", "0", "0", "no_direct_match"),
            ("1", "0", "1", "0", "no_direct_match"),
            ("1", "0", "0", "1", "direct_candidate_only"),
        ] {
            for hint in [
                "no_exact_name",
                "raw",
                "ntfs",
                "other",
                "unknown",
                "ambiguous",
                "detached",
            ] {
                let out = diagnostic(&line(n, same, other, child, hint)).unwrap();
                assert_eq!(out["partition"]["selection"], selection);
                assert_eq!(out["flt_name_only"], hint);
                assert_eq!(out["partition_path_absence"], "unproven");
                assert_eq!(out["can_issue_child_open"], false);
                assert_eq!(out["operation_bound"], false);
                assert_eq!(out["product_qualified"], false);
                assert_eq!(out["first_effect"], "unknown");
            }
        }
    }

    #[test]
    fn contradictions_and_ambiguous_or_noncanonical_counts_are_held() {
        let clean = line("0", "0", "0", "0", "unknown");
        for bad in [
            line("1", "0", "0", "0", "raw"),
            line("2", "0", "0", "2", "raw"),
            line("0", "0", "0", "1", "raw"),
            line("128", "127", "0", "1", "ntfs"),
            line("01", "1", "0", "0", "ntfs"),
            line("+1", "1", "0", "0", "ntfs"),
            line("1", "0", "1", "0", "bound"),
            clean.replace("inactive", "removed"),
            clean.repeat(2),
            clean.trim_end().to_owned(),
        ] {
            assert!(diagnostic(&bad).is_none());
        }
    }
}

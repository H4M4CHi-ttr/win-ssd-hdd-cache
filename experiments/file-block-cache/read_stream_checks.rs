use super::*;
use crate::cache::read_stream;
use std::ffi::OsString;
use std::io::Cursor;

const SCRATCH: &str = "buffered-reader.tmp";

#[path = "cold_restart_checks.rs"]
mod cold_restart_checks;

#[test]
fn try_cache_off_acknowledges_idle_storage_and_keeps_restart_cold() -> io::Result<()> {
    let (images, expected) = fixture()?;
    let (result, output) = invoke(
        &images,
        &["--serve", "--background-fill", "--allow-cold-restart"],
        b"READ 0 1\nWAIT-FILL\nREAD 0 1\nTRY-CACHE-OFF\nREAD 0 1\nTRY-CACHE-OFF\nCACHE-ON\nREAD 0 1\nWAIT-FILL\nREAD 0 1\nQUIT\n",
    );
    result?;
    let rows = frames(&output);
    assert_eq!(rows.len(), 12);
    for i in [4, 6] {
        assert_eq!(rows[i], serde_json::json!({"event":"cache_off"}));
    }
    assert_eq!(rows[7], serde_json::json!({"event":"cache_on","cold":true}));
    let hex: String = expected[..512].iter().map(|b| format!("{b:02x}")).collect();
    for (index, origins, hits, pending) in [
        (1, 1, 0, true),
        (3, 1, 1, false),
        (5, 2, 1, false),
        (8, 3, 1, true),
        (10, 3, 2, false),
    ] {
        assert_eq!(rows[index]["hex"], hex);
        assert_eq!(rows[index]["origin_reads"], origins);
        assert_eq!(rows[index]["cache_read_attempts"], hits);
        assert_eq!(rows[index]["fill_pending"], pending);
    }
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn allocation_pressure_reports_one_skipped_batch_then_fills_normally() -> io::Result<()> {
    use crate::cache::buffered_read::BufferedReadSession;
    let (images, expected) = fixture()?;
    let mut session = BufferedReadSession::open_in(&images.dir, 8192, Mapping::TwoWayLru)?;
    session.enable_read_coalescing();
    session.enable_background()?;
    session
        .test_state()
        .background
        .as_mut()
        .unwrap()
        .fail_next_growth = true;
    let mut out = Vec::new();
    read_stream::serve(
        session,
        Cursor::new(b"READ 7 2\nREAD 7 2\nWAIT-FILL\nREAD 7 2\nQUIT\n"),
        &mut out,
    )?;
    let rows = frames(&out);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["fill_skipped"], "allocation");
    assert!(rows[1..].iter().all(|r| r.get("fill_skipped").is_none()));
    assert!(rows.iter().all(|r| r.get("cache_off_reason").is_none()));
    assert_eq!(rows[2]["event"], "fill_idle");
    assert_eq!(rows[4]["event"], "closed");
    let hex: String = expected[3584..4608]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    for (i, pending, origins, hits) in [(0, false, 1, 0), (1, true, 2, 0), (3, false, 2, 2)] {
        assert!(rows[i]["hex"] == hex);
        assert_eq!(rows[i]["fill_pending"], pending);
        assert_eq!(rows[i]["origin_reads"], origins);
        assert_eq!(rows[i]["cache_hit_lines"], hits);
    }
    Ok(())
}

#[test]
fn try_cache_off_reports_a_queued_write_failure_exactly_once() -> io::Result<()> {
    use crate::cache::buffered_read::BufferedReadSession;
    let (images, expected) = fixture()?;
    let mut session = BufferedReadSession::open_in(&images.dir, 8192, Mapping::Direct)?;
    *session.test_cache_file()? = images.open("cache.img", true, false)?;
    session.enable_background()?;
    assert_eq!(session.read_sectors(0, 1)?, expected[..512]);
    session.finish_producer_for_test();
    assert!(session.fill_pending());
    let mut out = Vec::new();
    read_stream::serve(
        session,
        Cursor::new(b"TRY-CACHE-OFF\nTRY-CACHE-OFF\nQUIT\n"),
        &mut out,
    )?;
    assert_eq!(
        frames(&out),
        [
            serde_json::json!({"event":"cache_off","cache_off_reason":"write_error"}),
            serde_json::json!({"event":"cache_off"}),
            serde_json::json!({"event":"closed"}),
        ]
    );
    Ok(())
}

#[test]
fn next_regular_read_reports_a_failed_background_write_exactly_once() -> io::Result<()> {
    use crate::cache::buffered_read::BufferedReadSession;
    let (images, expected) = fixture()?;
    let mut session = BufferedReadSession::open_in(&images.dir, 8192, Mapping::TwoWayLru)?;
    *session.test_cache_file()? = images.open("cache.img", true, false)?;
    session.enable_background()?;
    assert!(session.read_sectors(1, 1)? == expected[512..1024]);
    session.finish_producer_for_test();
    assert!(session.fill_pending());
    let mut out = Vec::new();
    read_stream::serve(
        session,
        Cursor::new(b"READ-ONCE 1 1\nREAD 1 1\nREAD 1 1\nWAIT-FILL\nQUIT\n"),
        &mut out,
    )?;
    let rows = frames(&out);
    assert_eq!(rows.len(), 5);
    let hex: String = expected[512..1024]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    for (i, row) in rows.iter().take(3).enumerate() {
        assert_eq!(row["event"], "data");
        assert_eq!(row["hex"], hex);
        assert_eq!(row["fill_pending"], i == 0);
        assert_eq!(row["origin_reads"], i + 2);
        assert_eq!(row["cache_read_attempts"], 0);
    }
    assert_eq!(rows[1]["cache_off_reason"], "write_error");
    assert_eq!(
        rows.iter()
            .filter(|r| r.get("cache_off_reason").is_some())
            .count(),
        1
    );
    assert_eq!(rows[3], serde_json::json!({"event":"fill_idle"}));
    assert_eq!(rows[4], serde_json::json!({"event":"closed"}));
    Ok(())
}

#[test]
fn background_fill_waits_for_publication_only_when_requested() -> io::Result<()> {
    let origin: Vec<_> = (0..65536).map(|n| (n % 251) as u8).collect();
    let images = Images::new(&origin)?;
    for layout in ["direct", "two-way"] {
        let (result, output) = invoke(
            &images,
            &["--serve", "65536", layout, "--background-fill"],
            b"READ 0 128\nWAIT-FILL\nREAD 0 128\nCACHE-OFF\nREAD 0 128\nQUIT\n",
        );
        result.expect("background-fill mode must accept a complete bounded read");
        let rows = frames(&output);
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0]["background_fill"], true);
        assert_eq!(rows[2], serde_json::json!({"event": "fill_idle"}));
        assert_eq!(rows[4], serde_json::json!({"event": "cache_off"}));
        assert_eq!(rows[6], serde_json::json!({"event": "closed"}));
        let hex: String = origin.iter().map(|b| format!("{b:02x}")).collect();
        for (i, reads, attempts, pending) in [(1, 1, 0, true), (3, 1, 16, false), (5, 2, 16, false)]
        {
            assert_eq!(rows[i]["event"], "data");
            assert_eq!(rows[i]["lba"], 0);
            assert_eq!(rows[i]["count"], 128);
            assert_eq!(rows[i]["origin_reads"], reads);
            assert_eq!(rows[i]["cache_read_attempts"], attempts);
            assert_eq!(rows[i]["fill_pending"], pending);
            assert!(rows[i]["hex"] == hex);
        }
        assert!(!images.dir.join(SCRATCH).try_exists()?);
    }
    assert!(fs::read(images.dir.join("origin.img"))? == origin);
    Ok(())
}

#[test]
fn waiting_for_a_fill_does_not_expand_the_default_protocol() -> io::Result<()> {
    let (images, _) = fixture()?;
    for (opts, commands, ready) in [
        (vec!["--serve"], "WAIT-FILL\n", true),
        (vec!["--serve"], "TRY-CACHE-OFF\n", true),
        (
            vec!["--serve", "--background-fill"],
            "TRY-CACHE-OFF 0\n",
            true,
        ),
        (vec!["--serve", "--background-fill"], "WAIT-FILL 0\n", true),
        (vec!["--serve", "--background-fill"], "WRITE 0 1\n", true),
        (
            vec!["--serve", "--background-fill", "--background-fill"],
            "QUIT\n",
            false,
        ),
    ] {
        let (result, output) = invoke(&images, &opts, commands.as_bytes());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(frames(&output).len(), usize::from(ready));
        assert!(!images.dir.join(SCRATCH).try_exists()?);
    }
    Ok(())
}

#[test]
fn background_failures_are_reported_once_by_the_collecting_command() -> io::Result<()> {
    use crate::cache::buffered_read::BufferedReadSession;
    let (images, expected) = fixture()?;
    for (tail, event) in [
        ("WAIT-FILL\nWAIT-FILL\nREAD 0 1\nQUIT\n", "fill_idle"),
        ("CACHE-OFF\nCACHE-OFF\nREAD 0 1\nQUIT\n", "cache_off"),
        ("QUIT\n", "closed"),
        ("", "closed"),
    ] {
        let mut session = BufferedReadSession::open_in(&images.dir, 8192, Mapping::Direct)?;
        // The submitted write is a real OS error on a read-only handle.
        *session.test_cache_file()? = images.open("cache.img", true, false)?;
        session.enable_background()?;
        let commands = format!("READ 0 1\n{tail}");
        let mut output = Vec::new();
        read_stream::serve(session, Cursor::new(commands.as_bytes()), &mut output)?;
        let rows = frames(&output);
        assert_eq!(rows[0]["event"], "data");
        assert_eq!(rows[0]["fill_pending"], true);
        assert_eq!(
            rows[0]["hex"],
            expected[..512]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(rows[1]["event"], event);
        assert_eq!(rows[1]["cache_off_reason"], "write_error");
        assert_eq!(
            rows.iter()
                .filter(|row| row.get("cache_off_reason").is_some())
                .count(),
            1
        );
        if event != "closed" {
            assert_eq!(rows[3]["hex"], rows[0]["hex"]);
            assert_eq!(rows[3]["origin_reads"], 2);
            assert_eq!(rows[3]["cache_read_attempts"], 0);
            assert_eq!(rows[3]["fill_pending"], false);
        }
        assert_eq!(rows.last().unwrap()["event"], "closed");
    }
    Ok(())
}

#[test]
fn blocked_background_write_allows_data_and_holds_both_handles_through_all_exits() -> io::Result<()>
{
    use crate::cache::buffered_read::BufferedReadSession;
    use std::sync::mpsc::{SyncSender, sync_channel};
    use std::time::Duration;
    const LIMIT: Duration = Duration::from_secs(10);
    struct Output {
        partial: Vec<u8>,
        sent: SyncSender<serde_json::Value>,
        broken: bool,
    }
    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.partial.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            let frame = serde_json::from_slice(&self.partial)?;
            self.partial.clear();
            self.sent.send(frame).unwrap();
            if self.broken {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }
    let (images, expected) = fixture()?;
    for tail in [
        "WAIT-FILL\nQUIT\n",
        "CACHE-OFF\nQUIT\n",
        "TRY-CACHE-OFF\nTRY-CACHE-OFF\nCACHE-ON\nREAD 0 1\nWAIT-FILL\nTRY-CACHE-OFF\nQUIT\n",
        "QUIT\n",
        "",
        "invalid\n",
        "broken",
    ] {
        let mut session = BufferedReadSession::open_with_scratch(
            &images.dir,
            None,
            8192,
            Mapping::Direct,
            if tail.starts_with("TRY-CACHE-OFF") {
                crate::cache::buffered_read::Startup::Restartable
            } else {
                crate::cache::buffered_read::Startup::Active
            },
        )?;
        let (began, writing) = sync_channel(1);
        let (release, go) = sync_channel(1);
        session.background_for_test(move |file, slot, data| {
            began.try_send(()).unwrap();
            go.recv_timeout(LIMIT).map_err(io::Error::other)?;
            write_cache_line(file, slot, data)
        })?;
        let (sent, rows) = sync_channel(6);
        let (ended, done) = sync_channel(1);
        let handle = std::thread::spawn(move || {
            let commands = format!("READ 0 1\nREAD 8 1\n{tail}");
            let output = Output {
                partial: Vec::new(),
                sent,
                broken: tail == "broken",
            };
            let result = read_stream::serve(session, Cursor::new(commands.as_bytes()), output);
            ended.send(result).unwrap();
        });
        writing.recv_timeout(LIMIT).unwrap();
        let n = if tail == "broken" { 1 } else { 2 };
        for i in 0..n {
            let frame = rows.recv_timeout(LIMIT).unwrap();
            assert_eq!(frame["event"], "data");
            assert_eq!(frame["fill_pending"], true);
            assert_eq!(frame["origin_reads"], i + 1);
            assert_eq!(frame["cache_read_attempts"], 0);
            let offset = 4096 * i;
            assert_eq!(
                frame["hex"],
                expected[offset..offset + 512]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
        }
        if tail.starts_with("TRY-CACHE-OFF") {
            for _ in 0..2 {
                assert_eq!(
                    rows.recv_timeout(LIMIT).unwrap(),
                    serde_json::json!({"event":"cache_draining"})
                );
            }
            assert_eq!(
                rows.recv_timeout(LIMIT).unwrap(),
                serde_json::json!({"event":"cache_on_rejected","reason":"not_stopped"})
            );
            let row = rows.recv_timeout(LIMIT).unwrap();
            assert_eq!(row["event"], "data");
            assert_eq!(row["origin_reads"], 3);
            assert_eq!(row["cache_read_attempts"], 0);
            assert_eq!(row["fill_pending"], true);
        }
        // A timeout here is only an additional negative check. The file opens
        // and resulting events independently verify the release boundary.
        assert!(matches!(
            done.recv_timeout(Duration::from_millis(50)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        assert!(rows.try_recv().is_err());
        assert_eq!(
            images
                .open("origin.img", false, true)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        assert!(images.open(SCRATCH, true, false).is_err());
        release.send(()).unwrap();
        let result = done.recv_timeout(LIMIT).unwrap();
        handle.join().unwrap();
        let rest: Vec<_> = rows.try_iter().collect();
        match tail {
            "invalid\n" => assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput),
            "broken" => assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe),
            _ => {
                result?;
                let mut events = Vec::new();
                if tail.starts_with("WAIT-FILL") || tail.starts_with("TRY-CACHE-OFF") {
                    events.push(serde_json::json!({"event":"fill_idle"}));
                }
                if tail.starts_with("CACHE-OFF") || tail.starts_with("TRY-CACHE-OFF") {
                    events.push(serde_json::json!({"event":"cache_off"}));
                }
                events.push(serde_json::json!({"event":"closed"}));
                assert_eq!(rest, events);
            }
        }
        if tail == "invalid\n" || tail == "broken" {
            assert!(rest.is_empty());
        }
        assert!(!images.dir.join(SCRATCH).try_exists()?);
        drop(images.open("origin.img", false, true)?);
        assert!(fs::read(images.dir.join("origin.img"))? == expected);
        println!(
            "BACKGROUND_CLOSE tail={tail:?} initial_data_frames={n} guarded_origin=true scratch_released=true"
        );
    }
    Ok(())
}
fn invoke(images: &Images, args: &[&str], commands: &[u8]) -> (io::Result<()>, Vec<u8>) {
    let args: Vec<_> = args.iter().map(OsString::from).collect();
    let mut output = Vec::new();
    let result = read_stream::run(&args, &images.dir, Cursor::new(commands), &mut output);
    (result, output)
}

fn frames(bytes: &[u8]) -> Vec<serde_json::Value> {
    std::str::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn fixture() -> io::Result<(Images, Vec<u8>)> {
    let origin = data(29)[..8192].to_vec();
    Ok((Images::new(&origin)?, origin))
}

#[test]
fn a_batch_reuses_one_session_and_returns_exact_payloads() -> io::Result<()> {
    let (images, origin) = fixture()?;
    for mapping in ["direct", "two-way"] {
        let (r, out) = invoke(
            &images,
            &["--serve", "8192", mapping],
            b"READ 7 2\r\nREAD 7 2\nQUIT\n",
        );
        r?;
        let f = frames(&out);
        assert_eq!(f.len(), 4);
        assert_eq!(
            f[0],
            serde_json::json!({"event":"ready","sectors":16,"cache_bytes":8192,"mapping":mapping})
        );
        let expected: String = origin[3584..4608]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for (i, attempts) in [(1, 0), (2, 2)] {
            assert_eq!(
                f[i],
                serde_json::json!({"event":"data","lba":7,"count":2,"hex":expected,
                "origin_reads":2,"cache_read_attempts":attempts})
            );
        }
        assert_eq!(f[3], serde_json::json!({"event":"closed"}));
        assert!(!images.dir.join(SCRATCH).try_exists()?);
    }
    assert_eq!(fs::read(images.dir.join("origin.img"))?, origin);
    Ok(())
}

#[test]
fn reader_fault_reports_the_transition_once_in_the_successful_data_frame() -> io::Result<()> {
    use crate::cache::buffered_read::BufferedReadSession;
    let (images, origin) = fixture()?;
    for reason in ["read_error", "write_error"] {
        let mut session = BufferedReadSession::open_in(&images.dir, 8192, Mapping::Direct)?;
        if reason == "read_error" {
            assert!(session.read_sectors(0, 16)? == origin);
            session.test_cache_file()?.set_len(64)?;
        } else {
            // Give the test session a real read-only handle before any fill.
            *session.test_cache_file()? = images.open("cache.img", true, false)?;
        }
        let mut output = Vec::new();
        read_stream::serve(
            session,
            Cursor::new(b"READ 0 16\nREAD 0 16\nQUIT\n"),
            &mut output,
        )?;
        let f = frames(&output);
        assert_eq!(f.len(), 3);
        assert_eq!(f[0]["cache_off_reason"], reason);
        assert!(f[1].get("cache_off_reason").is_none());
        let expected: String = origin.iter().map(|b| format!("{b:02x}")).collect();
        for row in &f[..2] {
            assert_eq!(row["event"], "data");
            assert_eq!(row["hex"], expected);
        }
        assert_eq!(
            f[1]["origin_reads"].as_u64(),
            f[0]["origin_reads"].as_u64().map(|n| n + 1)
        );
        assert_eq!(
            f[0]["cache_read_attempts"],
            u64::from(reason == "read_error")
        );
        assert_eq!(f[1]["cache_read_attempts"], f[0]["cache_read_attempts"]);
        assert_eq!(f[2], serde_json::json!({"event":"closed"}));
    }
    Ok(())
}

#[test]
fn cache_off_is_idempotent_and_limits_still_apply() -> io::Result<()> {
    let (images, origin) = fixture()?;
    let (r, out) = invoke(
        &images,
        &["--serve"],
        b"READ 7 2\nCACHE-OFF\nCACHE-OFF\nREAD 7 2\nREAD 7 2\nREAD 16 1\n",
    );
    let events = frames(&out);
    assert_eq!(events.len(), 6);
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    for row in &events[2..4] {
        assert_eq!(*row, serde_json::json!({"event":"cache_off"}));
    }
    for (i, reads) in [(1, 2), (4, 3), (5, 4)] {
        assert_eq!(events[i]["origin_reads"], reads);
        assert_eq!(events[i]["cache_read_attempts"], 0);
        assert_eq!(events[i]["hex"], events[1]["hex"]);
    }
    assert!(fs::read(images.dir.join("origin.img"))? == origin);
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn existing_cache_and_hard_link_are_never_replaced_or_deleted() -> io::Result<()> {
    let (images, origin) = fixture()?;
    let scratch = images.dir.join(SCRATCH);
    fs::write(&scratch, b"existing user data")?;
    let (r, out) = invoke(&images, &["--serve"], b"READ 0 1\n");
    let saved = fs::read(&scratch)?;
    fs::remove_file(&scratch)?;
    assert!(r.is_err() && out.is_empty());
    assert_eq!(saved, b"existing user data");
    fs::hard_link(images.dir.join("origin.img"), &scratch)?;
    let (r, out) = invoke(&images, &["--serve"], b"READ 0 1\n");
    let saved = fs::read(&scratch)?;
    fs::remove_file(&scratch)?;
    assert!(r.is_err() && out.is_empty());
    assert_eq!(saved, origin);
    assert_eq!(fs::read(images.dir.join("origin.img"))?, origin);
    Ok(())
}

#[test]
fn invalid_input_has_no_data_frame_and_releases_the_session() -> io::Result<()> {
    let (images, _) = fixture()?;
    let long = vec![b'9'; 65];
    for command in [
        &b"READ 0 0\n"[..],
        b"READ 0 129\n",
        b"READ 16 1\n",
        b"READ 0 1",
        b"READ 18446744073709551616 1\n",
        b"READ 18446744073709551615 1\n",
        b"READ +1 1\n",
        b"READ 0 1 extra\n",
        b"WRITE 0 1\n",
        b"CACHE-OFF extra\n",
        b"CACHE-OFF",
        b"CACHE-ON\n",
        b"UNMAP 0 1\n",
        b"READ 0 \xff\n",
        &long,
    ] {
        let (r, out) = invoke(&images, &["--serve"], command);
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let f = frames(&out);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0]["event"], "ready");
        assert!(!images.dir.join(SCRATCH).try_exists()?);
        drop(images.open("origin.img", false, true)?);
    }
    Ok(())
}

#[test]
fn help_bad_arguments_and_bad_geometry_do_not_consume_existing_files() -> io::Result<()> {
    let (images, original) = fixture()?;
    for argv in [
        vec!["--serve", "0", "direct"],
        vec!["--serve", "4097", "direct"],
        vec!["--serve", "8192", "unknown"],
        vec!["--serve", "x"],
        vec![],
    ] {
        let (r, out) = invoke(&images, &argv, b"");
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    }
    let (r, out) = invoke(&images, &["--help"], b"");
    r?;
    assert!(std::str::from_utf8(&out).unwrap().contains("--serve"));
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    for len in [0, 513] {
        images.open("origin.img", false, true)?.set_len(len)?;
        let (r, out) = invoke(&images, &["--serve"], b"");
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    }
    Ok(())
}

#[test]
fn a_broken_output_drops_the_guard_and_new_scratch() -> io::Result<()> {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (images, _) = fixture()?;
    let result = read_stream::run(
        &[OsString::from("--serve")],
        &images.dir,
        Cursor::new(b"READ 0 1\n"),
        &mut Broken,
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    drop(images.open("origin.img", false, true)?);
    Ok(())
}

#[test]
fn the_requested_capacity_and_mapping_reach_the_cache() -> io::Result<()> {
    let origin = (0..3 * BLOCK_BYTES)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<_>>();
    let images = Images::new(&origin)?;
    for (size, mapping, origin_reads, cache_reads) in [
        ("8192", "direct", 4, 0),
        ("8192", "two-way", 2, 2),
        ("16384", "direct", 2, 2),
    ] {
        let (r, out) = invoke(
            &images,
            &["--serve", size, mapping],
            b"READ 0 1\nREAD 16 1\nREAD 0 1\nREAD 16 1\nQUIT\n",
        );
        r?;
        let f = frames(&out);
        assert_eq!(f.len(), 6);
        assert_eq!(f[4]["origin_reads"], origin_reads);
        assert_eq!(f[4]["cache_read_attempts"], cache_reads);
        for (row, start) in f[1..5].iter().zip([0, 8192, 0, 8192]) {
            let expected = origin[start..start + 512]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            assert_eq!(row["hex"], expected);
        }
    }
    Ok(())
}

#[test]
fn a_prior_origin_writer_blocks_ready_and_late_errors_do_not_emit_data() -> io::Result<()> {
    let (images, _) = fixture()?;
    let writer = images.open("origin.img", false, true)?;
    let (blocked, out) = invoke(&images, &["--serve"], b"QUIT\n");
    assert_eq!(blocked.unwrap_err().raw_os_error(), Some(32));
    assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    drop(writer);
    let (r, out) = invoke(&images, &["--serve"], b"READ 0 1\nREAD 15 2\n");
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    let events = frames(&out);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "ready");
    assert_eq!(events[1]["event"], "data");
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn selected_cache_directory_keeps_the_origin_directory_untouched() -> io::Result<()> {
    let (images, original) = fixture()?;
    let (other, _) = fixture()?;
    fs::write(images.dir.join(SCRATCH), b"keep original directory entry")?;
    let args = [
        OsString::from("--serve"),
        OsString::from("--cache-dir"),
        other.dir.clone().into_os_string(),
    ];
    let mut out = Vec::new();
    let result = read_stream::run(
        &args,
        &images.dir,
        Cursor::new(b"READ 0 1\nQUIT\n"),
        &mut out,
    );
    let sentinel = fs::read(images.dir.join(SCRATCH));
    fs::remove_file(images.dir.join(SCRATCH))?;
    result?;
    assert_eq!(
        frames(&out)[1]["hex"],
        original[..512]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert_eq!(sentinel?, b"keep original directory entry");
    assert!(!other.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn explicit_cache_paths_require_a_drive_and_root_before_any_io() {
    use crate::cache::buffered_read::explicit_cache_path;
    use std::path::Path;
    for path in [
        "",
        ".",
        "relative",
        r"D:relative",
        r"\rooted",
        r"\\server\share\cache",
        r"\\.\PhysicalDrive0",
        r"\\?\D:\cache",
        r"\\?\UNC\server\share\cache",
        r"D:\base\..\other",
        r"D:\cache:stream",
        r"D:\cache.",
        r"D:\base \cache",
        r"D:\.. \cache",
        r"D:\NUL",
        r"D:\nUl .txt\cache",
        r"D:\a\CONOUT$",
        r"D:\COM1",
        r"D:\lpt³.txt",
        r"D:\COM¹.txt",
        r"D:\a?\cache",
    ] {
        assert!(!explicit_cache_path(Path::new(path)), "{path}");
    }
    assert!(explicit_cache_path(Path::new(r"D:\COM10\file.nul")));
    assert!(explicit_cache_path(Path::new(r"D:\data cache\一時")));
}

#[test]
fn read_once_preserves_hot_lines_during_a_scan() -> io::Result<()> {
    let original: Vec<u8> = (0..64 * 512)
        .map(|i| ((i / 512 * 19 + i % 251) % 253) as u8)
        .collect();
    let images = Images::new(&original)?;
    for mapping in ["direct", "two-way"] {
        for (scan, counts) in [
            ("READ-ONCE", [(1, 0), (2, 0), (3, 0), (3, 1), (3, 2)]),
            ("READ", [(1, 0), (2, 0), (6, 0), (7, 0), (8, 0)]),
        ] {
            let input = format!("READ 0 1\nREAD 8 1\n{scan} 16 32\nREAD 0 1\nREAD 8 1\nQUIT\n");
            let (r, out) = invoke(&images, &["--serve", "8192", mapping], input.as_bytes());
            r?;
            let frames = frames(&out);
            assert_eq!(frames.len(), 7);
            for ((row, (first, count)), (reads, attempts)) in frames[1..6]
                .iter()
                .zip([(0, 1), (8, 1), (16, 32), (0, 1), (8, 1)])
                .zip(counts)
            {
                let expected: String = original[first * 512..(first + count) * 512]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                assert_eq!(row["hex"], expected);
                assert_eq!(
                    (
                        row["origin_reads"].as_u64(),
                        row["cache_read_attempts"].as_u64()
                    ),
                    (Some(reads), Some(attempts))
                );
            }
            assert_eq!(frames[6]["event"], "closed");
        }
    }
    Ok(())
}

#[test]
fn short_cache_read_discards_the_prefix_in_both_ungrouped_reader_modes() -> io::Result<()> {
    use crate::cache::buffered_read::{BufferedReadSession, Startup};
    let (images, origin) = fixture()?;
    let want: String = origin[3584..4608]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        for group_misses in [false, true] {
            let mut session = BufferedReadSession::open_with_scratch(
                &images.dir,
                None,
                8192,
                mapping,
                Startup::Active,
            )?;
            if group_misses {
                session.enable_miss_coalescing();
            }
            assert_eq!(session.read_sectors(0, 16)?, origin);
            // The first line passes its own CRC, but is not the origin data.
            // Even the requested part of the second line fits in the short file.
            let prefix = [0xcc; BLOCK_BYTES];
            write_cache_line(session.test_cache_file()?, 0, &prefix)?;
            session.test_state().checksums[0] = line_checksum(0, &prefix);
            session.test_cache_file()?.set_len(4096 + 512)?;

            let mut bytes = Vec::new();
            read_stream::serve(
                session,
                Cursor::new(b"READ 7 2\nREAD 7 2\nQUIT\n"),
                &mut bytes,
            )?;
            let rows = frames(&bytes);
            assert_eq!(rows.len(), 3);
            assert_eq!(rows[0]["cache_off_reason"], "read_error");
            assert!(rows[1].get("cache_off_reason").is_none());
            for (i, row) in rows[..2].iter().enumerate() {
                assert!(
                    row["hex"] == want,
                    "{mapping:?} group_misses={group_misses}"
                );
                assert_eq!(row["origin_reads"], 2 + i);
                assert_eq!(row["cache_read_attempts"], 2);
            }
            assert_eq!(rows[2]["event"], "closed");
            assert!(!images.dir.join(SCRATCH).try_exists()?);
        }
    }
    Ok(())
}

#[test]
fn a_grouped_cache_error_discards_the_prefix_before_emitting_data() -> io::Result<()> {
    use crate::cache::buffered_read::BufferedReadSession;
    let (images, origin) = fixture()?;
    for fail_origin in [false, true] {
        let mut session = BufferedReadSession::open_with_scratch(
            &images.dir,
            None,
            8192,
            Mapping::Direct,
            crate::cache::buffered_read::Startup::Restartable,
        )?;
        session.enable_read_coalescing();
        assert_eq!(session.read_sectors(0, 16)?, origin);
        // The first requested sector is still readable but the second line is short.
        session.test_cache_file()?.set_len(4096 + 37)?;
        if fail_origin {
            // A write-only ordinary fixture injects a real read failure.
            session.test_state().origin = images.open("cache.img", false, true)?;
        }
        let mut bytes = Vec::new();
        let result = read_stream::serve(
            session,
            Cursor::new(b"READ 7 2\nREAD 7 2\nCACHE-ON\nREAD 7 2\nREAD 7 2\nQUIT\n"),
            &mut bytes,
        );
        assert!(!images.dir.join(SCRATCH).try_exists()?);
        if fail_origin {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert!(bytes.is_empty());
            continue;
        }
        result?;
        let rows = frames(&bytes);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0]["cache_off_reason"], "read_error");
        assert_eq!(
            rows.iter()
                .filter(|row| row.get("cache_off_reason").is_some())
                .count(),
            1
        );
        assert_eq!(rows[2], serde_json::json!({"event":"cache_on","cold":true}));
        let wanted: String = origin[3584..4608]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for (index, reads, attempts, lines) in
            [(0, 2, 1, 0), (1, 3, 1, 0), (3, 4, 1, 0), (4, 4, 2, 2)]
        {
            assert_eq!(rows[index]["hex"], wanted);
            assert_eq!(rows[index]["origin_reads"], reads);
            assert_eq!(rows[index]["cache_read_attempts"], attempts);
            assert_eq!(rows[index]["cache_hit_lines"], lines);
        }
    }
    Ok(())
}

#[test]
fn coalesced_reads_distinguish_file_attempts_from_verified_lines() -> io::Result<()> {
    let bytes: Vec<u8> = (0..65536)
        .map(|i| ((i * 23 + i / 4096) % 251) as u8)
        .collect();
    let images = Images::new(&bytes)?;
    let expected: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    for layout in ["direct", "two-way"] {
        for background in [false, true] {
            for mode in ["--coalesce-misses", "--coalesce-reads"] {
                let mut args = vec!["--serve", "65536", layout];
                if background {
                    args.push("--background-fill");
                }
                args.extend([mode, "--allow-cold-restart"]);
                let wait = if background { "WAIT-FILL\n" } else { "" };
                let commands = format!(
                    "READ 0 128\n{wait}READ 0 128\nCACHE-OFF\nCACHE-ON\nREAD 0 128\n{wait}READ 0 128\nQUIT\n"
                );
                let (r, out) = invoke(&images, &args, commands.as_bytes());
                r?;
                let rows = frames(&out);
                let grouped = mode == "--coalesce-reads";
                assert_eq!(rows[0]["coalesce_misses"], true);
                assert_eq!(rows[0].get("coalesce_hits").is_some(), grouped);
                if grouped {
                    assert_eq!(rows[0]["coalesce_hits"], true);
                }
                let reads: Vec<_> = rows.iter().filter(|r| r["event"] == "data").collect();
                assert_eq!(reads.len(), 4);
                for (i, row) in reads.iter().enumerate() {
                    assert!(row["hex"] == expected);
                    assert_eq!(row["origin_reads"], i / 2 + 1);
                    let warm = i.div_ceil(2);
                    assert_eq!(
                        row["cache_read_attempts"],
                        warm * if grouped { 1 } else { 16 }
                    );
                    if grouped {
                        assert_eq!(row["cache_hit_lines"], warm * 16);
                    } else {
                        assert!(row.get("cache_hit_lines").is_none());
                    }
                }
            }
        }
    }
    for args in [
        ["--serve", "--coalesce-misses", "--coalesce-reads"],
        ["--serve", "--coalesce-reads", "--coalesce-misses"],
        ["--serve", "--coalesce-reads", "--coalesce-reads"],
    ] {
        let (r, out) = invoke(&images, &args, b"QUIT\n");
        assert!(r.is_err() && out.is_empty());
    }
    Ok(())
}

#[test]
fn coalesce_misses_preserves_four_hits_in_a_mixed_read() -> io::Result<()> {
    let bytes: Vec<u8> = (0..65536)
        .map(|i| ((i * 47 + i / 4096) % 251) as u8)
        .collect();
    let images = Images::new(&bytes)?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    for layout in ["direct", "two-way"] {
        for background in [false, true] {
            let mut args = vec!["--serve", "65536", layout];
            if background {
                args.push("--background-fill");
            }
            args.push("--coalesce-misses");
            let mut input = String::new();
            for first in [0, 40, 80, 120] {
                input.push_str(&format!("READ {first} 1\n"));
                if background {
                    input.push_str("WAIT-FILL\n");
                }
            }
            input.push_str("READ 0 128\n");
            if background {
                input.push_str("WAIT-FILL\n");
            }
            input.push_str("READ 0 128\nCACHE-OFF\nREAD 0 128\nQUIT\n");
            let (result, raw) = invoke(&images, &args, input.as_bytes());
            result.expect("the opt-in reader must accept coalesced misses");
            let rows = frames(&raw);
            assert_eq!(rows[0]["coalesce_misses"], true);
            assert_eq!(rows.last().unwrap()["event"], "closed");
            let data: Vec<_> = rows.iter().filter(|e| e["event"] == "data").collect();
            assert_eq!(data.len(), 7);
            for (i, origin, cache) in [(4, 7, 4), (5, 7, 20), (6, 8, 20)] {
                assert!(data[i]["hex"] == hex);
                assert_eq!(data[i]["origin_reads"], origin);
                assert_eq!(data[i]["cache_read_attempts"], cache);
                if background {
                    assert_eq!(data[i]["fill_pending"], i == 4);
                }
            }
            assert!(!images.dir.join(SCRATCH).try_exists()?);
        }
    }
    assert!(fs::read(images.dir.join("origin.img"))? == bytes);
    Ok(())
}

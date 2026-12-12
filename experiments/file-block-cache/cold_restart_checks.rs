//! Windows restart contract. Exercise the command parser before testing the backing itself.
use super::*;
use serde_json::json;

#[test]
fn start_cache_off_owns_no_worker_or_storage_until_activation() -> io::Result<()> {
    use crate::cache::buffered_read::Startup;
    let (images, old) = fixture()?;
    let mut s = BufferedReadSession::open_with_scratch(
        &images.dir,
        None,
        8192,
        Mapping::TwoWayLru,
        Startup::Off,
    )?;
    s.enable_background()?;
    assert!(s.background_requested());
    for _ in 0..2 {
        s.wait_fill();
        let state = s.test_state();
        assert!(state.stopped_and_idle());
        assert_eq!(state.visible.capacity(), 0);
        assert_eq!(state.checksums.capacity(), 0);
        assert_eq!(state.victim_way.capacity(), 0);
        assert!(!images.dir.join(SCRATCH).try_exists()?);
        assert_eq!(s.read_sectors(0, 16)?, old);
        assert_eq!(s.counts().cache_reads, 0);
        assert!(s.restart_cache()?);
        assert!(s.background_enabled());
        assert_eq!(s.test_cache_file()?.metadata()?.len(), 0);
        assert_eq!(s.read_sectors(0, 16)?, old);
        s.stop_cache()?;
    }
    assert_eq!(s.counts().origin_reads, 4);
    Ok(())
}

#[test]
fn start_cache_off_reads_even_while_the_scratch_name_is_occupied() -> io::Result<()> {
    let (images, original) = fixture()?;
    let mut owner = images.open("cache.img", true, true)?;
    owner.write_all(b"prior cache owner")?;
    let scratch = images.dir.join(SCRATCH);
    fs::hard_link(images.dir.join("cache.img"), &scratch)?;
    let args = [
        "--serve",
        "8192",
        "two-way",
        "--background-fill",
        "--coalesce-reads",
        "--start-cache-off",
    ];
    let commands = b"WAIT-FILL\nREAD 7 2\nCACHE-ON\nREAD 7 2\nREAD-ONCE 7 2\nCACHE-OFF\nQUIT\n";
    let (r, out) = invoke(&images, &args, commands);
    let untouched = fs::read(&scratch)?;
    fs::remove_file(&scratch)?;
    r?;
    assert_eq!(&untouched[..17], b"prior cache owner");
    assert_eq!(untouched.len(), 8192);
    let f = frames(&out);
    assert_eq!(f.len(), 8);
    assert_eq!(
        f[0],
        json!({"event":"ready","cache_bytes":8192,"sectors":16,"mapping":"two-way",
        "allow_cold_restart":true,"cache_active":false,"background_fill":true,
        "coalesce_hits":true,"coalesce_misses":true})
    );
    assert_eq!(f[1], json!({"event":"fill_idle"}));
    assert_eq!(
        f[3],
        json!({"event":"cache_on_rejected","reason":"unavailable"})
    );
    for (i, reads) in [(2, 1), (4, 2), (5, 3)] {
        let hex: String = original[3584..4608]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            f[i],
            json!({"event":"data","lba":7,"count":2,"hex":hex,
            "origin_reads":reads,"cache_read_attempts":0,"cache_hit_lines":0,"fill_pending":false})
        );
    }
    assert_eq!(f[6], json!({"event":"cache_off"}));
    assert_eq!(f[7], json!({"event":"closed"}));
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn start_cache_off_still_checks_options_budget_geometry_and_writer_exclusion() -> io::Result<()> {
    let (images, _) = fixture()?;
    for args in [
        vec!["--serve", "--start-cache-off", "--allow-cold-restart"],
        vec!["--serve", "--allow-cold-restart", "--start-cache-off"],
        vec!["--serve", "--start-cache-off", "--start-cache-off"],
        vec!["--serve", "0", "direct", "--start-cache-off"],
        vec!["--serve", "--start-cache-off", "--cache-dir", "relative"],
    ] {
        let (result, out) = invoke(&images, &args, b"QUIT\n");
        assert!(result.is_err() && out.is_empty());
    }
    let args = ["--serve", "--start-cache-off"];
    let writer = images.open("origin.img", true, true)?;
    let (r, out) = invoke(&images, &args, b"READ 0 1\n");
    assert_eq!(r.unwrap_err().raw_os_error(), Some(32));
    assert!(out.is_empty());
    writer.set_len(513)?;
    drop(writer);
    let (r, out) = invoke(&images, &args, b"READ 0 1\n");
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn cold_restart_does_not_reuse_tags_or_reset_counts() -> io::Result<()> {
    let (images, original) = fixture()?;
    let hex: String = original.iter().map(|byte| format!("{byte:02x}")).collect();
    for mapping in ["direct", "two-way"] {
        for background in [false, true] {
            let mut args = vec!["--serve", "8192", mapping];
            if background {
                args.push("--background-fill");
            }
            args.extend(["--coalesce-misses", "--allow-cold-restart"]);
            let wait = if background { "WAIT-FILL\n" } else { "" };
            let commands = format!(
                "READ 0 16\n{wait}CACHE-ON\nREAD 0 16\nCACHE-OFF\nREAD 0 16\n\
                 CACHE-ON\r\nREAD 0 16\n{wait}READ 0 16\nCACHE-OFF\nQUIT\n"
            );
            let (result, output) = invoke(&images, &args, commands.as_bytes());
            result?;
            let reply = frames(&output);
            assert_eq!(reply[0]["allow_cold_restart"], true);
            let rows: Vec<_> = reply.iter().filter(|r| r["event"] != "fill_idle").collect();
            assert_eq!(rows.len(), 11);
            assert_eq!(
                rows[2],
                &json!({"event":"cache_on_rejected","reason":"not_stopped"})
            );
            assert_eq!(rows[4], &json!({"event":"cache_off"}));
            assert_eq!(rows[6], &json!({"event":"cache_on","cold":true}));
            assert_eq!(rows[9], &json!({"event":"cache_off"}));
            assert_eq!(rows[10], &json!({"event":"closed"}));
            for (at, reads, hits) in [(1, 1, 0), (3, 1, 2), (5, 2, 2), (7, 3, 2), (8, 3, 4)] {
                let frame = rows[at];
                assert_eq!(frame["event"], "data");
                assert_eq!(frame["origin_reads"], reads);
                assert_eq!(frame["cache_read_attempts"], hits);
                assert!(frame["hex"] == hex);
                if background {
                    assert_eq!(frame["fill_pending"], at == 1 || at == 7);
                }
            }
            assert!(!images.dir.join(SCRATCH).try_exists()?);
        }
    }
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn cold_restart_is_opt_in_and_takes_no_path_or_mode() -> io::Result<()> {
    let (images, _) = fixture()?;
    for (args, command, frames_before_failure) in [
        (vec!["--serve"], "CACHE-OFF\nCACHE-ON\n", 2),
        (
            vec!["--serve", "--allow-cold-restart"],
            "CACHE-OFF\nCACHE-ON new.img\n",
            2,
        ),
        (
            vec!["--serve", "--allow-cold-restart"],
            "CACHE-OFF\nCACHE-ON",
            2,
        ),
        (
            vec!["--serve", "--allow-cold-restart", "--allow-cold-restart"],
            "QUIT\n",
            0,
        ),
    ] {
        let (result, out) = invoke(&images, &args, command.as_bytes());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(frames(&out).len(), frames_before_failure);
        assert!(!images.dir.join(SCRATCH).try_exists()?);
    }
    Ok(())
}

use crate::cache::buffered_read::BufferedReadSession;

fn restartable(images: &Images) -> io::Result<BufferedReadSession> {
    BufferedReadSession::open_with_scratch(
        &images.dir,
        None,
        8192,
        Mapping::TwoWayLru,
        crate::cache::buffered_read::Startup::Restartable,
    )
}

#[test]
fn a_failed_worker_start_rolls_back_without_releasing_the_origin() -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let (images, expected) = fixture()?;
    let mut session = restartable(&images)?;
    let held = session.test_state().origin.as_raw_handle();
    session.enable_background()?;
    assert_eq!(session.read_sectors(0, 1)?, expected[..512]);
    session.stop_cache()?;
    let scratch = images.dir.join(SCRATCH);
    let e = session
        .restart_with(|| {
            assert!(scratch.try_exists()?);
            assert_eq!(
                images
                    .open("origin.img", false, true)
                    .unwrap_err()
                    .raw_os_error(),
                Some(32)
            );
            Err(io::ErrorKind::OutOfMemory.into())
        })
        .unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::OutOfMemory);
    assert!(!scratch.try_exists()?);
    assert!(!session.fill_pending() && !session.background_enabled());
    assert!(session.test_state().visible.is_empty());
    assert_eq!(session.read_sectors(0, 1)?, expected[..512]);
    assert_eq!(session.counts().origin_reads, 2);
    assert!(!scratch.try_exists()?);
    assert!(session.restart_cache()?);
    assert!(session.background_enabled());
    assert_eq!(session.test_state().origin.as_raw_handle(), held);
    assert_eq!(session.read_sectors(0, 1)?, expected[..512]);
    assert!(session.fill_pending());
    session.wait_fill();
    assert_eq!(session.read_sectors(0, 1)?, expected[..512]);
    assert_eq!(
        (session.counts().origin_reads, session.counts().cache_reads),
        (3, 1)
    );
    Ok(())
}

#[test]
fn a_queued_error_must_be_collected_before_explicit_restart() -> io::Result<()> {
    let (images, expected) = fixture()?;
    let mut session = restartable(&images)?;
    session.background_for_test(|_, _, _| Err(io::ErrorKind::WriteZero.into()))?;
    assert_eq!(session.read_sectors(0, 1)?, expected[..512]);
    session.finish_producer_for_test();
    let mut out = Vec::new();
    read_stream::serve(
        session,
        Cursor::new(
            b"CACHE-ON\nWAIT-FILL\nREAD 0 1\nCACHE-ON\nREAD 0 1\nWAIT-FILL\nREAD 0 1\nQUIT\n",
        ),
        &mut out,
    )?;
    let rows = frames(&out);
    assert_eq!(rows.len(), 8);
    assert_eq!(
        rows[0],
        json!({"event":"cache_on_rejected","reason":"not_stopped"})
    );
    assert_eq!(
        rows[1],
        json!({"event":"fill_idle","cache_off_reason":"write_error"})
    );
    assert_eq!(rows[3], json!({"event":"cache_on","cold":true}));
    assert_eq!(rows[5], json!({"event":"fill_idle"}));
    assert_eq!(rows[7], json!({"event":"closed"}));
    let hex: String = expected[..512].iter().map(|b| format!("{b:02x}")).collect();
    for (i, reads, hits, pending) in [(2, 2, 0, false), (4, 3, 0, true), (6, 3, 1, false)] {
        assert_eq!(rows[i]["hex"], hex);
        assert_eq!(rows[i]["origin_reads"], reads);
        assert_eq!(rows[i]["cache_read_attempts"], hits);
        assert_eq!(rows[i]["fill_pending"], pending);
        assert!(rows[i].get("cache_off_reason").is_none());
    }
    Ok(())
}

#[test]
fn a_short_cache_read_can_recover_but_a_crc_repair_is_still_active() -> io::Result<()> {
    let (images, original) = fixture()?;
    let mut session = restartable(&images)?;
    assert_eq!(session.read_sectors(0, 1)?, original[..512]);
    let f = session.test_cache_file()?;
    f.seek(SeekFrom::Start(1024))?;
    f.write_all(&[original[1024] ^ 0xff])?;
    assert_eq!(session.read_sectors(0, 1)?, original[..512]);
    assert_eq!(session.counts().checksum_mismatches, 1);
    assert!(!session.restart_cache()?);
    session.test_cache_file()?.set_len(15)?;
    assert_eq!(session.read_sectors(0, 1)?, original[..512]);
    assert_eq!(session.counts().cache_read_errors, 1);
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    assert!(session.restart_cache()?);
    assert_eq!(session.test_cache_file()?.metadata()?.len(), 0);
    assert_eq!(session.read_sectors(0, 1)?, original[..512]);
    assert_eq!(session.read_sectors(0, 1)?, original[..512]);
    assert_eq!(
        (session.counts().origin_reads, session.counts().cache_reads),
        (4, 3)
    );
    Ok(())
}

#[test]
fn draining_cannot_be_skipped_by_requesting_a_new_backing() -> io::Result<()> {
    let (images, original) = fixture()?;
    let mut session = restartable(&images)?;
    session.test_state().begin_fill(0)?;
    assert_eq!(
        session.stop_cache().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(!session.restart_cache()?);
    assert!(images.dir.join(SCRATCH).try_exists()?);
    assert_eq!(session.test_state().complete_fill()?, Publication::Stale);
    session.stop_cache()?;
    assert!(session.restart_cache()?);
    assert_eq!(session.read_sectors(0, 1)?, original[..512]);
    assert_eq!(session.counts().cache_reads, 0);
    Ok(())
}

#[test]
fn restart_rejects_a_changed_origin_or_an_existing_file_session() -> io::Result<()> {
    let (images, original) = fixture()?;
    let other = Images::new(&original)?;
    let mut legacy = BufferedReadSession::open_in(&images.dir, 8192, Mapping::Direct)?;
    legacy.stop_cache()?;
    assert_eq!(
        legacy.restart_cache().unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    drop(legacy);
    let mut session = restartable(&images)?;
    session.stop_cache()?;
    // Inject a different still-readable file of the same length and content.
    let replacement = other.open("origin.img", true, false)?;
    let actual = std::mem::replace(&mut session.test_state().origin, replacement);
    assert_eq!(
        session.restart_cache().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    session.test_state().origin = actual;
    assert!(session.restart_cache()?);
    Ok(())
}

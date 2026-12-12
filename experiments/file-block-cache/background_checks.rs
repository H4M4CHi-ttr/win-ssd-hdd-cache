//! Real file transfers. Channels hold the worker in a specified order, not for a guessed delay.
use super::*;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
const LAYOUTS: [Mapping; 2] = [Mapping::Direct, Mapping::TwoWayLru];

#[path = "fill_run_checks.rs"]
mod fill_run_checks;

#[test]
fn rejected_or_one_time_reads_never_collect_a_pending_reply() -> io::Result<()> {
    let expected = bytes(18 * 4096);
    let images = Images::new(&expected)?;
    let mut c = open(&images, 2, Mapping::Direct)?;
    c.enable_background()?;
    read(&mut c, 0, 1, &expected)?;
    c.background.as_mut().unwrap().finish_producer_for_test();
    assert_eq!(
        c.sector_io(0, 1, false, SectorOp::ReadOnce)?,
        SectorReply::Data(expected[..512].to_vec())
    );
    assert!(c.fill_pending() && c.visible[0].is_none());
    for n in [0, 129] {
        assert_eq!(
            c.sector_io(0, n, false, SectorOp::Read).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(
            c.fill_pending() && c.visible[0].is_none(),
            "rejected count {n} collected the transfer"
        );
    }
    assert_eq!(
        c.read_block(18).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(c.fill_pending() && c.visible[0].is_none());
    expect(c.read_block(0)?, ReadFrom::Cache, &expected[..4096]);
    assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (2, 1));
    assert!(!c.fill_pending());
    c.stop_cache()?;
    Ok(())
}

#[test]
fn a_completed_but_uncollected_fill_is_still_revocable() -> io::Result<()> {
    for layout in LAYOUTS {
        let original = bytes(8192);
        let images = Images::new(&original)?;
        let mut c = open(&images, 2, layout)?;
        c.enable_background()?;
        read(&mut c, 0, 16, &original)?;
        c.background.as_mut().unwrap().finish_producer_for_test();
        assert!(c.fill_pending());
        assert!(images.cache_bytes(0, 8192)? == original);
        assert_eq!(c.visible, [None, None]);
        c.write_at(4096, &[0xba])?;
        c.collect_fills(true);
        assert!(!c.fill_pending());
        assert_eq!(c.visible, [Some(0), None]);
        assert_eq!(c.counts.cache_write_errors, 0);
        // The worker was deliberately ended above. Never submit another job.
        c.stop_cache()?;
        let mut expected = original;
        expected[4096] = 0xba;
        read(&mut c, 0, 16, &expected)?;
    }
    Ok(())
}

#[test]
fn a_busy_worker_bypasses_even_a_hot_slot_and_does_not_read_ahead() -> io::Result<()> {
    let original = bytes(8192);
    let images = Images::new(&original)?;
    let mut c = open(&images, 2, Mapping::TwoWayLru)?;
    read(&mut c, 0, 1, &original)?;
    let (started, release) = pause_first(&mut c, false)?;
    read(&mut c, 8, 1, &original)?;
    started.recv_timeout(LIMIT).unwrap();
    read(&mut c, 1, 1, &original)?;
    assert_eq!(c.origin.stream_position()?, 1024);
    assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 0));
    release.send(()).unwrap();
    c.collect_fills(true);
    read(&mut c, 0, 16, &original)?;
    assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 2));
    Ok(())
}

#[test]
fn ordinary_read_collects_the_completion_without_an_explicit_wait() -> io::Result<()> {
    for layout in LAYOUTS {
        for fail in [false, true] {
            let original = bytes(2 * 4096);
            let images = Images::new(&original)?;
            let mut c = open(&images, 2, layout)?;
            if fail {
                c.cache = CacheFile::Active(images.open("cache.img", true, false)?);
            }
            c.enable_background()?;
            read(&mut c, 0, 1, &original)?;
            assert!(c.fill_pending());
            let deadline = std::time::Instant::now() + LIMIT;
            // Each poll is itself a real bounded read. Its answer is independent
            // of whether the worker has already returned the file.
            while c.fill_pending() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "no automatic collection"
                );
                read(&mut c, 0, 1, &original)?;
                std::thread::yield_now();
            }
            let before = c.counts;
            read(&mut c, 0, 1, &original)?;
            assert!(!c.fill_pending());
            if fail {
                assert!(matches!(c.cache, CacheFile::Off));
                assert_eq!((before.cache_write_errors, before.cache_reads), (1, 0));
                assert_eq!(c.counts.origin_reads, before.origin_reads + 1);
                assert_eq!(c.counts.cache_write_errors, 1);
            } else {
                assert_eq!((before.cache_write_errors, before.cache_reads), (0, 1));
                assert_eq!(c.counts.origin_reads, before.origin_reads);
                assert_eq!(c.counts.cache_reads, 2);
            }
        }
    }
    Ok(())
}

fn bytes(length: usize) -> Vec<u8> {
    (0..length)
        .map(|n| ((n % 251 + n / 4096 * 31) % 256) as u8)
        .collect()
}

fn open(images: &Images, slots: u64, mapping: Mapping) -> io::Result<FileCache> {
    FileCache::with_mapping(
        images.open("origin.img", true, true)?,
        images.open("cache.img", true, true)?,
        slots * 4096,
        mapping,
    )
}

fn read(c: &mut FileCache, first: u64, count: u32, expected: &[u8]) -> io::Result<()> {
    let SectorReply::Data(actual) = c.sector_io(first, count, false, SectorOp::Read)? else {
        panic!("no data")
    };
    let start = first as usize * 512;
    assert!(actual == expected[start..start + count as usize * 512]);
    Ok(())
}

// Hold the first actual cache write on either side of its file operation.
// The fallback timeout fails the case if a synchronous caller waits on this gate.
fn pause_first(c: &mut FileCache, after_write: bool) -> io::Result<(Receiver<()>, SyncSender<()>)> {
    let (entered, started) = sync_channel(1);
    let (release, gate) = sync_channel(1);
    let mut first = true;
    c.enable_background_with(move |file, slot, data| {
        if !first {
            return write_cache_line(file, slot, data);
        }
        first = false;
        if after_write {
            write_cache_line(file, slot, data)?;
        }
        entered.send(()).unwrap();
        gate.recv_timeout(LIMIT).map_err(io::Error::other)?;
        if !after_write {
            write_cache_line(file, slot, data)?;
        }
        Ok(())
    })?;
    Ok((started, release))
}

#[test]
fn writes_revoke_only_overlaps_while_real_cache_writes_are_in_flight() -> io::Result<()> {
    for layout in LAYOUTS {
        for after_write in [false, true] {
            let original = bytes(4 * 4096);
            let images = Images::new(&original)?;
            let mut c = open(&images, 4, layout)?;
            let (started, release) = pause_first(&mut c, after_write)?;
            let SectorReply::Data(mut returned) = c.sector_io(0, 24, false, SectorOp::Read)? else {
                panic!("no origin result");
            };
            assert!(returned == original[..12288]);
            // The worker must never look back into caller-owned memory.
            returned.fill(0xa7);
            started.recv_timeout(LIMIT).unwrap();
            assert!(c.fill_pending());
            assert!(c.visible.iter().all(Option::is_none));
            assert!(c.begin_fill(3).is_err());
            assert!(c.enable_background().is_err());
            read(&mut c, 0, 24, &original)?;
            assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (2, 0));
            let update = [0x31; 1024];
            let mut expected = original.clone();
            expected[3584..4608].copy_from_slice(&update);
            assert_eq!(
                c.sector_io(7, 2, true, SectorOp::Write(&update))?,
                SectorReply::Written
            );
            assert_eq!(
                c.sector_io(0, 0, false, SectorOp::Flush)?,
                SectorReply::Flushed
            );
            assert_eq!(c.counts.origin_syncs, 2);
            read(&mut c, 0, 24, &expected)?;
            assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 0));
            assert!(c.fill_pending());
            release.send(()).unwrap();
            c.collect_fills(true);
            assert_eq!(c.counts.cache_write_errors, 0);
            assert!(!c.fill_pending());
            // Physical, internally consistent old bytes exist in the cache.
            let physical_order = match layout {
                Mapping::Direct => [0, 1, 2],
                Mapping::TwoWayLru => [0, 2, 1],
            };
            for (slot, block) in physical_order.into_iter().enumerate() {
                let disk = images.cache_bytes(slot as u64 * 4096, 4096)?;
                assert!(disk == original[block * 4096..(block + 1) * 4096]);
                assert_eq!(c.visible[slot], (block == 2).then_some(2));
            }
            assert_eq!(c.visible[3], None);
            read(&mut c, 0, 24, &expected)?;
            assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (5, 1));
            c.collect_fills(true);
            read(&mut c, 0, 24, &expected)?;
            assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (5, 4));
            assert!(fs::read(images.dir.join("origin.img"))? == expected);
            println!(
                "ASYNC_OVERLAP {layout:?} first_written={after_write} stale_physical=2 stale_exposed=0 preserved=1"
            );
        }
    }
    Ok(())
}

#[test]
fn failed_origin_operations_still_revoke_the_entire_requested_span() -> io::Result<()> {
    for fail_sync in [false, true] {
        let mut expected = bytes(3 * 4096);
        let images = Images::new(&expected)?;
        let mut c = open(&images, 3, Mapping::TwoWayLru)?;
        let (started, release) = pause_first(&mut c, true)?;
        read(&mut c, 0, 24, &expected)?;
        started.recv_timeout(LIMIT).unwrap();
        let result = c.sector_io_with_origin(
            7,
            2,
            true,
            SectorOp::Write(&[0x8a; 1024]),
            |origin, payload| {
                if fail_sync {
                    origin.write_all(payload)
                } else {
                    origin.write_all(&payload[..17])?;
                    Err(io::Error::other("partial write"))
                }
            },
            |_| Err(io::Error::other("barrier failed")),
        );
        assert_eq!(
            result.unwrap_err().to_string(),
            if fail_sync {
                "barrier failed"
            } else {
                "partial write"
            }
        );
        assert_eq!(c.counts.origin_syncs, u64::from(fail_sync));
        expected[3584..if fail_sync { 4608 } else { 3601 }].fill(0x8a);
        release.send(()).unwrap();
        c.collect_fills(true);
        // With three slots, lines 0 and 2 share the first pair.
        assert_eq!(c.visible, [None, Some(2), None]);
        read(&mut c, 0, 24, &expected)?;
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 1));
        assert!(fs::read(images.dir.join("origin.img"))? == expected);
    }
    Ok(())
}

#[test]
fn reservation_limit_wrap_and_short_tail_use_each_physical_way_once() -> io::Result<()> {
    let original = bytes(131 * 512);
    for layout in LAYOUTS {
        for slots in [1, 2, 3, 5, 16, 17] {
            let images = Images::new(&original)?;
            let mut c = open(&images, slots, layout)?;
            let (tx, rx) = sync_channel(18);
            c.enable_background_with(move |file, slot, data| {
                tx.try_send((slot, data.len())).unwrap();
                write_cache_line(file, slot, data)
            })?;
            read(&mut c, 3, 128, &original)?;
            assert!(c.fill_pending());
            c.collect_fills(true);
            let mut visits = rx.try_iter().collect::<Vec<_>>();
            visits.sort_unstable();
            // The odd final way belongs to the last set. In the 17-slot
            // geometry each of the first eight sets has exactly two lines.
            assert_eq!(visits.len(), slots as usize);
            for (i, (slot, len)) in visits.into_iter().enumerate() {
                assert_eq!(slot, i);
                let block = c.visible[slot].unwrap() as usize;
                let start = block * 4096;
                let end = (start + 4096).min(original.len());
                assert_eq!(len, end - start);
                assert!(images.cache_bytes(i as u64 * 4096, len)? == original[start..end]);
            }
            assert_eq!(c.counts.cache_write_errors, 0);
            let before = c.counts.origin_reads;
            read(&mut c, 3, 128, &original)?;
            assert_eq!(c.counts.cache_reads, slots);
            assert_eq!(c.counts.origin_reads - before, 17 - slots);
            c.collect_fills(true);
            assert_eq!(c.counts.cache_write_errors, 0);
            let mut next = rx.try_iter().map(|(slot, _)| slot).collect::<Vec<_>>();
            let submitted = next.len();
            next.sort_unstable();
            next.dedup();
            assert_eq!(next.len(), submitted);
            assert!(submitted <= (17 - slots).min(slots) as usize);
        }
    }
    Ok(())
}

#[test]
fn mixed_hits_are_checked_before_colliding_reservations_and_crc_repair() -> io::Result<()> {
    for layout in LAYOUTS {
        let original = bytes(3 * 4096);
        let images = Images::new(&original)?;
        let mut c = open(&images, 2, layout)?;
        c.enable_background()?;
        for first in [16, 8] {
            read(&mut c, first, 1, &original)?;
            c.collect_fills(true);
        }
        read(&mut c, 7, 10, &original)?;
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 2));
        assert!(!c.fill_pending());
        let slot = c.slot(2);
        let mut f = images.open("cache.img", false, true)?;
        f.seek(SeekFrom::Start(slot_offset(slot) + 3000))?;
        f.write_all(&[original[8192 + 3000] ^ 1])?;
        read(&mut c, 7, 10, &original)?;
        assert_eq!(c.counts.checksum_mismatches, 1);
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (5, 4));
        c.collect_fills(true);
        read(&mut c, 16, 1, &original)?;
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (5, 5));
    }
    Ok(())
}

#[test]
fn a_failed_second_cache_write_stops_the_batch_without_changing_origin_results() -> io::Result<()> {
    let original = bytes(3 * 4096);
    let images = Images::new(&original)?;
    let mut c = open(&images, 3, Mapping::Direct)?;
    let (tx, rx) = sync_channel(3);
    c.enable_background_with(move |file, slot, data| {
        tx.try_send(slot).unwrap();
        if slot == 1 {
            write_cache_line(file, slot, &data[..17])?;
            return Err(io::Error::other("cache short write"));
        }
        write_cache_line(file, slot, data)
    })?;
    read(&mut c, 0, 24, &original)?;
    c.collect_fills(true);
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [0, 1]);
    assert!(images.cache_bytes(0, 4096 + 17)? == original[..4096 + 17]);
    assert!(matches!(c.cache, CacheFile::Off));
    assert!(c.visible.is_empty() && c.background.is_none());
    read(&mut c, 0, 24, &original)?;
    assert_eq!(c.counts.cache_write_errors, 1);
    assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (2, 0));
    c.origin = images.open("origin.img", false, true)?;
    assert!(c.sector_io(0, 1, false, SectorOp::Read).is_err());
    Ok(())
}

#[test]
fn an_incomplete_foreground_read_cannot_submit_earlier_lines() -> io::Result<()> {
    let original = bytes(3 * 4096);
    let images = Images::new(&original)?;
    let mut c = open(&images, 3, Mapping::Direct)?;
    c.enable_background()?;
    images.open("origin.img", false, true)?.set_len(5000)?;
    assert_eq!(
        c.sector_io(7, 10, false, SectorOp::Read)
            .unwrap_err()
            .kind(),
        io::ErrorKind::UnexpectedEof
    );
    assert!(!c.fill_pending());
    assert!(c.visible.iter().all(Option::is_none));
    assert!(images.cache_bytes(0, 8192)? == vec![0; 8192]);
    Ok(())
}

#[test]
fn a_cache_read_error_discards_unsent_lines_from_the_same_request() -> io::Result<()> {
    let original = bytes(3 * 4096);
    let images = Images::new(&original)?;
    let mut c = open(&images, 3, Mapping::Direct)?;
    c.enable_background()?;
    read(&mut c, 8, 1, &original)?;
    c.collect_fills(true);
    c.cache.active()?.set_len(0)?;
    read(&mut c, 0, 24, &original)?;
    assert!(matches!(c.cache, CacheFile::Off));
    assert!(!c.fill_pending());
    assert_eq!(c.counts.cache_read_errors, 1);
    assert_eq!(fs::metadata(images.dir.join("cache.img"))?.len(), 0);
    Ok(())
}

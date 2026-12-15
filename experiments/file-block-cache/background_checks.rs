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

// A known, synchronous test change outside sector_io. No change is queued by
// the cache. None means the caller still owns an entirely unissued operation.
fn try_change(
    cache: &mut FileCache,
    change: impl FnOnce() -> io::Result<()>,
) -> Option<io::Result<()>> {
    if !cache.try_stop_cache() {
        return None;
    }
    assert!(cache.stopped_and_idle());
    Some(change())
}

#[test]
fn stop_before_change_remains_in_force_across_a_read_collecting_the_reply() -> io::Result<()> {
    for layout in LAYOUTS {
        for after_write in [false, true] {
            let mut expected = bytes(4 * BLOCK_BYTES);
            let files = Images::new(&expected)?;
            let mut c = open(&files, 4, layout)?;
            c.enable_read_coalescing();
            read(&mut c, 0, 8, &expected)?;
            assert!(c.visible.contains(&Some(0)));
            let (started, release) = pause_first(&mut c, after_write)?;
            read(&mut c, 8, 8, &expected)?;
            started.recv_timeout(LIMIT).unwrap();

            let calls = std::cell::Cell::new(0);
            let change = || {
                calls.set(calls.get() + 1);
                let mut f = files.open("origin.img", false, true)?;
                f.seek(SeekFrom::Start(3584))?;
                f.write_all(&[0xbc; 1024])
            };
            for _ in 0..2 {
                assert!(try_change(&mut c, change).is_none());
                assert!(c.fill_pending() && !c.stopped_and_idle());
                read(&mut c, 0, 16, &expected)?;
                assert_eq!(calls.get(), 0);
                assert!(fs::read(files.dir.join("origin.img"))? == expected);
            }
            release.send(()).unwrap();
            c.background.as_mut().unwrap().finish_producer_for_test();
            // Even with a reply ready, an unsupported command cannot release
            // the backing, publish a line or change the origin.
            let err = c.sector_io(0, 16, false, SectorOp::Unmap).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::Unsupported);
            assert!(c.fill_pending());
            let before = c.counts;
            // Probe the resident line alone first. A broken reactivation is
            // observable as a hit without even attempting a new worker send.
            read(&mut c, 0, 8, &expected)?;
            assert!(c.stopped_and_idle());
            assert!(c.visible.is_empty());
            read(&mut c, 8, 8, &expected)?;
            assert_eq!(calls.get(), 0);
            assert_eq!(c.counts.origin_reads, before.origin_reads + 2);
            assert_eq!((c.counts.cache_reads, c.counts.cache_write_errors), (0, 0));

            try_change(&mut c, change).expect("the operation is now admitted")?;
            assert_eq!(calls.get(), 1);
            expected[3584..4608].fill(0xbc);
            assert!(fs::read(files.dir.join("origin.img"))? == expected);
            read(&mut c, 0, 16, &expected)?;
            assert_eq!(c.counts.cache_reads, 0);
            drop(c);
            let mut cold = open(&files, 4, layout)?;
            read(&mut cold, 0, 16, &expected)?;
            assert_eq!((cold.counts.origin_reads, cold.counts.cache_reads), (1, 0));
            read(&mut cold, 0, 16, &expected)?;
            assert_eq!((cold.counts.origin_reads, cold.counts.cache_reads), (1, 2));
        }
    }
    Ok(())
}

#[test]
fn stop_before_change_separates_a_failed_fill_from_an_issued_partial_change() -> io::Result<()> {
    for layout in LAYOUTS {
        let mut expected = bytes(2 * BLOCK_BYTES);
        let files = Images::new(&expected)?;
        let mut c = open(&files, 2, layout)?;
        let (started, rx) = sync_channel(1);
        let (tx, release) = sync_channel(1);
        c.enable_background_with(move |file, slot, data| {
            write_cache_line(file, slot, &data[..512])?;
            started.send(()).unwrap();
            release.recv_timeout(LIMIT).map_err(io::Error::other)?;
            Err(io::ErrorKind::WriteZero.into())
        })?;
        read(&mut c, 0, 8, &expected)?;
        rx.recv_timeout(LIMIT).unwrap();
        assert!(try_change(&mut c, || panic!("forwarded early")).is_none());
        tx.send(()).unwrap();
        c.background.as_mut().unwrap().finish_producer_for_test();
        let mut calls = 0;
        let result = try_change(&mut c, || {
            calls += 1;
            let mut update = files.open("origin.img", false, true)?;
            update.seek(SeekFrom::Start(3584))?;
            update.write_all(&[0xad; 513])?;
            Err(io::ErrorKind::WouldBlock.into())
        });
        // The very same OS status from the *issued* operation is not a
        // pending admission. Replaying it would perform a second change.
        assert_eq!(
            result.unwrap().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(c.counts.cache_write_errors, 1);
        expected[3584..4097].fill(0xad);
        for _ in 0..2 {
            read(&mut c, 7, 2, &expected)?;
            assert!(c.try_stop_cache());
            assert!(c.stopped_and_idle());
        }
        assert_eq!((calls, c.counts.cache_reads), (1, 0));
        assert!(fs::read(files.dir.join("origin.img"))? == expected);
    }
    Ok(())
}

#[test]
fn an_unseen_origin_change_can_leave_an_internally_valid_stale_hit() -> io::Result<()> {
    // Negative control for the interception boundary. This fixture deliberately
    // allows two origin writers. A valid CRC is no proof of origin freshness.
    for layout in LAYOUTS {
        let old = bytes(2 * BLOCK_BYTES);
        let files = Images::new(&old)?;
        let mut c = open(&files, 2, layout)?;
        read(&mut c, 0, 8, &old)?;
        let mut new = old.clone();
        new[0] ^= 1;
        files
            .open("origin.img", false, true)?
            .write_all(&new[..1])?;
        assert!(fs::read(files.dir.join("origin.img"))? == new);
        let hit = c.read_block(0)?;
        assert_eq!(hit.from, ReadFrom::Cache);
        assert_eq!(hit.bytes[0], old[0]);
        assert_eq!(c.counts.checksum_mismatches, 0);
        assert!(c.try_stop_cache());
        read(&mut c, 0, 8, &new)?;
    }
    Ok(())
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
fn background_fill_allocation_failure_skips_one_request_without_evicting_hits() -> io::Result<()> {
    for layout in LAYOUTS {
        for grouping in [
            ReadGrouping::Default,
            ReadGrouping::Misses,
            ReadGrouping::Reads,
        ] {
            let mut source = bytes(8 * BLOCK_BYTES);
            let files = Images::new(&source)?;
            let mut cache = open(&files, 4, layout)?;
            cache.grouping = grouping;
            // Keep two old tags in the way of the next multi-line request.
            read(&mut cache, 0, 16, &source)?;
            let tags = cache.visible.clone();
            let scratch = fs::read(files.dir.join("cache.img"))?;
            let (tx, rx) = sync_channel(8);
            cache.enable_background_with(move |file, slot, bytes| {
                tx.try_send(slot).unwrap();
                write_cache_line(file, slot, bytes)
            })?;
            cache.background.as_mut().unwrap().fail_next_growth = true;
            read(&mut cache, 33, 30, &source)?;
            assert!(
                !cache.fill_pending(),
                "a declined batch must never be submitted"
            );
            assert_eq!(cache.counts.fill_allocation_skips, 1);
            assert_eq!(cache.visible, tags);
            assert_eq!(fs::read(files.dir.join("cache.img"))?, scratch);
            assert!(rx.try_recv().is_err());
            let prior = cache.counts;
            read(&mut cache, 0, 16, &source)?;
            assert_eq!(cache.counts.origin_reads, prior.origin_reads);
            assert_eq!(cache.counts.cache_hit_lines - prior.cache_hit_lines, 2);
            assert_eq!(cache.counts.cache_write_errors, 0);
            // Subsequent admission is independent, including writes that revoke a fill.
            read(&mut cache, 32, 32, &source)?;
            assert!(cache.fill_pending());
            cache.write_at(5 * 4096 - 1, &[0x2e, 0xa6])?;
            source[5 * 4096 - 1..5 * 4096 + 1].copy_from_slice(&[0x2e, 0xa6]);
            cache.collect_fills(true);
            assert!(!cache.visible.contains(&Some(4)));
            assert!(!cache.visible.contains(&Some(5)));
            assert!(cache.visible.contains(&Some(6)));
            assert!(cache.visible.contains(&Some(7)));
            read(&mut cache, 39, 2, &source)?;
            cache.stop_cache()?;
            assert_eq!(cache.counts.fill_allocation_skips, 1);
            assert!(fs::read(files.dir.join("origin.img"))? == source);
        }
    }
    Ok(())
}

#[test]
fn background_fill_retains_reservation_storage_across_completed_writes() -> io::Result<()> {
    let source = bytes(34 * BLOCK_BYTES);
    for layout in LAYOUTS {
        let files = Images::new(&source)?;
        let mut cache = open(&files, 17, layout)?;
        cache.enable_read_coalescing();
        cache.enable_background()?;
        let mut capacity = 0;
        let mut idle = None;
        // A 64 KiB sector read that starts partway through a line touches 17 lines.
        for first in [1, 137, 1, 137] {
            read(&mut cache, first, 128, &source)?;
            assert!(cache.fill_pending());
            let (reserved, lines, payload) = cache.background.as_ref().unwrap().fill_capacities();
            assert_eq!((lines, payload), (0, 0), "the worker owns the transfer");
            if capacity == 0 {
                capacity = reserved;
                assert!(capacity >= 17);
            }
            cache.collect_fills(true);
            let returned = cache.background.as_ref().unwrap().fill_capacities();
            assert_eq!(
                returned.0, capacity,
                "discarded reservation storage for {layout:?}"
            );
            assert!(returned.1 >= 17 && returned.2 >= 17 * BLOCK_BYTES);
            assert_eq!(*idle.get_or_insert(returned), returned);
            assert!(!cache.fill_pending());
            assert_eq!(cache.counts.cache_write_errors, 0);
        }
        assert!(cache.try_stop_cache());
        assert!(cache.background.is_none());
    }
    Ok(())
}

#[test]
fn recycled_fill_shrinks_to_one_sector_without_replaying_the_previous_batch() -> io::Result<()> {
    let source = bytes(17 * BLOCK_BYTES + 512);
    for layout in LAYOUTS {
        let files = Images::new(&source)?;
        let mut cache = open(&files, 17, layout)?;
        cache.enable_read_coalescing();
        let (tx, rx) = sync_channel(20);
        cache.enable_background_with(move |file, slot, data| {
            tx.try_send((slot, data.len())).unwrap();
            write_cache_line(file, slot, data)
        })?;
        read(&mut cache, 1, 128, &source)?;
        cache.collect_fills(true);
        let writes: Vec<_> = rx.try_iter().collect();
        assert_eq!(writes, [(0, 65536), (16, 4096)]);
        let slot = cache.slot(17);
        let mut wanted = fs::read(files.dir.join("cache.img"))?;
        wanted[slot * BLOCK_BYTES..slot * BLOCK_BYTES + 512]
            .copy_from_slice(&source[17 * BLOCK_BYTES..]);
        let worker = cache.background.as_mut().unwrap();
        worker.fail_next_growth = true;
        let high_water = worker.fill_capacities();
        read(&mut cache, 136, 1, &source)?;
        cache.collect_fills(true);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(slot, 512)]);
        assert!(fs::read(files.dir.join("cache.img"))? == wanted);
        let worker = cache.background.as_ref().unwrap();
        assert!(worker.fail_next_growth);
        assert_eq!(worker.fill_capacities(), high_water);
        assert_eq!(cache.counts.fill_allocation_skips, 0);
        let before = cache.counts;
        read(&mut cache, 136, 1, &source)?;
        assert_eq!(cache.counts.cache_hit_lines - before.cache_hit_lines, 1);
        assert_eq!(cache.counts.origin_reads, before.origin_reads);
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

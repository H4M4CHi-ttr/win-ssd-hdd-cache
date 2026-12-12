//! Observe the offsets and exact lengths passed to the ordinary file writer.
use super::*;

fn capture(c: &mut FileCache) -> io::Result<Receiver<(usize, usize)>> {
    let (tx, rx) = sync_channel(17);
    c.enable_background_with(move |file, slot, payload| {
        tx.try_send((slot, payload.len())).unwrap();
        write_cache_line(file, slot, payload)
    })?;
    Ok(rx)
}

#[test]
fn full_batches_write_in_slot_order_and_publish_in_request_order() -> io::Result<()> {
    let source = bytes(32 * BLOCK_BYTES);
    for layout in LAYOUTS {
        for start in [0usize, 5] {
            for mode in [
                ReadGrouping::Default,
                ReadGrouping::Misses,
                ReadGrouping::Reads,
            ] {
                let files = Images::new(&source)?;
                let mut cache = open(&files, 16, layout)?;
                match mode {
                    ReadGrouping::Default => (),
                    ReadGrouping::Misses => cache.enable_miss_coalescing(),
                    ReadGrouping::Reads => cache.enable_read_coalescing(),
                }
                let calls = capture(&mut cache)?;
                read(&mut cache, (start * 8) as u64, 128, &source)?;
                assert!(cache.visible.iter().all(Option::is_none));
                cache.collect_fills(true);
                let observed: Vec<_> = calls.try_iter().collect();
                let physical = |i: usize| match layout {
                    Mapping::Direct => (start + i) % 16,
                    Mapping::TwoWayLru => ((start + i) % 8) * 2 + i / 8,
                };
                let wanted: Vec<_> = if mode == ReadGrouping::Reads {
                    vec![(0, 65536)]
                } else {
                    (0..16).map(|i| (physical(i), 4096)).collect()
                };
                assert_eq!(observed, wanted);
                let on_disk = fs::read(files.dir.join("cache.img"))?;
                assert_eq!(on_disk.len(), 65536);
                for i in 0..16 {
                    let block = start + i;
                    let file_offset = physical(i) * 4096;
                    assert_eq!(cache.visible[physical(i)], Some(block as u64));
                    assert!(
                        on_disk[file_offset..file_offset + 4096]
                            == source[block * 4096..block * 4096 + 4096]
                    );
                }
                read(&mut cache, (start * 8) as u64, 128, &source)?;
                assert_eq!(cache.counts.origin_reads, 1);
                assert_eq!(cache.counts.cache_hit_lines, 16);
                assert_eq!(cache.counts.checksum_mismatches, 0);
                assert!(!cache.fill_pending());
                assert!(calls.try_recv().is_err());
                println!(
                    "FILL_RUN layout={layout:?} first={start} grouping={mode:?} writes={} payload=65536 published=16",
                    observed.len()
                );
            }
        }
    }
    Ok(())
}

#[test]
fn reverse_slot_order_does_not_change_the_next_two_way_victim() -> io::Result<()> {
    let source = bytes(5 * 4096);
    let files = Images::new(&source)?;
    let mut c = open(&files, 2, Mapping::TwoWayLru)?;
    c.enable_read_coalescing();
    read(&mut c, 0, 16, &source)?;
    read(&mut c, 0, 1, &source)?;
    assert_eq!(c.victim_way, [1]);
    let rx = capture(&mut c)?;
    read(&mut c, 16, 16, &source)?;
    c.collect_fills(true);
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(0, 8192)]);
    assert_eq!(c.visible, [Some(3), Some(2)]);
    assert_eq!(c.victim_way, [1]);
    read(&mut c, 32, 1, &source)?;
    c.collect_fills(true);
    assert_eq!(c.visible, [Some(3), Some(4)]);
    read(&mut c, 24, 16, &source)?;
    assert_eq!(c.counts.checksum_mismatches, 0);
    Ok(())
}

#[test]
fn never_write_unreserved_holes_or_padding_after_a_short_line() -> io::Result<()> {
    let source = bytes(8 * 4096);
    let files = Images::new(&source)?;
    let mut c = open(&files, 8, Mapping::Direct)?;
    c.enable_read_coalescing();
    for i in [0, 2, 5, 7] {
        read(&mut c, i * 8, 1, &source)?;
    }
    let rx = capture(&mut c)?;
    read(&mut c, 0, 64, &source)?;
    c.collect_fills(true);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [(1, 4096), (3, 8192), (6, 4096)]
    );
    assert!(fs::read(files.dir.join("cache.img"))? == source);

    let tail = bytes(17 * 512);
    let short = Images::new(&tail)?;
    let mut c = open(&short, 3, Mapping::TwoWayLru)?;
    c.enable_read_coalescing();
    c.cache.active()?.write_all(&[0xa5; 8192])?;
    let rx = capture(&mut c)?;
    read(&mut c, 0, 17, &tail)?;
    c.collect_fills(true);
    let mut writes = rx.try_iter().collect::<Vec<_>>();
    writes.sort_unstable();
    assert_eq!(writes, [(0, 4096), (1, 512), (2, 4096)]);
    let actual = fs::read(short.dir.join("cache.img"))?;
    assert_eq!(actual.len(), 12288);
    assert!(actual[..4096] == tail[..4096] && actual[4096..4608] == tail[8192..]);
    assert!(actual[4608..8192].iter().all(|&b| b == 0xa5));
    assert!(actual[8192..] == tail[4096..8192]);
    Ok(())
}

#[test]
fn seventeen_lines_split_and_a_partial_second_write_stops_every_fill() -> io::Result<()> {
    let source = bytes(17 * 4096);
    for fail in [false, true] {
        let files = Images::new(&source)?;
        let mut c = open(&files, 17, Mapping::Direct)?;
        c.enable_read_coalescing();
        let (tx, rx) = sync_channel(17);
        let mut n = 0;
        c.enable_background_with(move |file, slot, data| {
            n += 1;
            tx.try_send((slot, data.len())).unwrap();
            if n == 2 && fail {
                write_cache_line(file, slot, &data[..17])?;
                return Err(io::ErrorKind::WriteZero.into());
            }
            write_cache_line(file, slot, data)
        })?;
        read(&mut c, 1, 128, &source)?;
        c.collect_fills(true);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(0, 65536), (16, 4096)]);
        let written = if fail { 65536 + 17 } else { source.len() };
        assert!(fs::read(files.dir.join("cache.img"))? == source[..written]);
        assert_eq!(c.counts.cache_write_errors, u64::from(fail));
        if fail {
            assert!(c.visible.is_empty() && matches!(c.cache, CacheFile::Off));
            assert!(c.background.is_none());
        }
        let old = c.counts;
        read(&mut c, 1, 128, &source)?;
        assert_eq!(c.counts.origin_reads - old.origin_reads, u64::from(fail));
        assert_eq!(
            c.counts.cache_hit_lines - old.cache_hit_lines,
            if fail { 0 } else { 17 }
        );
    }
    Ok(())
}

#[test]
fn a_completed_group_cannot_publish_its_overwritten_middle_line() -> io::Result<()> {
    for layout in LAYOUTS {
        let mut expected = bytes(3 * 4096);
        let files = Images::new(&expected)?;
        let mut c = open(&files, 3, layout)?;
        c.enable_read_coalescing();
        let rx = capture(&mut c)?;
        read(&mut c, 0, 24, &expected)?;
        c.background.as_mut().unwrap().finish_producer_for_test();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(0, 12288)]);
        assert!(c.fill_pending());
        let slot = if layout == Mapping::Direct { 1 } else { 2 };
        assert!(files.cache_bytes(slot_offset(slot), 4096)? == expected[4096..8192]);
        c.write_at(4097, &[0xef])?;
        assert_ne!(expected[4097], 0xef);
        expected[4097] = 0xef;
        c.collect_fills(true);
        assert!(c.visible.contains(&Some(0)) && c.visible.contains(&Some(2)));
        assert_eq!(c.visible[slot], None);
        // The test helper closed the submission channel to prove completion.
        // Check both remaining hits before attaching a fresh sender for the miss.
        let before = c.counts;
        read(&mut c, 0, 8, &expected)?;
        read(&mut c, 16, 8, &expected)?;
        assert_eq!(c.counts.cache_hit_lines - before.cache_hit_lines, 2);
        c.drain_background();
        let refill = capture(&mut c)?;
        read(&mut c, 8, 8, &expected)?;
        assert_eq!(c.counts.origin_reads - before.origin_reads, 1);
        c.collect_fills(true);
        assert_eq!(refill.try_iter().collect::<Vec<_>>(), [(slot, BLOCK_BYTES)]);
        assert!(files.cache_bytes(slot_offset(slot), BLOCK_BYTES)? == expected[4096..8192]);
    }
    Ok(())
}

//! Group only a contiguous set of physical slots. A line still has to pass its own CRC.
use super::*;

fn grouped(files: &Images, slots: u64, mapping: Mapping) -> io::Result<FileCache> {
    let mut c = session(files, slots, mapping)?;
    c.enable_read_coalescing();
    Ok(c)
}

#[test]
fn only_complete_ordered_hits_replace_the_reply_buffer() -> io::Result<()> {
    for (mapping, sectors, ordered) in [
        (Mapping::Direct, 128, true),
        (Mapping::Direct, 17, true), // The last line is just one sector.
        (Mapping::TwoWayLru, 16, true),
        (Mapping::TwoWayLru, 32, false), // Physical order 0, 2, 1, 3.
    ] {
        let expected = source(sectors);
        let files = Images::new(&expected)?;
        let mut c = grouped(&files, 16, mapping)?;
        checked(&mut c, 0, sectors as u32, &expected)?;
        let lines = sectors.div_ceil(8);
        let run = c.hit_run(0, lines as u64 - 1).unwrap();
        for (start, end) in [
            (0, expected.len()),
            (512, expected.len()),
            (0, expected.len() - 512),
        ] {
            // A copy fits the existing allocation. A move replaces it with the
            // separate allocation from the cache read, still alive at assignment.
            let mut reply = Vec::with_capacity(expected.len());
            let before = reply.as_ptr();
            assert_eq!(
                run.append(&mut c, 0, start, end - start, &mut reply)?,
                lines
            );
            assert!(reply == expected[start..end]);
            assert_eq!(
                before != reply.as_ptr(),
                ordered && start == 0 && end == expected.len(),
                "{mapping:?} sectors={sectors} slice={start}..{end}"
            );
        }
        // A corrupted final byte must prevent handing off even a full-size buffer.
        let slot = c.slot(lines as u64 - 1);
        let last = (expected.len() - 1) % BLOCK_BYTES;
        let file = c.cache.active()?;
        file.seek(SeekFrom::Start(slot_offset(slot) + last as u64))?;
        file.write_all(&[expected[expected.len() - 1] ^ 1])?;
        let mut reply = Vec::new();
        assert_eq!(run.append(&mut c, 0, 0, expected.len(), &mut reply)?, 0);
        assert!(reply.is_empty());
        assert_eq!(c.visible[slot], None);
        assert_eq!(c.counts.checksum_mismatches, 1);
        assert_eq!(checked(&mut c, 0, sectors as u32, &expected)?.0, 1);
    }
    Ok(())
}

#[test]
fn a_hit_as_long_as_the_request_can_still_need_a_miss_on_either_side() -> io::Result<()> {
    let expected = source(16);
    for mapping in LAYOUTS {
        for (warm, start) in [(0, 1), (8, 7)] {
            let files = Images::new(&expected)?;
            let mut c = grouped(&files, 2, mapping)?;
            checked(&mut c, warm, 8, &expected)?;
            // The run and the reply both span 4096 bytes, at different offsets.
            assert_eq!(checked(&mut c, start, 8, &expected)?, (1, 1));
            assert_eq!(c.counts.cache_hit_lines, 1);
        }
    }
    Ok(())
}

#[test]
fn holes_permutations_and_short_last_lines_bound_the_physical_read() -> io::Result<()> {
    // Keep one unused but reachable fourth slot for the full-line case.
    // A 17-sector origin has exactly three reachable slots, including its tail.
    for (sectors, origin_sectors) in [(24, 32), (17, 17)] {
        let expected = source(origin_sectors);
        let files = Images::new(&expected)?;
        let mut c = grouped(&files, 4, Mapping::TwoWayLru)?;
        checked(&mut c, 0, sectors as u32, &expected)?;
        if origin_sectors == 32 {
            assert_eq!(c.visible, [Some(0), Some(2), Some(1), None]);
        } else {
            assert_eq!(c.visible, [Some(0), Some(2), Some(1)]);
        }
        // Lines 0 and 1 alone leave slot 1 outside the request.
        assert_eq!(checked(&mut c, 1, 14, &expected)?, (0, 2));
        let (calls, cursor) = if sectors == 24 {
            (1, 12288) // [0, 2, 1] is dense after the third tag.
        } else {
            (3, 4608) // The short tail is inside the physical span. Skip its padding.
        };
        assert_eq!(checked(&mut c, 0, sectors as u32, &expected)?, (0, calls));
        assert_eq!(c.cache.active()?.stream_position()?, cursor);
        assert_eq!(c.counts.cache_hit_lines, 5);
    }
    let expected = source(17);
    let files = Images::new(&expected)?;
    let mut c = grouped(&files, 3, Mapping::Direct)?;
    checked(&mut c, 0, 17, &expected)?;
    assert_eq!(checked(&mut c, 1, 16, &expected)?, (0, 1));
    assert_eq!(c.cache.active()?.stream_position()?, 17 * 512);
    assert_eq!(c.counts.cache_read_errors, 0);
    Ok(())
}

#[test]
fn unaligned_max_request_touches_seventeen_verified_lines() -> io::Result<()> {
    let expected = source(129);
    let files = Images::new(&expected)?;
    let mut c = grouped(&files, 17, Mapping::Direct)?;
    checked(&mut c, 0, 128, &expected)?;
    checked(&mut c, 128, 1, &expected)?;
    assert_eq!(checked(&mut c, 1, 128, &expected)?, (0, 2));
    assert_eq!(c.counts.cache_hit_lines, 17);
    let state = c.counts;
    for (force, op) in [(false, SectorOp::ReadOnce), (true, SectorOp::Read)] {
        let reply = c.sector_io_with_sync(1, 128, force, op, |_| Ok(()))?;
        assert!(reply == SectorReply::Data(expected[512..].to_vec()));
    }
    assert_eq!(c.counts.cache_hit_lines, state.cache_hit_lines);
    assert_eq!(c.counts.cache_reads, state.cache_reads);
    c.begin_fill(0)?;
    // Existing reserved-fill path must not take a group, even for other slots.
    assert_eq!(checked(&mut c, 8, 16, &expected)?, (0, 2));
    assert_eq!(c.complete_fill()?, Publication::Published);
    c.stop_cache()?;
    assert_eq!(checked(&mut c, 8, 16, &expected)?, (1, 0));
    Ok(())
}

#[test]
fn a_bad_crc_outside_the_slice_is_repaired_in_logical_lru_order() -> io::Result<()> {
    for background in [false, true] {
        let expected = source(32);
        let files = Images::new(&expected)?;
        let mut c = grouped(&files, 2, Mapping::TwoWayLru)?;
        // Reverse the order on disk. A successful logical read ends on block 1.
        for first in [8, 0] {
            checked(&mut c, first, 1, &expected)?;
        }
        assert_eq!(c.visible, [Some(1), Some(0)]);
        assert_eq!(checked(&mut c, 7, 2, &expected)?, (0, 1));
        assert_eq!(c.victim_way, [1]);
        if background {
            c.enable_background()?;
        }
        // Only the first sector of block 1 will be returned, but its last byte matters too.
        let cache = c.cache.active()?;
        cache.seek(SeekFrom::Start(4095))?;
        cache.write_all(&[expected[8191] ^ 1])?;
        assert_eq!(checked(&mut c, 7, 2, &expected)?, (1, 2));
        assert_eq!(c.counts.checksum_mismatches, 1);
        assert_eq!(c.counts.cache_hit_lines, 3);
        c.collect_fills(true);
        assert_eq!(c.visible, [Some(1), Some(0)]);
        assert_eq!(c.victim_way, [1]);
        assert_eq!(checked(&mut c, 0, 16, &expected)?, (0, 1));
        checked(&mut c, 16, 1, &expected)?;
        c.collect_fills(true);
        assert_eq!(c.visible, [Some(1), Some(2)]);
    }
    Ok(())
}

#[test]
fn short_cache_read_replays_the_whole_request_without_submitting_the_batch() -> io::Result<()> {
    for grouping in [
        ReadGrouping::Reads,
        ReadGrouping::Default,
        ReadGrouping::Misses,
    ] {
        check_short_cache_read(grouping)?;
    }
    Ok(())
}

fn check_short_cache_read(grouping: ReadGrouping) -> io::Result<()> {
    let expected = source(40);
    for count in [22, 30] {
        for fail_origin in [false, true] {
            let files = Images::new(&expected)?;
            let mut c = FileCache::with_mapping(
                files.open("origin.img", true, true)?,
                files.open("cache.img", true, true)?,
                5 * BLOCK_BYTES as u64,
                Mapping::Direct,
            )?;
            match grouping {
                ReadGrouping::Default => {}
                ReadGrouping::Misses => c.enable_miss_coalescing(),
                ReadGrouping::Reads => c.enable_read_coalescing(),
            }
            for block in [0, 2, 3] {
                checked(&mut c, block * 8, 1, &expected)?;
            }
            // A synthetic, internally consistent wrong prefix makes a partial retry observable.
            let sentinel = [0xcc; BLOCK_BYTES];
            write_cache_line(c.cache.active()?, 0, &sentinel)?;
            c.checksums[0] = line_checksum(0, &sentinel);
            c.cache.active()?.set_len(8192 + 17)?;
            if fail_origin {
                c.origin.set_len(8192)?;
            }
            let (send, receipts) = sync_channel(4);
            c.enable_background_with(move |_, _, _| {
                send.send(()).unwrap();
                Ok(())
            })?;
            let before = c.counts;
            let result = c.sector_io(1, count, false, SectorOp::Read);
            if fail_origin {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
            } else {
                let end = (1 + count as usize) * 512;
                assert!(
                    result? == SectorReply::Data(expected[512..end].to_vec()),
                    "{grouping:?} returned an abandoned cache prefix"
                );
                assert_eq!(c.origin.stream_position()?, end as u64);
            }
            assert_eq!(c.counts.cache_reads - before.cache_reads, 2);
            assert_eq!(c.counts.cache_read_errors, 1);
            assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
            assert_eq!(c.counts.cache_hit_lines, before.cache_hit_lines);
            assert!(matches!(c.cache, CacheFile::Off));
            assert!(c.background.is_none() && !c.fill_pending());
            assert_eq!(receipts.try_iter().count(), 0);
        }
    }
    Ok(())
}

#[test]
fn overlapping_write_splits_hits_and_never_serves_old_bytes() -> io::Result<()> {
    for mapping in LAYOUTS {
        let mut expected = source(64);
        let files = Images::new(&expected)?;
        let mut c = grouped(&files, 8, mapping)?;
        checked(&mut c, 0, 64, &expected)?;
        let update = [0xe9; 1024];
        c.sector_io(23, 2, false, SectorOp::Write(&update))?;
        expected[23 * 512..25 * 512].copy_from_slice(&update);
        let (reads, _) = checked(&mut c, 0, 64, &expected)?;
        assert_eq!(reads, 1);
        assert_eq!(c.counts.cache_hit_lines, 6);
        assert_eq!(checked(&mut c, 0, 64, &expected)?, (0, 1));
        assert_eq!(c.counts.cache_hit_lines, 14);
        assert!(fs::read(files.dir.join("origin.img"))? == expected);
    }
    Ok(())
}

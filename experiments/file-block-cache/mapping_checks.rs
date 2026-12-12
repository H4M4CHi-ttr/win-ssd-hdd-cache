use super::*;

fn open(images: &Images, slots: u64, mapping: Mapping) -> io::Result<FileCache> {
    FileCache::with_mapping(
        images.open("origin.img", true, true)?,
        images.open("cache.img", true, true)?,
        slots * BLOCK_BYTES as u64,
        mapping,
    )
}

fn bytes(lines: usize, tail: usize) -> Vec<u8> {
    (0..lines * BLOCK_BYTES + tail)
        .map(|pos| {
            let line = pos / BLOCK_BYTES;
            ((pos % BLOCK_BYTES * 17 + line * 37 + line / 251) % 251) as u8
        })
        .collect()
}

fn check_reads(
    cache: &mut FileCache,
    original: &[u8],
    trace: &[(u64, ReadFrom)],
) -> io::Result<()> {
    for &(block, from) in trace {
        let start = block as usize * BLOCK_BYTES;
        let end = (start + BLOCK_BYTES).min(original.len());
        expect(cache.read_block(block)?, from, &original[start..end]);
    }
    Ok(())
}

#[test]
fn reader_fault_stops_the_batch_on_the_first_cache_write_failure() -> io::Result<()> {
    let original = bytes(16, 0);
    let images = Images::new(&original)?;
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut c = FileCache::with_mapping(
            images.open("origin.img", true, false)?,
            images.open("cache.img", true, false)?,
            65536,
            mapping,
        )?
        .with_io_error_bypass();
        for (first, count) in [(0, 128), (7, 3), (0, 128)] {
            assert_eq!(
                c.sector_io(first, count, false, SectorOp::Read)?,
                SectorReply::Data(
                    original[first as usize * 512..(first as usize + count as usize) * 512]
                        .to_vec()
                )
            );
            assert_eq!(c.counts.cache_write_errors, 1);
            assert!(matches!(c.cache, CacheFile::Off));
        }
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 0));
    }
    Ok(())
}

#[test]
fn reader_fault_keeps_the_lease_and_returns_the_origin_error() -> io::Result<()> {
    let images = Images::new(&bytes(2, 0))?;
    let mut c = images.session()?.with_io_error_bypass();
    c.read_block(0)?;
    c.begin_fill(1)?;
    c.cache.active()?.set_len(0)?;
    c.origin = images.open("origin.img", false, true)?;
    let origin_error = images
        .open("origin.img", false, true)?
        .read_exact(&mut [0])
        .unwrap_err();
    same_error(c.read_block(0).unwrap_err(), origin_error);
    assert_eq!(c.counts.cache_read_errors, 1);
    assert!(matches!(c.cache, CacheFile::Draining(_)));
    assert_eq!(c.complete_fill()?, Publication::Stale);
    assert!(c.visible.iter().all(Option::is_none));
    c.stop_cache()?;
    assert!(matches!(c.cache, CacheFile::Off));
    Ok(())
}

#[test]
fn stopping_keeps_pending_fill_exclusive_until_completion() -> io::Result<()> {
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut original = bytes(4, 0);
        let images = Images::new(&original)?;
        let mut c = open(&images, 2, mapping)?;
        check_reads(
            &mut c,
            &original,
            &[(0, ReadFrom::Origin), (0, ReadFrom::Cache)],
        )?;
        c.begin_fill(1)?;
        for _ in 0..2 {
            assert_eq!(
                c.stop_cache().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            assert!(matches!(c.cache, CacheFile::Draining(_)));
            assert!(c.visible.iter().all(Option::is_none));
            assert!(!c.pending.as_ref().unwrap().publishable);
        }
        let before = c.counts;
        let old = images.cache_bytes(0, 8192)?;
        check_reads(&mut c, &original, &[(0, ReadFrom::Origin)])?;
        assert_eq!(
            c.sector_io(0, 16, false, SectorOp::Read)?,
            SectorReply::Data(original[..8192].to_vec())
        );
        assert_eq!(c.counts.cache_reads, before.cache_reads);
        assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
        assert!(images.cache_bytes(0, 8192)? == old);
        assert!(c.begin_fill(2).is_err());
        // Stopping alone has revoked publication, even without an overlapping write.
        assert_eq!(c.complete_fill()?, Publication::Stale);
        assert!(c.visible.iter().all(Option::is_none));
        assert!(c.complete_fill().is_err());
        assert!(c.begin_fill(0).is_err());
        c.stop_cache()?;
        c.stop_cache()?;
        assert!(matches!(c.cache, CacheFile::Off));
        assert!(c.visible.is_empty() && c.checksums.is_empty() && c.victim_way.is_empty());
        assert!(c.begin_fill(0).is_err());
        let physical = images.cache_bytes(0, 8192)?;
        assert!(physical == original[..8192]);
        // Simulate maintenance through a different ordinary-file handle after
        // the drain. Neither line can rely on the normal write invalidator.
        let mut maintenance = images.open("origin.img", false, true)?;
        maintenance.seek(SeekFrom::Start(4095))?;
        maintenance.write_all(&[0x40, 0x41])?;
        drop(maintenance);
        original[4095..4097].copy_from_slice(&[0x40, 0x41]);
        check_reads(
            &mut c,
            &original,
            &[(1, ReadFrom::Origin), (1, ReadFrom::Origin)],
        )?;
        assert_eq!(
            c.sector_io(0, 16, false, SectorOp::Read)?,
            SectorReply::Data(original[..8192].to_vec())
        );
        assert!(images.cache_bytes(0, 8192)? == physical);
        assert_eq!(c.counts.cache_reads, before.cache_reads);
        drop(c);
        // An old physical fill can remain on disk. The new session starts cold.
        let mut reopened = open(&images, 2, mapping)?;
        check_reads(
            &mut reopened,
            &original,
            &[(1, ReadFrom::Origin), (1, ReadFrom::Cache)],
        )?;
    }
    Ok(())
}

#[test]
fn stopping_releases_after_a_failed_fill_and_preserves_origin_errors() -> io::Result<()> {
    let original = bytes(3, 0);
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    c.cache = CacheFile::Active(images.open("cache.img", true, false)?);
    c.begin_fill(0)?;
    assert_eq!(
        c.stop_cache().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(c.complete_fill().is_err());
    assert_eq!(c.counts.cache_write_errors, 1);
    c.stop_cache()?;
    assert!(matches!(c.cache, CacheFile::Off));

    let change = [0x69; 512];
    assert_eq!(
        c.sector_io(8, 1, true, SectorOp::Write(&change))?,
        SectorReply::Written
    );
    assert_eq!(
        c.sector_io(8, 1, true, SectorOp::Read)?,
        SectorReply::Data(change.to_vec())
    );
    assert_eq!(
        c.sector_io(0, 0, false, SectorOp::Flush)?,
        SectorReply::Flushed
    );
    assert_eq!(c.counts.origin_syncs, 3);
    assert_eq!(
        c.sector_io(0, 1, false, SectorOp::Unmap)
            .unwrap_err()
            .kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(
        c.sector_io(0, 129, false, SectorOp::Read)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    c.origin = images.open("origin.img", false, true)?;
    let expected = images
        .open("origin.img", false, true)?
        .read_exact(&mut [0])
        .unwrap_err();
    same_error(
        c.sector_io(8, 1, false, SectorOp::Read).unwrap_err(),
        expected,
    );
    assert_eq!(c.counts.cache_reads, 0);
    Ok(())
}

#[test]
fn cold_range_uses_one_origin_read_then_validates_each_line() -> io::Result<()> {
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut original = bytes(18, 0);
        let images = Images::new(&original)?;
        let mut c = open(&images, 16, mapping)?;
        let start = BLOCK_BYTES;
        let end = 17 * BLOCK_BYTES;
        let read = |c: &mut FileCache| c.sector_io(8, 128, false, SectorOp::Read);
        let reply = SectorReply::Data(original[start..end].to_vec());
        assert_eq!(read(&mut c)?, reply);
        assert_eq!(c.counts.origin_reads, 1, "{mapping:?}");
        assert_eq!(c.origin.stream_position()?, end as u64);
        assert_eq!(c.counts.cache_reads, 0);
        assert_eq!(read(&mut c)?, reply);
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (1, 16));

        // Damage a byte in line 5 outside the sector used for its next read.
        let mut damage = images.open("cache.img", false, true)?;
        damage.seek(SeekFrom::Start(slot_offset(c.slot(5)) + 3000))?;
        damage.write_all(&[original[5 * BLOCK_BYTES + 3000] ^ 1])?;
        assert_eq!(
            c.sector_io(40, 1, false, SectorOp::Read)?,
            SectorReply::Data(original[5 * BLOCK_BYTES..5 * BLOCK_BYTES + 512].to_vec())
        );
        assert_eq!(
            (c.counts.checksum_mismatches, c.counts.origin_reads),
            (1, 2)
        );

        // Two changed lines in an otherwise warm request must be read from the origin.
        let change = [0xa5; 1024];
        assert_eq!(
            c.sector_io(63, 2, false, SectorOp::Write(&change))?,
            SectorReply::Written
        );
        original[63 * 512..65 * 512].copy_from_slice(&change);
        let before = c.counts;
        assert_eq!(
            read(&mut c)?,
            SectorReply::Data(original[start..end].to_vec())
        );
        assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
        assert_eq!(c.counts.cache_reads - before.cache_reads, 14);
        assert!(fs::read(images.dir.join("origin.img"))? == original);
    }
    Ok(())
}

#[test]
fn cold_range_preserves_replacement_order_when_the_request_wraps() -> io::Result<()> {
    let original = bytes(17, 0);
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        for slots in [1, 2, 3, 5] {
            let images = Images::new(&original)?;
            let reference = Images::new(&original)?;
            let mut c = open(&images, slots, mapping)?;
            let mut lines = open(&reference, slots, mapping)?;
            assert_eq!(
                c.sector_io(8, 128, false, SectorOp::Read)?,
                SectorReply::Data(original[BLOCK_BYTES..].to_vec())
            );
            for block in 1..=16 {
                assert_eq!(lines.read_block(block)?.from, ReadFrom::Origin);
            }
            assert_eq!(c.counts.origin_reads, 1);
            assert_eq!(c.visible, lines.visible);
            assert_eq!(c.victim_way, lines.victim_way);
            assert_eq!(c.checksums, lines.checksums);
            let extent = slots as usize * BLOCK_BYTES;
            assert!(images.cache_bytes(0, extent)? == reference.cache_bytes(0, extent)?);
        }
    }
    Ok(())
}

#[test]
fn cold_range_never_publishes_a_short_origin_read() -> io::Result<()> {
    let original = bytes(3, 0);
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    // Verify every byte of both lines preallocated by Images::new.
    let sentinel = vec![0xa5; 2 * BLOCK_BYTES];
    c.cache.active()?.write_all(&sentinel)?;
    c.origin.set_len((2 * BLOCK_BYTES + 512) as u64)?;
    assert_eq!(
        c.sector_io(8, 16, false, SectorOp::Read)
            .unwrap_err()
            .kind(),
        io::ErrorKind::UnexpectedEof
    );
    assert_eq!(c.visible, [None, None]);
    assert_eq!(c.counts.origin_reads, 1);
    assert!(fs::read(images.dir.join("cache.img"))? == sentinel);
    Ok(())
}

#[test]
fn cold_range_keeps_cache_errors_optional_and_pending_fills_exclusive() -> io::Result<()> {
    let original = bytes(4, 0);
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    c.cache = CacheFile::Active(images.open("cache.img", true, false)?);
    let reply = SectorReply::Data(original[..2 * BLOCK_BYTES].to_vec());
    assert_eq!(c.sector_io(0, 16, false, SectorOp::Read)?, reply);
    assert_eq!((c.counts.origin_reads, c.counts.cache_write_errors), (1, 2));
    assert_eq!(c.visible, [None, None]);
    c.cache = CacheFile::Active(images.open("cache.img", true, true)?);
    c.begin_fill(2)?;
    let before = c.counts;
    assert_eq!(c.sector_io(0, 16, false, SectorOp::Read)?, reply);
    assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
    assert_eq!(c.visible, [None, None]);
    assert_eq!(c.complete_fill()?, Publication::Published);
    check_reads(&mut c, &original, &[(2, ReadFrom::Cache)])
}

#[test]
fn a_miss_cannot_evict_a_later_hit_in_the_same_sector_read() -> io::Result<()> {
    // Line 2 is the LRU victim and the last (partial) line of this request.
    // Line 0 collides with it in both layouts.
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut original = bytes(2, 512);
        let images = Images::new(&original)?;
        let mut c = open(&images, 2, mapping)?;
        check_reads(
            &mut c,
            &original,
            &[(2, ReadFrom::Origin), (1, ReadFrom::Origin)],
        )?;
        let resident = images.cache_bytes(0, 2 * BLOCK_BYTES)?;
        let before = c.counts;
        assert_eq!(
            c.sector_io(7, 10, false, SectorOp::Read)?,
            SectorReply::Data(original[7 * 512..].to_vec())
        );
        assert_eq!(
            (
                c.counts.origin_reads - before.origin_reads,
                c.counts.cache_reads - before.cache_reads
            ),
            (1, 2),
            "{mapping:?}"
        );
        assert_eq!(images.cache_bytes(0, 2 * BLOCK_BYTES)?, resident);

        // Avoiding eviction never exempts the line from write-invalidation.
        let patch = [original[16 * 512] ^ 0xff; 512];
        assert_eq!(
            c.sector_io(16, 1, false, SectorOp::Write(&patch))?,
            SectorReply::Written
        );
        original[16 * 512..].copy_from_slice(&patch);
        check_reads(
            &mut c,
            &original,
            &[
                (1, ReadFrom::Cache),
                (2, ReadFrom::Origin),
                (2, ReadFrom::Cache),
            ],
        )?;
        assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    }
    Ok(())
}

#[test]
fn a_victim_just_beyond_the_read_is_still_replaced() -> io::Result<()> {
    let original = bytes(3, 0);
    let images = Images::new(&original)?;
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut c = open(&images, 2, mapping)?;
        check_reads(
            &mut c,
            &original,
            &[(2, ReadFrom::Origin), (1, ReadFrom::Origin)],
        )?;
        // Ends exactly at the start of line 2.
        assert_eq!(
            c.sector_io(7, 9, false, SectorOp::Read)?,
            SectorReply::Data(original[7 * 512..16 * 512].to_vec())
        );
        check_reads(
            &mut c,
            &original,
            &[(0, ReadFrom::Cache), (1, ReadFrom::Cache)],
        )?;
    }
    Ok(())
}

#[test]
fn a_protected_later_hit_still_requires_a_full_checksum() -> io::Result<()> {
    let original = bytes(3, 0);
    let images = Images::new(&original)?;
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut c = open(&images, 2, mapping)?;
        check_reads(
            &mut c,
            &original,
            &[(2, ReadFrom::Origin), (1, ReadFrom::Origin)],
        )?;
        // The damaged byte is in the last line but outside its requested sector.
        let mut damage = images.open("cache.img", false, true)?;
        damage.seek(SeekFrom::Start(3000))?;
        damage.write_all(&[original[2 * BLOCK_BYTES + 3000] ^ 1])?;
        let before = c.counts;
        assert_eq!(
            c.sector_io(7, 10, false, SectorOp::Read)?,
            SectorReply::Data(original[7 * 512..17 * 512].to_vec())
        );
        assert_eq!(c.counts.checksum_mismatches, 1);
        assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
        check_reads(&mut c, &original, &[(2, ReadFrom::Cache)])?;
    }
    Ok(())
}

#[test]
fn equal_capacity_traces_distinguish_conflicts_and_replacement() -> io::Result<()> {
    let original = bytes(513, 0);
    let scan: Vec<_> = (0..256).map(|i| (i * 73) % 256).collect();
    // Two-way merges pairs of direct-mapped sets. Three contenders can therefore
    // evict a line that was protected in its own direct-mapped slot.
    for (label, order, direct_misses, two_way_misses) in [
        ("two_conflicts", &[0, 256][..], 1024, 2),
        ("three_one_set", &[0, 256, 512][..], 1024, 1024),
        ("protected_direct_line", &[0, 128, 256][..], 684, 1024),
        ("permuted_working_set", scan.as_slice(), 256, 256),
    ] {
        for (mapping, misses) in [
            (Mapping::Direct, direct_misses),
            (Mapping::TwoWayLru, two_way_misses),
        ] {
            let images = Images::new(&original)?;
            let mut cache = open(&images, 256, mapping)?;
            let mut witnessed_origin = 0;
            for &line in order.iter().cycle().take(1024) {
                let start = line * BLOCK_BYTES;
                cache.origin.seek(SeekFrom::Start(1))?;
                let reply = cache.sector_io(line as u64 * 8, 8, false, SectorOp::Read)?;
                assert_eq!(
                    reply,
                    SectorReply::Data(original[start..start + BLOCK_BYTES].to_vec())
                );
                let end = cache.origin.stream_position()?;
                if end != 1 {
                    assert_eq!(end, (start + BLOCK_BYTES) as u64);
                    witnessed_origin += 1;
                }
            }
            assert_eq!(witnessed_origin, misses);
            assert_eq!(
                (cache.counts.origin_reads, cache.counts.cache_reads),
                (misses, 1024 - misses)
            );
            assert!(cache.cache.active()?.metadata()?.len() <= 256 * BLOCK_BYTES as u64);
            assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
            println!(
                "MAPPING {label} {mapping:?} origin={misses} hits={}",
                1024 - misses
            );
        }
    }
    Ok(())
}

#[test]
fn a_verified_hit_changes_the_next_victim() -> io::Result<()> {
    use ReadFrom::{Cache, Origin};
    let original = bytes(9, 0);
    let images = Images::new(&original)?;
    let mut cache = open(&images, 4, Mapping::TwoWayLru)?;
    check_reads(
        &mut cache,
        &original,
        &[
            (0, Origin),
            (4, Origin),
            (0, Cache),
            (8, Origin),
            (0, Cache),
            (4, Origin),
            (0, Cache),
        ],
    )?;
    // A read from the still-warm line cannot consult the origin.
    cache.origin = images.open("origin.img", false, true)?;
    check_reads(&mut cache, &original, &[(4, Cache), (0, Cache)])
}

#[test]
fn held_fill_keeps_its_reserved_way_when_the_other_way_fails_crc() -> io::Result<()> {
    use ReadFrom::{Cache, Origin};
    let original = bytes(9, 0);
    let images = Images::new(&original)?;
    let mut c = open(&images, 4, Mapping::TwoWayLru)?;
    check_reads(&mut c, &original, &[(0, Origin), (4, Origin), (0, Cache)])?;
    c.begin_fill(8)?; // Way 1 belonged to the least recently used line, 4.
    let mut f = images.open("cache.img", false, true)?;
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&[original[0] ^ 1])?;
    check_reads(&mut c, &original, &[(0, Origin)])?;
    assert_eq!(c.counts.checksum_mismatches, 1);
    assert_eq!(c.complete_fill()?, Publication::Published);
    assert_eq!(
        images.cache_bytes(BLOCK_BYTES as u64, BLOCK_BYTES)?,
        original[8 * BLOCK_BYTES..9 * BLOCK_BYTES]
    );
    check_reads(&mut c, &original, &[(8, Cache), (0, Origin), (8, Cache)])
}

#[test]
fn a_wrapped_partial_write_revokes_only_overlapping_ways_and_the_held_fill() -> io::Result<()> {
    use ReadFrom::{Cache, Origin};
    let mut original = bytes(4, 0);
    let images = Images::new(&original)?;
    let mut c = open(&images, 4, Mapping::TwoWayLru)?;
    check_reads(
        &mut c,
        &original,
        &[(0, Origin), (1, Origin), (2, Origin), (3, Origin)],
    )?;
    c.begin_fill(2)?;
    let start = 2 * BLOCK_BYTES - 1; // Last byte of line 1, first byte of line 2.
    let e = c
        .write_at_with(start as u64, &[0x31, 0x32], |f, data| {
            f.write_all(&data[..1])?;
            Err(io::ErrorKind::WriteZero.into())
        })
        .unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::WriteZero);
    original[start] = 0x31;
    assert_eq!(c.complete_fill()?, Publication::Stale);
    check_reads(
        &mut c,
        &original,
        &[(0, Cache), (3, Cache), (1, Origin), (2, Origin)],
    )?;
    let full = vec![0x8d; original.len()];
    c.write_at(0, &full)?;
    check_reads(
        &mut c,
        &full,
        &[(0, Origin), (1, Origin), (2, Origin), (3, Origin)],
    )?;
    assert_eq!(fs::read(images.dir.join("origin.img"))?, full);
    Ok(())
}

#[test]
fn an_odd_budget_uses_the_final_singleton_without_touching_the_guard() -> io::Result<()> {
    use ReadFrom::{Cache, Origin};
    let original = bytes(4, 23);
    let images = Images::new(&original)?;
    let extent = 3 * BLOCK_BYTES;
    let mut backing = images.open("cache.img", true, true)?;
    backing.seek(SeekFrom::Start(extent as u64))?;
    backing.write_all(&[0xdc; 43])?;
    let mut c = open(&images, 3, Mapping::TwoWayLru)?;
    check_reads(
        &mut c,
        &original,
        &[
            (0, Origin),
            (4, Origin),
            (0, Cache),
            (4, Cache),
            (1, Origin),
            (3, Origin),
            (1, Origin),
            (0, Cache),
            (4, Cache),
        ],
    )?;
    assert_eq!(
        images.cache_bytes((2 * BLOCK_BYTES) as u64, BLOCK_BYTES)?,
        original[BLOCK_BYTES..2 * BLOCK_BYTES]
    );
    let suffix = images.cache_bytes(BLOCK_BYTES as u64, 2 * BLOCK_BYTES + 43)?;
    drop(c);
    let mut single = open(&images, 1, Mapping::TwoWayLru)?;
    check_reads(
        &mut single,
        &original,
        &[(4, Origin), (4, Cache), (0, Origin), (4, Origin)],
    )?;
    assert_eq!(
        images.cache_bytes(BLOCK_BYTES as u64, suffix.len())?,
        suffix
    );
    assert_eq!(images.cache_bytes(extent as u64, 43)?, [0xdc; 43]);
    assert_eq!(backing.metadata()?.len(), (extent + 43) as u64);
    Ok(())
}

#[test]
fn an_unsuccessful_replacement_preserves_the_other_resident_way() -> io::Result<()> {
    use ReadFrom::{Cache, Origin};
    let original = bytes(9, 0);
    let images = Images::new(&original)?;
    let mut c = open(&images, 4, Mapping::TwoWayLru)?;
    check_reads(&mut c, &original, &[(0, Origin), (4, Origin), (0, Cache)])?;
    c.cache = CacheFile::Active(images.open("cache.img", true, false)?);
    check_reads(&mut c, &original, &[(8, Origin), (0, Cache), (4, Origin)])?;
    assert_eq!(c.counts.cache_write_errors, 2);
    c.cache = CacheFile::Active(images.open("cache.img", true, true)?);
    check_reads(&mut c, &original, &[(8, Origin), (8, Cache), (0, Cache)])?;
    assert_eq!(c.counts.checksum_mismatches, 0);
    Ok(())
}

#[test]
fn a_resident_tag_is_selected_before_an_empty_neighbor() -> io::Result<()> {
    use ReadFrom::{Cache, Origin};
    let mut original = bytes(6, 0);
    let images = Images::new(&original)?;
    let mut c = open(&images, 5, Mapping::TwoWayLru)?;
    // Five slots make three sets. Reduce the full block number before narrowing.
    assert_eq!(c.set_slots(1_u64 << 32), 2..4);
    check_reads(&mut c, &original, &[(0, Origin), (3, Origin)])?;
    c.write_at(0, b"z")?; // Way 0 now empty; way 1 still has line 3.
    original[0] = b'z';
    c.begin_fill(3)?;
    check_reads(&mut c, &original, &[(3, Origin)])?;
    assert_eq!(c.complete_fill()?, Publication::Published);
    check_reads(&mut c, &original, &[(3, Cache), (0, Origin), (3, Cache)])?;
    Ok(())
}

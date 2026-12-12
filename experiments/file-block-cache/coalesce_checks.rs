//! Ordinary-file sector reads that mix cache hits with consecutive misses.
use super::*;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

const LAYOUTS: [Mapping; 2] = [Mapping::Direct, Mapping::TwoWayLru];

#[path = "hit_run_checks.rs"]
mod hit_run_checks;

fn source(sectors: usize) -> Vec<u8> {
    (0..sectors * 512)
        .map(|i| ((i * 53 + i / 512 * 97 + i / BLOCK_BYTES) % 251) as u8)
        .collect()
}

fn session(files: &Images, slots: u64, policy: Mapping) -> io::Result<FileCache> {
    let mut c = FileCache::with_mapping(
        files.open("origin.img", true, true)?,
        files.open("cache.img", true, true)?,
        slots * BLOCK_BYTES as u64,
        policy,
    )?;
    c.enable_miss_coalescing();
    Ok(c)
}

fn checked(c: &mut FileCache, lba: u64, count: u32, expected: &[u8]) -> io::Result<(u64, u64)> {
    let was = c.counts;
    let SectorReply::Data(bytes) = c.sector_io(lba, count, false, SectorOp::Read)? else {
        panic!("missing sector reply");
    };
    let pos = lba as usize * 512;
    assert!(
        bytes == expected[pos..pos + count as usize * 512],
        "bad slice {lba}+{count}"
    );
    Ok((
        c.counts.origin_reads - was.origin_reads,
        c.counts.cache_reads - was.cache_reads,
    ))
}

#[test]
fn adjacent_misses_stop_at_each_resident_line() -> io::Result<()> {
    let expected = source(128);
    for mapping in LAYOUTS {
        for background in [false, true] {
            let files = Images::new(&expected)?;
            let mut c = session(&files, 16, mapping)?;
            if background {
                c.enable_background()?;
            }
            for first in [0, 40, 80, 120] {
                checked(&mut c, first, 1, &expected)?;
                c.collect_fills(true);
            }
            assert_eq!(checked(&mut c, 0, 128, &expected)?, (3, 4));
            // The final hit must not be fetched speculatively from the origin.
            assert_eq!(c.origin.stream_position()?, 15 * 4096);
            assert_eq!(c.fill_pending(), background);
            c.collect_fills(true);
            assert_eq!(checked(&mut c, 0, 128, &expected)?, (0, 16));
            println!(
                "MIXED {mapping:?} background={background} origin_runs=3 verified_hits=4 warm_hits=16"
            );
        }
    }
    Ok(())
}

#[test]
fn split_at_sixteen_lines_with_partial_head_and_short_tail() -> io::Result<()> {
    let bytes = source(131);
    for layout in LAYOUTS {
        let files = Images::new(&bytes)?;
        let mut c = session(&files, 17, layout)?;
        assert_eq!(checked(&mut c, 3, 128, &bytes)?, (2, 0));
        assert_eq!(c.origin.stream_position()?, bytes.len() as u64);
        assert_eq!(checked(&mut c, 0, 3, &bytes)?, (0, 1));
        assert_eq!(checked(&mut c, 3, 128, &bytes)?, (0, 17));
        let slot = c.slot(16);
        assert!(files.cache_bytes(slot_offset(slot), 1536)? == bytes[65536..]);
        let mut c = session(&files, 17, layout)?;
        assert_eq!(checked(&mut c, 9, 122, &bytes)?, (1, 0));
        assert_eq!(checked(&mut c, 128, 3, &bytes)?, (0, 1));
    }
    Ok(())
}

#[test]
fn later_hit_survives_conflicts_and_unrequested_bytes_are_verified() -> io::Result<()> {
    let bytes = source(40);
    for layout in LAYOUTS {
        for background in [false, true] {
            let files = Images::new(&bytes)?;
            let mut c = session(&files, 2, layout)?;
            if background {
                c.enable_background()?;
            }
            checked(&mut c, 32, 1, &bytes)?;
            c.collect_fills(true);
            let slot = c.slot(4);
            // All earlier lines compete for a way. Preserve the hit in the last sector range.
            assert_eq!(checked(&mut c, 1, 32, &bytes)?, (1, 1));
            assert_eq!(c.origin.stream_position()?, 4 * 4096);
            c.collect_fills(true);
            assert_eq!(c.visible[slot], Some(4));
            let mut other = files.open("cache.img", false, true)?;
            other.seek(SeekFrom::Start(slot_offset(slot) + 3400))?;
            other.write_all(&[bytes[4 * 4096 + 3400] ^ 1])?;
            let before = c.counts;
            checked(&mut c, 1, 32, &bytes)?;
            assert_eq!(c.counts.checksum_mismatches - before.checksum_mismatches, 1);
            c.collect_fills(true);
            assert_eq!(checked(&mut c, 32, 1, &bytes)?, (0, 1));
        }
    }
    Ok(())
}

#[test]
fn short_read_never_populates_the_failed_run() -> io::Result<()> {
    let bytes = source(40);
    for background in [false, true] {
        let files = Images::new(&bytes)?;
        let mut c = session(&files, 5, Mapping::Direct)?;
        if background {
            c.enable_background()?;
        }
        checked(&mut c, 0, 1, &bytes)?;
        c.collect_fills(true);
        let valid = c.visible.clone();
        let disk = fs::read(files.dir.join("cache.img"))?;
        c.origin.set_len(4 * 4096 + 512)?;
        let err = c.sector_io(0, 40, false, SectorOp::Read).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (2, 1));
        assert!(!c.fill_pending());
        assert_eq!(c.visible, valid);
        assert!(fs::read(files.dir.join("cache.img"))? == disk);
    }
    Ok(())
}

#[test]
fn invalidation_across_a_boundary_only_refetches_the_changed_pair() -> io::Result<()> {
    for layout in LAYOUTS {
        let mut expected = source(128);
        let files = Images::new(&expected)?;
        let mut c = session(&files, 16, layout)?;
        assert_eq!(checked(&mut c, 0, 128, &expected)?, (1, 0));
        let update = [0x4d; 1024];
        c.sector_io(63, 2, true, SectorOp::Write(&update))?;
        expected[63 * 512..65 * 512].copy_from_slice(&update);
        assert_eq!(c.counts.origin_syncs, 1);
        assert_eq!(checked(&mut c, 0, 128, &expected)?, (1, 14));
        assert_eq!(c.origin.stream_position()?, 9 * 4096);
        assert_eq!(checked(&mut c, 0, 128, &expected)?, (0, 16));
        let failed = c.sector_io_with_origin(
            31,
            2,
            false,
            SectorOp::Write(&[0xc7; 1024]),
            |file, src| {
                file.write_all(&src[..17])?;
                Err(io::Error::other("partial"))
            },
            |_| panic!("no flush"),
        );
        assert_eq!(failed.unwrap_err().to_string(), "partial");
        expected[31 * 512..31 * 512 + 17].fill(0xc7);
        assert_eq!(checked(&mut c, 0, 128, &expected)?, (1, 14));
        assert!(fs::read(files.dir.join("origin.img"))? == expected);
    }
    Ok(())
}

#[test]
fn queued_mixed_fill_cannot_republish_either_overlapping_line() -> io::Result<()> {
    for layout in LAYOUTS {
        let mut expected = source(48);
        let files = Images::new(&expected)?;
        let mut c = session(&files, 6, layout)?;
        for first in [0, 40] {
            checked(&mut c, first, 1, &expected)?;
        }
        let (notify, started) = sync_channel(1);
        let (release, wait) = sync_channel(1);
        let mut paused = false;
        c.enable_background_with(move |f, slot, b| {
            if !paused {
                paused = true;
                notify.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            write_cache_line(f, slot, b)
        })?;
        let delta = checked(&mut c, 0, 48, &expected)?;
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let change = [0xad; 1024];
        c.sector_io(15, 2, false, SectorOp::Write(&change))?;
        expected[15 * 512..17 * 512].copy_from_slice(&change);
        let while_busy = checked(&mut c, 0, 48, &expected)?;
        release.send(()).unwrap();
        c.collect_fills(true);
        assert_eq!(delta, (1, 2));
        assert_eq!(while_busy, (1, 0));
        assert_eq!(c.visible.iter().filter(|tag| tag.is_some()).count(), 4);
        assert_eq!(checked(&mut c, 0, 48, &expected)?, (1, 4));
        c.collect_fills(true);
        assert_eq!(checked(&mut c, 0, 48, &expected)?, (0, 6));
    }
    Ok(())
}

#[test]
fn failed_cache_read_cannot_publish_earlier_queued_misses() -> io::Result<()> {
    let data = source(40);
    for layout in LAYOUTS {
        let files = Images::new(&data)?;
        let mut c = session(&files, 5, layout)?;
        checked(&mut c, 16, 1, &data)?;
        c.enable_background()?;
        // Two misses start a private batch. The following tag still needs a full read.
        c.cache.active()?.set_len(0)?;
        let (_, attempts) = checked(&mut c, 0, 40, &data)?;
        assert_eq!(attempts, 1);
        assert_eq!(c.counts.cache_read_errors, 1);
        assert!(matches!(c.cache, CacheFile::Off));
        assert!(!c.fill_pending() && c.background.is_none());
        assert_eq!(fs::metadata(files.dir.join("cache.img"))?.len(), 0);
        assert_eq!(checked(&mut c, 0, 40, &data)?, (1, 0));
    }
    Ok(())
}

#[test]
fn synchronous_fill_error_preserves_the_run_and_bypasses_later_hits() -> io::Result<()> {
    let data = source(48);
    let files = Images::new(&data)?;
    let mut c = session(&files, 6, Mapping::Direct)?.with_io_error_bypass();
    checked(&mut c, 24, 1, &data)?;
    c.cache = CacheFile::Active(files.open("cache.img", true, false)?);
    let (_, attempts) = checked(&mut c, 1, 46, &data)?;
    assert_eq!(attempts, 0);
    assert_eq!(c.counts.cache_write_errors, 1);
    assert!(matches!(c.cache, CacheFile::Off));
    assert_eq!(checked(&mut c, 0, 48, &data)?, (1, 0));
    Ok(())
}

#[test]
fn one_time_forced_and_reserved_reads_keep_their_own_contracts() -> io::Result<()> {
    let data = source(64);
    let files = Images::new(&data)?;
    let mut c = session(&files, 8, Mapping::TwoWayLru)?;
    checked(&mut c, 0, 1, &data)?;
    c.begin_fill(6)?;
    let state = (c.visible.clone(), c.victim_way.clone());
    assert_eq!(checked(&mut c, 0, 40, &data)?, (4, 1));
    let before = c.counts;
    for (force, op) in [(false, SectorOp::ReadOnce), (true, SectorOp::Read)] {
        let response = c.sector_io_with_sync(2, 34, force, op, |_| Ok(()))?;
        assert!(response == SectorReply::Data(data[2 * 512..36 * 512].to_vec()));
    }
    assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
    assert_eq!(c.counts.cache_reads, before.cache_reads);
    assert_eq!(c.counts.origin_syncs, 1);
    assert_eq!(c.visible, state.0);
    assert_eq!(c.victim_way, state.1);
    assert_eq!(c.complete_fill()?, Publication::Published);
    assert_eq!(checked(&mut c, 48, 1, &data)?, (0, 1));
    Ok(())
}

#[test]
fn mixed_traffic_matches_origin_bytes_and_legacy_placement() -> io::Result<()> {
    // One reference for bytes, a separate old-mode cache for admission and eviction order.
    let mut requests = 0;
    let mut legacy_reads = 0;
    let mut grouped_reads = 0;
    let mut individual_cache_reads = 0;
    let mut grouped_cache_reads = 0;
    for layout in LAYOUTS {
        for slots in [1, 2, 3, 5, 16, 17, 64] {
            for background in [false, true] {
                let mut data = source(259);
                let a = Images::new(&data)?;
                let b = Images::new(&data)?;
                let d = Images::new(&data)?;
                let mut both = session(&d, slots, layout)?;
                both.enable_read_coalescing();
                let mut cache = session(&a, slots, layout)?;
                let mut legacy = FileCache::with_mapping(
                    b.open("origin.img", true, true)?,
                    b.open("cache.img", true, true)?,
                    slots * 4096,
                    layout,
                )?;
                if background {
                    cache.enable_background()?;
                    legacy.enable_background()?;
                    both.enable_background()?;
                }
                for i in 0..64 {
                    if i % 5 == 3 {
                        let lba = (i * 71 + 7) % 257;
                        let change = [(i + 80) as u8; 1024];
                        for reader in [&mut cache, &mut legacy, &mut both] {
                            reader.sector_io(lba, 2, false, SectorOp::Write(&change))?;
                        }
                        let start = lba as usize * 512;
                        data[start..start + 1024].copy_from_slice(&change);
                    }
                    let count = [1, 2, 7, 8, 9, 12, 17, 31, 55, 64, 127, 128][i as usize % 12];
                    let first = (i * 79 + 23) % (260 - u64::from(count));
                    let (old_reads, old_hits) = checked(&mut legacy, first, count, &data)?;
                    let (new_reads, new_hits) = checked(&mut cache, first, count, &data)?;
                    let previous_hits = both.counts.cache_hit_lines;
                    let (both_reads, attempts) = checked(&mut both, first, count, &data)?;
                    assert_eq!(new_hits, old_hits);
                    assert_eq!(both_reads, new_reads);
                    assert_eq!(both.counts.cache_hit_lines - previous_hits, old_hits);
                    assert!(attempts <= new_hits);
                    individual_cache_reads += new_hits;
                    grouped_cache_reads += attempts;
                    assert!(new_reads <= old_reads);
                    legacy_reads += old_reads;
                    grouped_reads += new_reads;
                    requests += 1;
                    for reader in [&mut cache, &mut legacy, &mut both] {
                        reader.collect_fills(true);
                    }
                    assert_eq!(cache.visible, legacy.visible);
                    assert_eq!(cache.victim_way, legacy.victim_way);
                    assert_eq!(cache.checksums, legacy.checksums);
                    assert_eq!(both.visible, legacy.visible);
                    assert_eq!(both.victim_way, legacy.victim_way);
                    assert_eq!(both.checksums, legacy.checksums);
                }
                for files in [&a, &b, &d] {
                    assert!(fs::read(files.dir.join("origin.img"))? == data);
                }
                assert!(fs::read(a.dir.join("cache.img"))? == fs::read(b.dir.join("cache.img"))?);
                assert!(fs::read(d.dir.join("cache.img"))? == fs::read(b.dir.join("cache.img"))?);
            }
        }
    }
    assert!(grouped_reads < legacy_reads);
    assert!(grouped_cache_reads < individual_cache_reads);
    println!(
        "CACHE_READS verified_lines={individual_cache_reads} grouped_attempts={grouped_cache_reads}"
    );
    println!(
        "COALESCED requests={requests} reference_reads={legacy_reads} grouped_reads={grouped_reads}"
    );
    Ok(())
}

#[test]
fn a_short_later_run_keeps_only_completed_synchronous_fills() -> io::Result<()> {
    let bytes = source(48);
    for layout in LAYOUTS {
        for background in [false, true] {
            let files = Images::new(&bytes)?;
            let mut c = session(&files, 6, layout)?;
            checked(&mut c, 16, 1, &bytes)?;
            if background {
                c.enable_background()?;
            }
            let before = c.visible.clone();
            let old_cache = fs::read(files.dir.join("cache.img"))?;
            // Lines 0 and 1 succeed, line 2 hits, lines 3..=5 end in a short read.
            c.origin.set_len(5 * 4096 + 512)?;
            let error = c.sector_io(0, 48, false, SectorOp::Read).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
            assert_eq!((c.counts.origin_reads, c.counts.cache_reads), (3, 1));
            assert!(!c.fill_pending());
            assert!(c.visible.contains(&Some(2)));
            for block in 3..=5 {
                assert!(!c.visible.contains(&Some(block)));
            }
            if background {
                assert_eq!(c.visible, before);
                c.stop_cache()?;
                assert!(fs::read(files.dir.join("cache.img"))? == old_cache);
            } else {
                for block in 0..=1 {
                    let slot = c.slot(block);
                    assert_eq!(c.visible[slot], Some(block));
                    let pos = block as usize * BLOCK_BYTES;
                    assert!(
                        files.cache_bytes(slot_offset(slot), BLOCK_BYTES)?
                            == bytes[pos..pos + BLOCK_BYTES]
                    );
                }
                assert_eq!(checked(&mut c, 0, 24, &bytes)?, (0, 3));
            }
        }
    }
    Ok(())
}

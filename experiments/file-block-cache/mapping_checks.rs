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
            assert!(cache.cache.metadata()?.len() <= 256 * BLOCK_BYTES as u64);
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
    c.cache = images.open("cache.img", true, false)?;
    check_reads(&mut c, &original, &[(8, Origin), (0, Cache), (4, Origin)])?;
    assert_eq!(c.counts.cache_write_errors, 2);
    c.cache = images.open("cache.img", true, true)?;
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

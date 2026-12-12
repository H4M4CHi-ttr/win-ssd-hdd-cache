use super::*;

fn open(images: &Images, bytes: u64) -> io::Result<FileCache> {
    FileCache::with_cache_bytes(
        images.open("origin.img", true, true)?,
        images.open("cache.img", true, true)?,
        bytes,
    )
}

fn image(lines: usize, tail: usize) -> Vec<u8> {
    (0..lines * BLOCK_BYTES + tail)
        .map(|pos| ((pos / BLOCK_BYTES * 37 + pos % BLOCK_BYTES * 13) % 251) as u8)
        .collect()
}

fn check_trace(
    name: &str,
    original: &[u8],
    slots: u64,
    order: &[usize],
    expected_origin: u64,
    expected_file_len: u64,
) -> io::Result<()> {
    let images = Images::new(original)?;
    images.open("cache.img", false, true)?.set_len(0)?;
    let mut c = open(&images, slots * 4096)?;
    let mut physical_hits = 0;
    for &line in order.iter().cycle().take(1024) {
        let start = line * BLOCK_BYTES;
        c.origin.seek(SeekFrom::Start(1))?;
        let reply = c.sector_io(line as u64 * 8, 8, false, SectorOp::Read)?;
        assert_eq!(
            reply,
            SectorReply::Data(original[start..start + BLOCK_BYTES].to_vec())
        );
        match c.origin.stream_position()? {
            1 => physical_hits += 1,
            end => assert_eq!(end, (start + BLOCK_BYTES) as u64),
        }
    }
    assert_eq!(
        (c.counts.origin_reads, c.counts.cache_reads),
        (expected_origin, 1024 - expected_origin)
    );
    assert_eq!(physical_hits, 1024 - expected_origin);
    assert_eq!(c.cache.active()?.metadata()?.len(), expected_file_len);
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    println!(
        "CAPACITY workload={name} lines={slots} reads=1024 origin={} hits={physical_hits}",
        c.counts.origin_reads
    );
    Ok(())
}

#[test]
fn the_same_eight_line_cycle_has_hand_derived_io_counts() -> io::Result<()> {
    let original = image(8, 0);
    for (slots, expected_origin) in [(1, 1024), (2, 1024), (3, 1024), (7, 262), (8, 8)] {
        check_trace(
            "eight",
            &original,
            slots,
            &[0, 1, 2, 3, 4, 5, 6, 7],
            expected_origin,
            slots * 4096,
        )?;
    }
    Ok(())
}

#[test]
fn a_mib_working_set_can_fit_but_two_aliased_blocks_still_collide() -> io::Result<()> {
    let original = image(257, 0);
    // Multiplication by an odd number permutes all 256 lines. Four passes read each line four times.
    let working_set: Vec<_> = (0..256).map(|n| n * 73 % 256).collect();
    check_trace("permuted", &original, 8, &working_set, 1024, 8 * 4096)?;
    check_trace("permuted", &original, 256, &working_set, 256, 256 * 4096)?;
    // With 256 slots, these two block numbers always replace each other in slot zero.
    check_trace("aliased", &original, 256, &[0, 256], 1024, 4096)
}

#[test]
fn modulo_wrap_invalidates_overlaps_and_preserves_aliases() -> io::Result<()> {
    let mut original = image(9, 0);
    let images = Images::new(&original)?;
    let mut c = open(&images, 3 * 4096)?;
    for block in [6, 7, 8] {
        assert_eq!(c.read_block(block)?.from, ReadFrom::Origin);
    }
    c.begin_fill(7)?;
    // Lines 5 and 6 map to slots 2 and 0. The slot-2 occupant is actually line 8.
    let pos = 6 * BLOCK_BYTES - 1;
    c.write_at(pos as u64, b"XY")?;
    original[pos..pos + 2].copy_from_slice(b"XY");
    assert_eq!(c.complete_fill()?, Publication::Published);
    for (block, from) in [
        (7, ReadFrom::Cache),
        (8, ReadFrom::Cache),
        (6, ReadFrom::Origin),
    ] {
        let offset = block as usize * BLOCK_BYTES;
        expect(
            c.read_block(block)?,
            from,
            &original[offset..offset + BLOCK_BYTES],
        );
    }
    // A write longer than the cache applies only one byte before returning an error.
    c.begin_fill(8)?;
    let start = 2 * BLOCK_BYTES;
    let extent = vec![0x67; 7 * BLOCK_BYTES];
    let err = c
        .write_at_with(start as u64, &extent, |f, bytes| {
            f.write_all(&bytes[..1])?;
            Err(io::ErrorKind::WriteZero.into())
        })
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::WriteZero);
    original[start] = extent[0];
    assert_eq!(c.complete_fill()?, Publication::Stale);
    for block in [6, 7, 8] {
        let offset = block as usize * BLOCK_BYTES;
        expect(
            c.read_block(block)?,
            ReadFrom::Origin,
            &original[offset..offset + BLOCK_BYTES],
        );
    }
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn short_tail_repair_and_reopen_stay_within_the_requested_extent() -> io::Result<()> {
    let mut original = image(5, 23);
    let images = Images::new(&original)?;
    let extent = 3 * BLOCK_BYTES;
    let guard = [0xd5; 67];
    let mut backing = images.open("cache.img", true, true)?;
    backing.seek(SeekFrom::Start(extent as u64))?;
    backing.write_all(&guard)?;
    let mut c = open(&images, extent as u64)?;
    let tail = &original[5 * BLOCK_BYTES..];
    assert_eq!(c.read_block(2)?.from, ReadFrom::Origin);
    expect(c.read_block(5)?, ReadFrom::Origin, tail);
    assert_eq!(
        images.cache_bytes((2 * BLOCK_BYTES) as u64, tail.len())?,
        tail
    );
    backing.seek(SeekFrom::Start((2 * BLOCK_BYTES + 22) as u64))?;
    backing.write_all(&[tail[22] ^ 1])?;
    expect(c.read_block(5)?, ReadFrom::Origin, tail);
    assert_eq!(c.counts.checksum_mismatches, 1);
    expect(c.read_block(5)?, ReadFrom::Cache, tail);
    drop(c);

    original[5 * BLOCK_BYTES] ^= 0x80;
    let mut origin = images.open("origin.img", false, true)?;
    origin.seek(SeekFrom::Start((5 * BLOCK_BYTES) as u64))?;
    origin.write_all(&original[5 * BLOCK_BYTES..])?;
    drop(origin);
    let untouched_suffix = images.cache_bytes(4096, extent + guard.len() - 4096)?;
    let mut smaller = open(&images, 4096)?;
    expect(
        smaller.read_block(5)?,
        ReadFrom::Origin,
        &original[5 * BLOCK_BYTES..],
    );
    expect(
        smaller.read_block(5)?,
        ReadFrom::Cache,
        &original[5 * BLOCK_BYTES..],
    );
    assert_eq!(
        images.cache_bytes(4096, untouched_suffix.len())?,
        untouched_suffix
    );
    assert_eq!(images.cache_bytes(extent as u64, guard.len())?, guard);
    assert_eq!(backing.metadata()?.len(), (extent + guard.len()) as u64);
    Ok(())
}

#[test]
fn invalid_budgets_are_rejected_without_touching_the_files() -> io::Result<()> {
    let original = image(1, 0);
    let images = Images::new(&original)?;
    let backing = fs::read(images.dir.join("cache.img"))?;
    for bytes in [0, 1, 4095, 4097, (1_u64 << 32) + 4096, u64::MAX] {
        assert_eq!(
            open(&images, bytes)
                .err()
                .expect("invalid budget was accepted")
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    assert_eq!(fs::read(images.dir.join("cache.img"))?, backing);
    Ok(())
}

#[test]
fn large_budget_on_tiny_origin_allocates_only_reachable_lines() -> io::Result<()> {
    let original = image(1, 5);
    let images = Images::new(&original)?;
    let mut cache = open(&images, 1_u64 << 32)?;
    assert_eq!(cache.visible.len(), 2);
    assert_eq!(cache.checksums.len(), 2);
    expect(
        cache.read_block(1)?,
        ReadFrom::Origin,
        &original[BLOCK_BYTES..],
    );
    expect(
        cache.read_block(1)?,
        ReadFrom::Cache,
        &original[BLOCK_BYTES..],
    );
    assert_eq!(cache.cache.active()?.metadata()?.len(), 8192);
    Ok(())
}

#[test]
fn high_block_numbers_use_their_full_width_for_slot_selection() -> io::Result<()> {
    let images = Images::new(&image(3, 0))?;
    let c = open(&images, 3 * 4096)?;
    // 2^32 mod 3 == 1. No large file is required to check the index calculation.
    assert_eq!(c.slot(1_u64 << 32), 1);
    assert_eq!(c.slot((1_u64 << 32) + 1), 2);
    assert_eq!(slot_offset((1 << 20) - 1) + 4096, 1_u64 << 32);
    Ok(())
}

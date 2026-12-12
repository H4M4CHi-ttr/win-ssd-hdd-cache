use super::*;

#[test]
fn line_id_length_and_bytes_match_independent_crc_vectors() {
    // Python zlib.crc32 over little-endian u64 block, u32 length, then the bytes.
    assert_eq!(line_checksum(0, b"123456789"), 0xeb6c_e2eb);
    assert_eq!(line_checksum(1, b"123456789"), 0x74b6_6175);
    let tail: Vec<u8> = (0..23).collect();
    assert_eq!(line_checksum(0x0102_0304_0506_0708, &tail), 0xdef0_1be3);
}

fn flip(images: &Images, offset: u64) -> io::Result<()> {
    let mut file = images.open("cache.img", true, true)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut byte = [0];
    file.read_exact(&mut byte)?;
    byte[0] ^= 1;
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(&byte)
}

#[test]
fn verifies_the_whole_line_and_repairs_only_the_bad_slot() -> io::Result<()> {
    let original = data(39)[..2 * BLOCK_BYTES].to_vec();
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    for block in [0, 1] {
        assert_eq!(c.read_block(block)?.from, ReadFrom::Origin);
    }
    flip(&images, 31)?;
    let before = c.counts;
    // The corrupted byte is outside this read. Verifying only the returned slice would miss it.
    let read = c.sector_io(7, 2, false, SectorOp::Read)?;
    assert_eq!(read, SectorReply::Data(original[3584..4608].to_vec()));
    assert_eq!(c.counts.checksum_mismatches - before.checksum_mismatches, 1);
    assert_eq!(c.counts.origin_reads - before.origin_reads, 1);
    assert_eq!(c.counts.cache_reads - before.cache_reads, 2);
    assert_eq!(c.counts.cache_read_errors, before.cache_read_errors);
    assert_eq!(images.cache_bytes(0, BLOCK_BYTES)?, original[..BLOCK_BYTES]);
    // Both lines are usable as actual hits, even when origin reads cannot succeed.
    c.origin = images.open("origin.img", false, true)?;
    for block in [0, 1] {
        let start = block as usize * BLOCK_BYTES;
        expect(
            c.read_block(block)?,
            ReadFrom::Cache,
            &original[start..start + BLOCK_BYTES],
        );
    }
    assert_eq!(c.counts.origin_reads - before.origin_reads, 1);
    Ok(())
}

#[test]
fn mismatch_then_origin_error_leaves_the_slot_invalid_for_retry() -> io::Result<()> {
    let original = data(28);
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    c.read_block(0)?;
    flip(&images, 0)?;
    c.origin = images.open("origin.img", false, true)?;
    let direct = || {
        let mut file = images.open("origin.img", false, true).unwrap();
        file.read_exact(&mut [0]).unwrap_err()
    };
    let before = c.counts;
    for _ in 0..2 {
        same_error(c.read_block(0).unwrap_err(), direct());
        assert!(c.visible[0].is_none());
    }
    assert_eq!(c.counts.cache_reads - before.cache_reads, 1);
    assert_eq!(c.counts.checksum_mismatches - before.checksum_mismatches, 1);
    assert_eq!(c.counts.origin_reads - before.origin_reads, 2);
    c.origin = images.open("origin.img", true, false)?;
    expect(c.read_block(0)?, ReadFrom::Origin, &original[..BLOCK_BYTES]);
    expect(c.read_block(0)?, ReadFrom::Cache, &original[..BLOCK_BYTES]);
    Ok(())
}

#[test]
fn reused_slot_checks_exactly_the_short_tail() -> io::Result<()> {
    let original = data(75); // two full lines and 23 bytes
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    expect(c.read_block(0)?, ReadFrom::Origin, &original[..BLOCK_BYTES]);
    let tail = &original[2 * BLOCK_BYTES..];
    expect(c.read_block(2)?, ReadFrom::Origin, tail);
    flip(&images, tail.len() as u64)?;
    expect(c.read_block(2)?, ReadFrom::Cache, tail);
    assert_eq!(c.counts.checksum_mismatches, 0);
    flip(&images, (tail.len() - 1) as u64)?;
    expect(c.read_block(2)?, ReadFrom::Origin, tail);
    assert_eq!(c.counts.checksum_mismatches, 1);
    expect(c.read_block(2)?, ReadFrom::Cache, tail);
    expect(c.read_block(0)?, ReadFrom::Origin, &original[..BLOCK_BYTES]);
    expect(c.read_block(0)?, ReadFrom::Cache, &original[..BLOCK_BYTES]);
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn delayed_stale_fill_cannot_make_old_bytes_valid_again() -> io::Result<()> {
    let mut expected = data(63);
    let images = Images::new(&expected)?;
    let mut c = images.session()?;
    c.begin_fill(0)?;
    c.write_at(17, b"x")?;
    expected[17] = b'x';
    assert_eq!(c.complete_fill()?, Publication::Stale);
    assert!(c.visible[0].is_none());
    expect(c.read_block(0)?, ReadFrom::Origin, &expected[..BLOCK_BYTES]);
    expect(c.read_block(0)?, ReadFrom::Cache, &expected[..BLOCK_BYTES]);
    assert_eq!(c.counts.checksum_mismatches, 0);
    Ok(())
}

#[test]
fn checksum_metadata_mismatch_can_recover_after_failed_refill() -> io::Result<()> {
    let original = data(59);
    let images = Images::new(&original)?;
    let mut c = images.session()?;
    c.read_block(1)?;
    c.checksums[1] ^= 1;
    c.cache = CacheFile::Active(images.open("cache.img", true, false)?);
    expect(
        c.read_block(1)?,
        ReadFrom::Origin,
        &original[BLOCK_BYTES..2 * BLOCK_BYTES],
    );
    assert!(c.visible[1].is_none());
    assert_eq!(c.counts.checksum_mismatches, 1);
    assert_eq!(c.counts.cache_write_errors, 1);
    c.cache = CacheFile::Active(images.open("cache.img", true, true)?);
    expect(
        c.read_block(1)?,
        ReadFrom::Origin,
        &original[BLOCK_BYTES..2 * BLOCK_BYTES],
    );
    expect(
        c.read_block(1)?,
        ReadFrom::Cache,
        &original[BLOCK_BYTES..2 * BLOCK_BYTES],
    );
    assert_eq!(c.counts.checksum_mismatches, 1);
    Ok(())
}

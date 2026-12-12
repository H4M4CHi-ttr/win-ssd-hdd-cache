use super::*;

fn rejected_without_moving(origin: File, cache: File, mapping: Option<Mapping>) -> io::Result<()> {
    let mut origin_cursor = origin.try_clone()?;
    let mut cache_cursor = cache.try_clone()?;
    let before = (
        origin_cursor.stream_position()?,
        cache_cursor.stream_position()?,
    );
    let opened = match mapping {
        None => FileCache::new(origin, cache),
        Some(Mapping::Direct) => FileCache::with_cache_bytes(origin, cache, 3 * BLOCK_BYTES as u64),
        Some(other) => FileCache::with_mapping(origin, cache, 3 * BLOCK_BYTES as u64, other),
    };
    let err = opened
        .err()
        .expect("alias accepted by the cache constructor");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        (
            origin_cursor.stream_position()?,
            cache_cursor.stream_position()?
        ),
        before
    );
    Ok(())
}

#[test]
fn cloned_origin_handle_is_not_a_cache() -> io::Result<()> {
    let original = data(19);
    let images = Images::new(&original)?;
    let mut origin = images.open("origin.img", true, true)?;
    origin.seek(SeekFrom::Start(13))?;
    let duplicate = origin.try_clone()?;
    rejected_without_moving(origin, duplicate, None)?;
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn independent_opens_of_one_file_are_rejected() -> io::Result<()> {
    let original = data(31);
    let images = Images::new(&original)?;
    let mut origin = images.open("origin.img", true, false)?;
    let mut cache = images.open("origin.img", true, true)?;
    origin.seek(SeekFrom::Start(21))?;
    cache.seek(SeekFrom::Start(43))?;
    rejected_without_moving(origin, cache, Some(Mapping::Direct))?;
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn hard_link_to_the_origin_is_rejected_without_touching_data() -> io::Result<()> {
    let original = data(41);
    let images = Images::new(&original)?;
    let alias = images.dir.join("second-name.img");
    let mut origin = images.open("origin.img", true, false)?;
    origin.seek(SeekFrom::Start(23))?;
    fs::hard_link(images.dir.join("origin.img"), &alias)?;
    let opened = OpenOptions::new().read(true).write(true).open(&alias);
    // The checked file remains bound to the acquired handle after this name is removed.
    fs::remove_file(&alias)?;
    let mut cache = opened?;
    cache.seek(SeekFrom::Start(51))?;
    rejected_without_moving(origin, cache, Some(Mapping::TwoWayLru))?;
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn distinct_identical_files_still_open_and_reopen_cold() -> io::Result<()> {
    let original = data(127);
    let images = Images::new(&original)?;
    fs::write(images.dir.join("cache.img"), &original)?;
    let tail = &original[2 * BLOCK_BYTES..];
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut origin = images.open("origin.img", true, false)?;
        let mut cache = images.open("cache.img", true, true)?;
        origin.seek(SeekFrom::Start(29))?;
        cache.seek(SeekFrom::Start(57))?;
        let mut c = FileCache::with_mapping(origin, cache, BLOCK_BYTES as u64, mapping)?;
        assert_eq!(
            (
                c.origin.stream_position()?,
                c.cache.active()?.stream_position()?
            ),
            (29, 57)
        );
        expect(c.read_block(2)?, ReadFrom::Origin, tail);
        expect(c.read_block(2)?, ReadFrom::Cache, tail);
        assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    }
    Ok(())
}

#[test]
fn comparison_uses_both_volumes_and_full_width_file_ids() -> io::Result<()> {
    require_distinct_backings((17, 29), (18, 29))?;
    require_distinct_backings((17, 29), (17, (1_u128 << 96) | 29))?;
    assert_eq!(
        require_distinct_backings((17, 29), (17, 29))
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    Ok(())
}

#[test]
fn a_missing_identity_on_either_side_fails_closed() {
    for (origin, cache) in [((17, 0), (18, 29)), ((17, 29), (18, 0)), ((17, 0), (17, 0))] {
        assert_eq!(
            require_distinct_backings(origin, cache).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}

use super::*;
use crate::cache::read_stream;
use std::ffi::OsString;
use std::io::Cursor;

const SCRATCH: &str = "buffered-reader.tmp";

fn invoke(images: &Images, args: &[&str], commands: &[u8]) -> (io::Result<()>, Vec<u8>) {
    let args: Vec<_> = args.iter().map(OsString::from).collect();
    let mut output = Vec::new();
    let result = read_stream::run(&args, &images.dir, Cursor::new(commands), &mut output);
    (result, output)
}

fn frames(bytes: &[u8]) -> Vec<serde_json::Value> {
    std::str::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn fixture() -> io::Result<(Images, Vec<u8>)> {
    let origin = data(29)[..8192].to_vec();
    Ok((Images::new(&origin)?, origin))
}

#[test]
fn a_batch_reuses_one_session_and_returns_exact_payloads() -> io::Result<()> {
    let (images, origin) = fixture()?;
    for mapping in ["direct", "two-way"] {
        let (r, out) = invoke(
            &images,
            &["--serve", "8192", mapping],
            b"READ 7 2\r\nREAD 7 2\nQUIT\n",
        );
        r?;
        let f = frames(&out);
        assert_eq!(f.len(), 4);
        assert_eq!(
            f[0],
            serde_json::json!({"event":"ready","sectors":16,"cache_bytes":8192,"mapping":mapping})
        );
        let expected: String = origin[3584..4608]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for (i, attempts) in [(1, 0), (2, 2)] {
            assert_eq!(
                f[i],
                serde_json::json!({"event":"data","lba":7,"count":2,"hex":expected,
                "origin_reads":2,"cache_read_attempts":attempts})
            );
        }
        assert_eq!(f[3], serde_json::json!({"event":"closed"}));
        assert!(!images.dir.join(SCRATCH).try_exists()?);
    }
    assert_eq!(fs::read(images.dir.join("origin.img"))?, origin);
    Ok(())
}

#[test]
fn existing_cache_and_hard_link_are_never_replaced_or_deleted() -> io::Result<()> {
    let (images, origin) = fixture()?;
    let scratch = images.dir.join(SCRATCH);
    fs::write(&scratch, b"existing user data")?;
    let (r, out) = invoke(&images, &["--serve"], b"READ 0 1\n");
    let saved = fs::read(&scratch)?;
    fs::remove_file(&scratch)?;
    assert!(r.is_err() && out.is_empty());
    assert_eq!(saved, b"existing user data");
    fs::hard_link(images.dir.join("origin.img"), &scratch)?;
    let (r, out) = invoke(&images, &["--serve"], b"READ 0 1\n");
    let saved = fs::read(&scratch)?;
    fs::remove_file(&scratch)?;
    assert!(r.is_err() && out.is_empty());
    assert_eq!(saved, origin);
    assert_eq!(fs::read(images.dir.join("origin.img"))?, origin);
    Ok(())
}

#[test]
fn invalid_input_has_no_data_frame_and_releases_the_session() -> io::Result<()> {
    let (images, _) = fixture()?;
    let long = vec![b'9'; 65];
    for command in [
        &b"READ 0 0\n"[..],
        b"READ 0 129\n",
        b"READ 16 1\n",
        b"READ 0 1",
        b"READ 18446744073709551616 1\n",
        b"READ 18446744073709551615 1\n",
        b"READ +1 1\n",
        b"READ 0 1 extra\n",
        b"WRITE 0 1\n",
        b"READ 0 \xff\n",
        &long,
    ] {
        let (r, out) = invoke(&images, &["--serve"], command);
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let f = frames(&out);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0]["event"], "ready");
        assert!(!images.dir.join(SCRATCH).try_exists()?);
        drop(images.open("origin.img", false, true)?);
    }
    Ok(())
}

#[test]
fn help_bad_arguments_and_bad_geometry_do_not_consume_existing_files() -> io::Result<()> {
    let (images, original) = fixture()?;
    for argv in [
        vec!["--serve", "0", "direct"],
        vec!["--serve", "4097", "direct"],
        vec!["--serve", "8192", "unknown"],
        vec!["--serve", "x"],
        vec![],
    ] {
        let (r, out) = invoke(&images, &argv, b"");
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    }
    let (r, out) = invoke(&images, &["--help"], b"");
    r?;
    assert!(std::str::from_utf8(&out).unwrap().contains("--serve"));
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    for len in [0, 513] {
        images.open("origin.img", false, true)?.set_len(len)?;
        let (r, out) = invoke(&images, &["--serve"], b"");
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    }
    Ok(())
}

#[test]
fn a_broken_output_drops_the_guard_and_new_scratch() -> io::Result<()> {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (images, _) = fixture()?;
    let result = read_stream::run(
        &[OsString::from("--serve")],
        &images.dir,
        Cursor::new(b"READ 0 1\n"),
        &mut Broken,
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    drop(images.open("origin.img", false, true)?);
    Ok(())
}

#[test]
fn the_requested_capacity_and_mapping_reach_the_cache() -> io::Result<()> {
    let origin = (0..3 * BLOCK_BYTES)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<_>>();
    let images = Images::new(&origin)?;
    for (size, mapping, origin_reads, cache_reads) in [
        ("8192", "direct", 4, 0),
        ("8192", "two-way", 2, 2),
        ("16384", "direct", 2, 2),
    ] {
        let (r, out) = invoke(
            &images,
            &["--serve", size, mapping],
            b"READ 0 1\nREAD 16 1\nREAD 0 1\nREAD 16 1\nQUIT\n",
        );
        r?;
        let f = frames(&out);
        assert_eq!(f.len(), 6);
        assert_eq!(f[4]["origin_reads"], origin_reads);
        assert_eq!(f[4]["cache_read_attempts"], cache_reads);
        for (row, start) in f[1..5].iter().zip([0, 8192, 0, 8192]) {
            let expected = origin[start..start + 512]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            assert_eq!(row["hex"], expected);
        }
    }
    Ok(())
}

#[test]
fn a_prior_origin_writer_blocks_ready_and_late_errors_do_not_emit_data() -> io::Result<()> {
    let (images, _) = fixture()?;
    let writer = images.open("origin.img", false, true)?;
    let (blocked, out) = invoke(&images, &["--serve"], b"QUIT\n");
    assert_eq!(blocked.unwrap_err().raw_os_error(), Some(32));
    assert!(out.is_empty() && !images.dir.join(SCRATCH).try_exists()?);
    drop(writer);
    let (r, out) = invoke(&images, &["--serve"], b"READ 0 1\nREAD 15 2\n");
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    let events = frames(&out);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "ready");
    assert_eq!(events[1]["event"], "data");
    assert!(!images.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn selected_cache_directory_keeps_the_origin_directory_untouched() -> io::Result<()> {
    let (images, original) = fixture()?;
    let (other, _) = fixture()?;
    fs::write(images.dir.join(SCRATCH), b"keep original directory entry")?;
    let args = [
        OsString::from("--serve"),
        OsString::from("--cache-dir"),
        other.dir.clone().into_os_string(),
    ];
    let mut out = Vec::new();
    let result = read_stream::run(
        &args,
        &images.dir,
        Cursor::new(b"READ 0 1\nQUIT\n"),
        &mut out,
    );
    let sentinel = fs::read(images.dir.join(SCRATCH));
    fs::remove_file(images.dir.join(SCRATCH))?;
    result?;
    assert_eq!(
        frames(&out)[1]["hex"],
        original[..512]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert_eq!(sentinel?, b"keep original directory entry");
    assert!(!other.dir.join(SCRATCH).try_exists()?);
    Ok(())
}

#[test]
fn explicit_cache_paths_require_a_drive_and_root_before_any_io() {
    use crate::cache::buffered_read::explicit_cache_path;
    use std::path::Path;
    for path in [
        "",
        ".",
        "relative",
        r"D:relative",
        r"\rooted",
        r"\\server\share\cache",
        r"\\.\PhysicalDrive0",
        r"\\?\D:\cache",
        r"\\?\UNC\server\share\cache",
        r"D:\base\..\other",
        r"D:\cache:stream",
        r"D:\cache.",
        r"D:\base \cache",
        r"D:\.. \cache",
        r"D:\NUL",
        r"D:\nUl .txt\cache",
        r"D:\a\CONOUT$",
        r"D:\COM1",
        r"D:\lpt³.txt",
        r"D:\COM¹.txt",
        r"D:\a?\cache",
    ] {
        assert!(!explicit_cache_path(Path::new(path)), "{path}");
    }
    assert!(explicit_cache_path(Path::new(r"D:\COM10\file.nul")));
    assert!(explicit_cache_path(Path::new(r"D:\data cache\一時")));
}

#[test]
fn read_once_preserves_hot_lines_during_a_scan() -> io::Result<()> {
    let original: Vec<u8> = (0..64 * 512)
        .map(|i| ((i / 512 * 19 + i % 251) % 253) as u8)
        .collect();
    let images = Images::new(&original)?;
    for mapping in ["direct", "two-way"] {
        for (scan, counts) in [
            ("READ-ONCE", [(1, 0), (2, 0), (3, 0), (3, 1), (3, 2)]),
            ("READ", [(1, 0), (2, 0), (6, 0), (7, 0), (8, 0)]),
        ] {
            let input = format!("READ 0 1\nREAD 8 1\n{scan} 16 32\nREAD 0 1\nREAD 8 1\nQUIT\n");
            let (r, out) = invoke(&images, &["--serve", "8192", mapping], input.as_bytes());
            r?;
            let frames = frames(&out);
            assert_eq!(frames.len(), 7);
            for ((row, (first, count)), (reads, attempts)) in frames[1..6]
                .iter()
                .zip([(0, 1), (8, 1), (16, 32), (0, 1), (8, 1)])
                .zip(counts)
            {
                let expected: String = original[first * 512..(first + count) * 512]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                assert_eq!(row["hex"], expected);
                assert_eq!(
                    (
                        row["origin_reads"].as_u64(),
                        row["cache_read_attempts"].as_u64()
                    ),
                    (Some(reads), Some(attempts))
                );
            }
            assert_eq!(frames[6]["event"], "closed");
        }
    }
    Ok(())
}

use super::*;
use crate::cache::buffered_read::BufferedReadSession;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsHandle;

const PEER: &str = "cache::tests::buffered_read_checks::probe_from_child";
const PEER_ARGS: [&str; 4] = ["--ignored", "--exact", PEER, "--nocapture"];
const MODE: &str = "FILE_CACHE_BUFFERED_READ_TEST_PEER";
const CHANGED: usize = 7 * 512 + 37;
const DELETE_ACCESS: u32 = 0x0001_0000;

fn initial() -> Vec<u8> {
    (0..8192)
        .map(|i| ((i * 13 + i / 512 * 31) % 251) as u8)
        .collect()
}

fn open_session(images: &Images, mapping: Mapping) -> io::Result<BufferedReadSession> {
    BufferedReadSession::open_in(&images.dir, 8192, mapping)
}

fn peer(images: &Images, update: bool) -> io::Result<String> {
    // Only the explicit post-release update receives an already-open write-capable handle.
    let inherited = images.open("origin.img", true, update)?;
    let result = Command::new(std::env::current_exe()?)
        .args(PEER_ARGS)
        .env(MODE, if update { "update" } else { "probe" })
        .current_dir(&images.dir)
        .stdin(Stdio::from(inherited))
        .output()?;
    assert!(
        result.status.success(),
        "synthetic peer failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    let mut rows = stdout
        .lines()
        .filter_map(|line| line.split_once("EPOCH_PEER ").map(|(_, row)| row));
    let row = rows.next().expect("peer receipt missing").to_owned();
    assert!(rows.next().is_none(), "multiple peer receipts");
    println!("BUFFERED_PEER {row}");
    Ok(row)
}

fn access_result(result: io::Result<File>) -> io::Result<i32> {
    match result {
        Ok(_) => Ok(0),
        Err(error) if error.raw_os_error() == Some(32) => Ok(32),
        Err(other) => Err(other),
    }
}

#[test]
#[ignore = "child of the synthetic buffered-read session test"]
fn probe_from_child() -> io::Result<()> {
    if !std::env::args().skip(1).eq(PEER_ARGS) {
        return Ok(());
    }
    let mode = std::env::var(MODE).expect("missing peer mode");
    assert!(mode == "probe" || mode == "update");
    let mut inherited = File::from(io::stdin().as_handle().try_clone_to_owned()?);
    let reader = File::open("origin.img")?;
    let approved = backing_key(&inherited, &inherited.metadata()?)?;
    assert!(
        approved.1 != 0 && approved == backing_key(&reader, &reader.metadata()?)?,
        "fixture handle and fixed name disagree"
    );
    // The independent opens request access only. Neither truncates, writes or deletes by path.
    let write = access_result(OpenOptions::new().write(true).open("origin.img"))?;
    let delete = access_result(
        OpenOptions::new()
            .access_mode(DELETE_ACCESS)
            .open("origin.img"),
    )?;
    if mode == "update" {
        assert_eq!((write, delete), (0, 0));
        let expected = initial();
        assert_eq!(inherited.metadata()?.len(), expected.len() as u64);
        let mut observed = vec![0; expected.len()];
        inherited.rewind()?;
        inherited.read_exact(&mut observed)?;
        assert!(observed == expected, "unexpected fixture bytes");
        inherited.seek(SeekFrom::Start(CHANGED as u64))?;
        inherited.write_all(&[expected[CHANGED] ^ 1])?;
    }
    println!("EPOCH_PEER read=0 write={write} delete={delete} mode={mode}");
    Ok(())
}

#[test]
fn reader_fault_truncated_cache_stops_once_and_keeps_origin_guarded() -> io::Result<()> {
    let origin = initial();
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let images = Images::new(&origin)?;
        let mut session = BufferedReadSession::open_with_scratch(
            &images.dir,
            None,
            8192,
            mapping,
            crate::cache::buffered_read::Startup::Active,
        )?;
        assert!(session.read_sectors(0, 16)? == origin);
        session.test_cache_file()?.set_len(64)?;
        assert!(session.read_sectors(0, 16)? == origin);
        let after = session.counts();
        assert_eq!(after.cache_read_errors, 1);
        assert_eq!(after.cache_reads, 1);
        assert_eq!(after.cache_write_errors, 0);
        assert!(session.test_cache_file().is_err());
        let scratch = images.dir.join("buffered-reader.tmp");
        let mut replacement = File::create_new(&scratch)?;
        replacement.write_all(b"new owner")?;
        drop(replacement);
        assert_eq!(access_result(images.open("origin.img", false, true))?, 32);
        for _ in 0..2 {
            assert!(session.read_sectors(0, 16)? == origin);
        }
        assert_eq!(session.counts().origin_reads - after.origin_reads, 2);
        assert_eq!(session.counts().cache_reads, after.cache_reads);
        assert_eq!(session.counts().cache_read_errors, 1);
        drop(session);
        assert_eq!(fs::read(&scratch)?, b"new owner");
        fs::remove_file(&scratch)?;
        assert_eq!(access_result(images.open("origin.img", false, true))?, 0);
    }
    Ok(())
}

#[test]
fn reader_fault_crc_mismatch_repairs_only_the_damaged_line() -> io::Result<()> {
    let origin = initial();
    let images = Images::new(&origin)?;
    let mut session = open_session(&images, Mapping::Direct)?;
    assert!(session.read_sectors(0, 16)? == origin);
    let file = session.test_cache_file()?;
    file.rewind()?;
    file.write_all(&[origin[0] ^ 1])?;
    assert!(session.read_sectors(0, 16)? == origin);
    let after = session.counts();
    assert_eq!((after.checksum_mismatches, after.cache_read_errors), (1, 0));
    assert_eq!((after.origin_reads, after.cache_reads), (2, 2));
    assert!(session.read_sectors(0, 16)? == origin);
    assert_eq!(
        (session.counts().origin_reads, session.counts().cache_reads),
        (2, 4)
    );
    Ok(())
}

#[test]
fn cache_handle_is_retained_during_drain_and_released_before_origin() -> io::Result<()> {
    let original = initial();
    let images = Images::new(&original)?;
    let guarded = |name: &str, writable: bool| {
        OpenOptions::new()
            .read(true)
            .write(writable)
            .share_mode(1)
            .open(images.dir.join(name))
    };
    let try_writer = |name: &str| access_result(images.open(name, false, true));
    let mut c = FileCache::new(guarded("origin.img", false)?, guarded("cache.img", true)?)?;
    c.begin_fill(0)?;
    assert_eq!(try_writer("cache.img")?, 32);
    assert_eq!(
        c.stop_cache().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(try_writer("cache.img")?, 32);
    assert_eq!(c.complete_fill()?, Publication::Stale);
    assert_eq!(try_writer("cache.img")?, 32);
    c.stop_cache()?;
    assert_eq!(try_writer("cache.img")?, 0);
    assert_eq!(try_writer("origin.img")?, 32);
    expect(c.read_block(0)?, ReadFrom::Origin, &original[..4096]);
    drop(c);
    assert_eq!(try_writer("origin.img")?, 0);
    Ok(())
}

#[test]
fn a_warm_origin_stays_protected_until_drop_and_reopens_cold() -> io::Result<()> {
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        let mut expected = initial();
        let images = Images::new(&expected)?;
        assert_eq!(peer(&images, false)?, "read=0 write=0 delete=0 mode=probe");
        let mut session = open_session(&images, mapping)?;
        assert_eq!(session.read_sectors(7, 2)?, expected[3584..4608]);
        assert_eq!(session.counts().origin_reads, 2);
        assert_eq!(
            peer(&images, false)?,
            "read=0 write=32 delete=32 mode=probe"
        );
        let warm = session.read_sectors(7, 2)?;
        assert_eq!(warm, expected[3584..4608]);
        assert_eq!(
            (session.counts().origin_reads, session.counts().cache_reads),
            (2, 2)
        );
        assert_eq!(fs::read(images.dir.join("origin.img"))?, expected);
        drop(session);

        assert_eq!(peer(&images, true)?, "read=0 write=0 delete=0 mode=update");
        expected[CHANGED] ^= 1;
        assert_eq!(fs::read(images.dir.join("origin.img"))?, expected);
        let mut fresh = open_session(&images, mapping)?;
        let reopened = fresh.read_sectors(7, 2)?;
        assert_eq!(reopened, expected[3584..4608]);
        assert_eq!(
            (fresh.counts().origin_reads, fresh.counts().cache_reads),
            (2, 0)
        );
        assert_eq!(fresh.read_sectors(7, 2)?, expected[3584..4608]);
        assert_eq!(
            (fresh.counts().origin_reads, fresh.counts().cache_reads),
            (2, 2)
        );
        println!(
            "BUFFERED_REOPEN {mapping:?} index=37 previous={} current={} origin={} cache={}",
            warm[37],
            reopened[37],
            fresh.counts().origin_reads,
            fresh.counts().cache_reads
        );
    }
    Ok(())
}

#[test]
fn preexisting_write_or_delete_access_blocks_start_without_filling_cache() -> io::Result<()> {
    let original = initial();
    let images = Images::new(&original)?;
    let cache_before = fs::read(images.dir.join("cache.img"))?;
    for delete in [false, true] {
        let mut options = OpenOptions::new();
        if delete {
            options.access_mode(DELETE_ACCESS);
        } else {
            options.write(true);
        }
        let old_handle = options.open(images.dir.join("origin.img"))?;
        let err = open_session(&images, Mapping::Direct)
            .err()
            .expect("conflicting handle was accepted");
        assert_eq!(err.raw_os_error(), Some(32));
        assert_eq!(fs::read(images.dir.join("cache.img"))?, cache_before);
        drop(old_handle);
        drop(open_session(&images, Mapping::Direct)?);
    }
    assert_eq!(fs::read(images.dir.join("origin.img"))?, original);
    Ok(())
}

#[test]
fn cache_open_failure_releases_the_origin_share_restriction() -> io::Result<()> {
    let images = Images::new(&initial())?;
    let conflict = images.open("cache.img", false, true)?;
    let err = open_session(&images, Mapping::Direct)
        .err()
        .expect("conflicting cache writer was accepted");
    assert_eq!(err.raw_os_error(), Some(32));
    assert_eq!(peer(&images, false)?, "read=0 write=0 delete=0 mode=probe");
    drop(conflict);
    let mut session = open_session(&images, Mapping::Direct)?;
    assert_eq!(session.read_sectors(0, 1)?, initial()[..512]);
    Ok(())
}

#[test]
fn hard_link_data_writes_are_denied_while_the_origin_stays_readable() -> io::Result<()> {
    let images = Images::new(&initial())?;
    let alias = images.dir.join("other-name.img");
    fs::hard_link(images.dir.join("origin.img"), &alias)?;
    let observations = (|| -> io::Result<_> {
        let access = || -> io::Result<_> {
            Ok((
                access_result(OpenOptions::new().write(true).open(&alias))?,
                access_result(OpenOptions::new().access_mode(DELETE_ACCESS).open(&alias))?,
            ))
        };
        let mut session = open_session(&images, Mapping::Direct)?;
        let expected = initial();
        assert_eq!(session.read_sectors(7, 2)?, expected[3584..4608]);
        let held = access()?;
        assert_eq!(session.read_sectors(7, 2)?, expected[3584..4608]);
        assert_eq!(
            (session.counts().origin_reads, session.counts().cache_reads),
            (2, 2)
        );
        drop(session);
        let released = access()?;
        Ok((held, released))
    })();
    fs::remove_file(alias)?;
    let ((held_write, held_delete), (released_write, released_delete)) = observations?;
    assert_eq!((held_write, released_write, released_delete), (32, 0, 0));
    // An alias is a distinct directory entry. Its DELETE open is an observation,
    // not a prerequisite for the protected data handle to keep serving the same bytes.
    println!(
        "BUFFERED_ALIAS held_write={held_write} held_delete={held_delete} released_write={released_write} released_delete={released_delete}"
    );
    Ok(())
}

#[test]
fn start_needs_only_read_access_and_a_bad_request_does_not_end_the_session() -> io::Result<()> {
    let images = Images::new(&initial())?;
    // This reader's sharing flags would reject even a temporary write-capable origin handle.
    let prior_reader = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(images.dir.join("origin.img"))?;
    let mut session = open_session(&images, Mapping::Direct)?;
    drop(prior_reader);
    assert_eq!(
        session.read_sectors(16, 1).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        peer(&images, false)?,
        "read=0 write=32 delete=32 mode=probe"
    );
    assert_eq!(session.read_sectors(7, 2)?, initial()[3584..4608]);
    drop(session);
    assert_eq!(peer(&images, false)?, "read=0 write=0 delete=0 mode=probe");
    Ok(())
}

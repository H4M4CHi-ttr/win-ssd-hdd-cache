//! Opt-in, local WinSpd pipe with the stock client. Only Images::new creates writable files.
use super::live::{receive, send, start_broker};
use super::*;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

const TEST: &str = "cache::tests::winspd::write_cases::official_write_invalidate";
const LINE: usize = 4096;
const PAIR: usize = 2 * LINE;
const LIMIT: Duration = Duration::from_secs(15);

// v1.0B1 x64 stgtest FillOrTest for sectors 7..=10. Never derive the
// expected image from requests, replies, the origin or the cache file.
fn expected_write(first: u64) -> Vec<u8> {
    let words: [u64; 2] = match first {
        7 => [0x46ab_cca5_93a3_c687, 0x9120_9a1f_f7f4_f1d5],
        9 => [0x6461_7244_2548_d30d, 0xefc6_be81_a1d5_72c4],
        _ => panic!("unexpected test LBA"),
    };
    words
        .into_iter()
        .flat_map(|word| word.to_le_bytes().repeat(64))
        .collect()
}

fn assert_files(images: &Images, origin: &[u8], scratch: &[u8]) -> io::Result<()> {
    assert!(fs::read(images.dir.join("origin.img"))? == origin);
    assert!(fs::read(images.dir.join("cache.img"))? == scratch);
    Ok(())
}

fn published(cache: &FileCache) {
    assert!(matches!(cache.cache, CacheFile::Active(_)));
    assert_eq!(cache.visible, [Some(0), Some(1)]);
    assert_eq!(cache.counts.cache_write_errors, 0);
    assert_eq!(cache.counts.cache_read_errors, 0);
    assert_eq!(cache.counts.checksum_mismatches, 0);
}

// Before any pipe request, either publish both original lines, or keep their
// background writer at the first real write until the first post-WRITE READ.
fn prime(cache: &mut FileCache, initial: &[u8], late: bool) -> io::Result<Option<SyncSender<()>>> {
    let (entered, blocked) = sync_channel(1);
    let (release, gate) = sync_channel(1);
    if late {
        let mut first = true;
        cache.enable_background_with(move |file, slot, bytes| {
            if first {
                first = false;
                entered.send(()).map_err(io::Error::other)?;
                gate.recv_timeout(LIMIT).map_err(io::Error::other)?;
            }
            write_cache_line(file, slot, bytes)
        })?;
    }
    let old = SectorReply::Data(initial[3584..4608].to_vec());
    assert!(cache.sector_io(7, 2, false, SectorOp::Read)? == old);
    assert_eq!(cache.counts.origin_reads, 1);
    if late {
        blocked.recv_timeout(LIMIT).map_err(io::Error::other)?;
        assert!(cache.fill_pending());
        assert_eq!(cache.visible, [None, None]);
        Ok(Some(release))
    } else {
        published(cache);
        assert!(cache.sector_io(7, 2, false, SectorOp::Read)? == old);
        assert_eq!(cache.counts.cache_reads, 1);
        assert_eq!(cache.counts.cache_hit_lines, 2);
        Ok(None)
    }
}

fn close_flush(
    cache: &mut FileCache,
    input: &mut impl Read,
    output: &mut impl Write,
) -> io::Result<()> {
    let before = cache.counts.origin_syncs;
    let mut end = [0; 4];
    input.read_exact(&mut end)?;
    assert_eq!(u32::from_le_bytes(end), 0x464c5348);
    assert_eq!(
        cache.sector_io(0, 0, false, SectorOp::Flush)?,
        SectorReply::Flushed
    );
    assert_eq!(cache.counts.origin_syncs, before + 1);
    output.write_all(&0u32.to_le_bytes())?;
    output.flush()
}

fn finish(
    mut broker: super::live::OwnedChild,
    mut input: impl Read,
    ops: &[u8],
    close: bool,
    client: &[&str],
) -> io::Result<()> {
    let status = broker.0.wait()?;
    let mut logs = String::new();
    broker.0.stderr.take().unwrap().read_to_string(&mut logs)?;
    let mut extra = Vec::new();
    input.read_to_end(&mut extra)?;
    assert!(status.success() && extra.is_empty());
    let stopped = format!(
        "SDK stopped callbacks={} rejected=0 close_calls={} close_error=0 waited=1",
        ops.len(),
        u8::from(close)
    );
    for marker in [
        "BROKER_TOKEN elevated=0",
        "BROKER peer-verified",
        "SDK ready inner-peer=verified dispatchers=1",
        stopped.as_str(),
    ]
    .into_iter()
    .chain(client.iter().copied())
    {
        assert_eq!(
            logs.lines().filter(|s| *s == marker).count(),
            1,
            "missing or duplicated {marker}"
        );
    }
    let observed: Vec<_> = logs
        .lines()
        .filter(|s| s.starts_with("SDK outer-request ") || s.starts_with("SDK callback "))
        .collect();
    let wanted: Vec<_> = ops
        .iter()
        .enumerate()
        .flat_map(|(i, k)| {
            [
                format!("SDK outer-request kind={k}"),
                format!("SDK callback ordinal={} kind={k}", i + 1),
            ]
        })
        .collect();
    assert_eq!(observed, wanted);
    Ok(())
}

fn retire_late_fill(
    cache: &mut FileCache,
    images: &Images,
    release: SyncSender<()>,
    expected: &[u8],
    old: &[u8],
) -> io::Result<()> {
    assert!(cache.fill_pending());
    assert_files(images, expected, &[0u8; PAIR])?;
    release.send(()).map_err(io::Error::other)?;
    cache.collect_fills(true);
    assert!(matches!(cache.cache, CacheFile::Active(_)));
    assert_eq!(cache.counts.cache_write_errors, 0);
    assert_eq!(cache.visible, [None, None]);
    assert_files(images, expected, old)
}

// Use the same live cache for both clients. A fresh FileCache would hide a
// missing invalidation by dropping all old tags between the WRITE and READ.
fn failed_write(
    cache: &mut FileCache,
    images: &Images,
    expected: &mut [u8],
    release: Option<SyncSender<()>>,
) -> io::Result<()> {
    const START: usize = 7 * 512;
    const PREFIX: usize = 513;
    let previous = expected[..PAIR].to_vec();
    let pattern = expected_write(7);
    let mut broker = start_broker("write-error")?;
    let mut input = broker.0.stdout.take().unwrap();
    let mut output = broker.0.stdin.take().unwrap();
    let frame = receive(&mut input)?;
    let req = Request::decode(&frame)?;
    assert_eq!(
        (req.kind, req.first, req.count, req.fua, req.hint as u32),
        (WRITE, 7, 2, true, 0)
    );
    assert!(req.data == pattern);
    // Apply a real prefix inside the disposable ordinary file, then inject
    // failure. A failed WRITE cannot be interpreted as "nothing changed".
    let mut applied = false;
    let result = cache.sector_io_with_origin(
        req.first,
        req.count,
        req.fua,
        req.op(),
        |file, bytes| {
            assert_eq!(file.stream_position()?, START as u64);
            assert!(bytes == pattern);
            file.write_all(&bytes[..PREFIX])?;
            applied = true;
            Err(io::Error::other("injected after 513 bytes"))
        },
        |_| panic!("no FUA sync after the injected write error"),
    );
    assert!(
        applied
            && result
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::Other)
    );
    let reply = req.response(&result)?;
    assert_eq!(
        (reply.len(), &reply[16..20]),
        (HEADER, &[2, 3, 0x0c, 0][..])
    );
    assert_eq!(cache.counts.origin_syncs, 0);
    assert_eq!(cache.visible, [None, None]);
    expected[START..START + PREFIX].copy_from_slice(&pattern[..PREFIX]);
    assert_ne!(expected[START], previous[START]);
    assert_ne!(expected[LINE], previous[LINE]);
    assert_ne!(expected[LINE + 1], pattern[513]);
    let empty = [0u8; PAIR];
    assert_files(
        images,
        expected,
        if release.is_some() { &empty } else { &previous },
    )?;
    send(&mut output, &reply)?;
    drop(output);
    finish(
        broker,
        input,
        &[WRITE],
        false,
        &["BROKER client-result=1117 reaped=1"],
    )?;

    // The custom read-only receiver's independently generated comparison
    // vector is pinned in run.py. Both replies must match all 1,024 bytes.
    let mut reader = start_broker("ro-client-clean")?;
    let mut input = reader.0.stdout.take().unwrap();
    let mut output = reader.0.stdin.take().unwrap();
    let mut gate = release;
    for i in 0..2 {
        let frame = receive(&mut input)?;
        let req = Request::decode(&frame)?;
        assert_eq!(
            (req.kind, req.first, req.count, req.fua, req.hint as u32),
            (READ, 7, 2, false, i)
        );
        if let Some(release) = gate.take() {
            retire_late_fill(cache, images, release, expected, &previous)?;
        }
        let before = cache.counts;
        let result = cache.sector_io(req.first, req.count, req.fua, req.op());
        let reply = req.response(&result)?;
        assert_eq!((reply.len(), reply[16]), (HEADER + 1024, 0));
        assert!(reply[HEADER..] == expected[START..START + 1024]);
        assert_eq!(
            (
                cache.counts.origin_reads - before.origin_reads,
                cache.counts.cache_reads - before.cache_reads,
                cache.counts.cache_hit_lines - before.cache_hit_lines
            ),
            if i == 0 { (1, 0, 0) } else { (0, 1, 2) }
        );
        cache.collect_fills(true);
        published(cache);
        assert_files(images, expected, &expected[..PAIR])?;
        send(&mut output, &reply)?;
    }
    close_flush(cache, &mut input, &mut output)?;
    assert_eq!(cache.counts.origin_syncs, 1);
    drop(output);
    finish(
        reader,
        input,
        &[READ, READ],
        true,
        &[
            "RECEIVER_TOKEN elevated=0",
            "SDK advertised write_protected=1 unmap=0",
            "RECEIVED 0 data exact payload=1024",
            "RECEIVED 1 data exact payload=1024",
            "RECEIVER_REAPED code=0",
        ],
    )?;
    assert_files(images, expected, &expected[..PAIR])
}

fn case(mapping: Mapping, late: bool, partial: bool) -> io::Result<()> {
    let policy = match mapping {
        Mapping::Direct => "direct",
        Mapping::TwoWayLru => "two-way",
    };
    let mode = if late { "late" } else { "resident" };
    let initial: Vec<u8> = (0..131 * 512)
        .map(|i| ((i % 251 + i / 512 * 47) % 256) as u8)
        .collect();
    let mut expected = initial.clone();
    let images = Images::new(&initial)?;
    let own = |name: &str| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(1)
            .open(images.dir.join(name))
    };
    let mut cache =
        FileCache::with_mapping(own("origin.img")?, own("cache.img")?, PAIR as u64, mapping)?;
    cache.enable_read_coalescing();
    let mut release = prime(&mut cache, &initial, late)?;
    let empty = [0u8; PAIR];
    assert_files(
        &images,
        &expected,
        if late { &empty } else { &initial[..PAIR] },
    )?;
    if partial {
        failed_write(&mut cache, &images, &mut expected, release)?;
        let old_writes = if late { 2 } else { 0 };
        println!(
            "WI {policy} {mode} partial=513 requested=1024 fua=1 write_syncs=0 writer_exit=1117 late_lines={old_writes} reader_exit=0 exact_reads=2 hits=2 read_close_syncs=1"
        );
        return Ok(());
    }
    let mut broker = start_broker("warm")?;
    let mut input = broker.0.stdout.take().unwrap();
    let mut output = broker.0.stdin.take().unwrap();
    let mut hints = Vec::new();
    let mut previous = initial[..PAIR].to_vec();
    let ops = [WRITE, READ, READ, FLUSH, WRITE, READ, READ, FLUSH];
    for (seq, kind) in ops.iter().copied().enumerate() {
        let frame = receive(&mut input)?;
        let req = Request::decode(&frame)?;
        let first = if seq < 4 { 7 } else { 9 };
        assert_eq!(
            (req.kind, req.first, req.count, req.fua),
            (kind, first, 2, false)
        );
        assert_eq!(req.hint as u32, seq as u32);
        assert!(!hints.contains(&req.hint));
        hints.push(req.hint);
        let start = first as usize * 512;
        let range = start..start + 1024;
        if kind == WRITE {
            if seq == 4 {
                published(&cache);
            }
            let pattern = expected_write(first);
            assert!(req.data == pattern);
            assert!(pattern[..512] != expected[start..start + 512]);
            assert!(pattern[512..] != expected[start + 512..start + 1024]);
            assert_files(
                &images,
                &expected,
                if release.is_some() {
                    &empty
                } else {
                    &expected[..PAIR]
                },
            )?;
            previous.copy_from_slice(&expected[..PAIR]);
            expected[range.clone()].copy_from_slice(&pattern);
        }
        if seq == 1 && late {
            // This READ reached Rust via the DLL after the broker delivered WRITE success.
            retire_late_fill(
                &mut cache,
                &images,
                release.take().unwrap(),
                &expected,
                &previous,
            )?;
        }
        let prior = cache.counts;
        let result = cache.sector_io(req.first, req.count, req.fua, req.op());
        let reply = req.response(&result)?;
        assert_eq!(reply[16], 0);
        let polls = (
            cache.counts.origin_reads - prior.origin_reads,
            cache.counts.cache_reads - prior.cache_reads,
            cache.counts.cache_hit_lines - prior.cache_hit_lines,
            cache.counts.origin_syncs - prior.origin_syncs,
        );
        let lines = if seq < 4 { 2 } else { 1 };
        match kind {
            WRITE => {
                assert_eq!(result?, SectorReply::Written);
                assert_eq!(reply.len(), HEADER);
                assert_eq!(polls, (0, 0, 0, 0));
                assert_eq!(
                    cache.visible,
                    if seq == 0 {
                        [None, None]
                    } else {
                        [Some(0), None]
                    }
                );
                assert_files(
                    &images,
                    &expected,
                    if release.is_some() { &empty } else { &previous },
                )?;
            }
            READ => {
                assert!(result? == SectorReply::Data(expected[range.clone()].to_vec()));
                assert!(reply[HEADER..] == expected[range]);
                assert_eq!(
                    polls,
                    if seq % 4 == 1 {
                        (1, 0, 0, 0)
                    } else {
                        (0, 1, lines, 0)
                    }
                );
                cache.collect_fills(true);
                published(&cache);
                assert_files(&images, &expected, &expected[..PAIR])?;
            }
            FLUSH => {
                assert_eq!(result?, SectorReply::Flushed);
                assert_eq!(reply.len(), HEADER);
                assert_eq!(polls, (0, 0, 0, 1));
                assert_files(&images, &expected, &expected[..PAIR])?;
                let old_writes = if seq == 3 && late { 2 } else { 0 };
                println!(
                    "WI {policy} {mode} lba={first} count=2 invalid_lines={lines} late_lines={old_writes} miss_reads=1 hits={lines}"
                );
            }
            _ => unreachable!(),
        }
        send(&mut output, &reply)?;
    }
    assert!(release.is_none());
    assert_eq!(cache.counts.origin_syncs, 2);
    close_flush(&mut cache, &mut input, &mut output)?;
    assert_eq!(cache.counts.origin_syncs, 3);
    drop(output);
    finish(
        broker,
        input,
        &ops,
        true,
        &["BROKER client-result=0 reaped=1"],
    )?;
    assert_files(&images, &expected, &expected[..PAIR])?;
    println!(
        "WI {policy} {mode} requests=8 callbacks=8 explicit_syncs=2 close_syncs=1 client_exit=0 origin_exact=1 cache_exact=1"
    );
    Ok(())
}

#[test]
#[ignore = "only the explicit private-pipe fixture executed by the pinned staging script"]
fn official_write_invalidate() -> io::Result<()> {
    assert!(
        std::env::args()
            .skip(1)
            .eq(["--ignored", "--exact", TEST, "--nocapture"])
    );
    assert_eq!(
        std::env::current_exe()?.file_name().unwrap(),
        "file-cache-pipe-test.exe"
    );
    for mapping in [Mapping::Direct, Mapping::TwoWayLru] {
        for late in [false, true] {
            case(mapping, late, false)?;
            case(mapping, late, true)?;
        }
    }
    println!("FILE_CACHE_WRITE_INVALIDATE_OK");
    Ok(())
}

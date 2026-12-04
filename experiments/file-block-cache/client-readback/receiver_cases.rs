use super::*;

pub(super) fn run_all() -> io::Result<()> {
    for scenario in [
        "ro-client-clean",
        "ro-client-repair",
        "ro-client-origin-error",
        "ro-client-bad-delivery",
    ] {
        run(scenario)?;
    }
    Ok(())
}

fn run(scenario: &str) -> io::Result<()> {
    let initial: Vec<u8> = (0..131 * 512)
        .map(|i| ((i % 251 + i / 512 * 47) % 256) as u8)
        .collect();
    let images = Images::new(&initial)?;
    let barrier = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(1)
        .open(images.dir.join("origin.img"))?;
    let mut cache = FileCache::new(
        images.open("origin.img", true, false)?,
        images.open("cache.img", true, true)?,
    )?;
    let mut broker = start_broker(scenario)?;
    let mut input = broker.0.stdout.take().unwrap();
    let mut output = broker.0.stdin.take().unwrap();
    let repair = scenario == "ro-client-repair" || scenario == "ro-client-origin-error";
    let denied = scenario == "ro-client-origin-error";
    for seq in 0..2 {
        let frame = receive(&mut input)?;
        let req = Request::decode(&frame)?;
        assert_eq!(
            (req.kind, req.hint as u32, req.first, req.count, req.fua),
            (READ, seq, 7, 2, false)
        );
        if seq == 1 && repair {
            assert_eq!(images.cache_bytes(4096, 1)?, [initial[4096]]);
            let mut corrupt = images.open("cache.img", false, true)?;
            corrupt.seek(SeekFrom::Start(4096))?;
            corrupt.write_all(&[initial[4096] ^ 1])?;
            drop(corrupt);
            assert_eq!(images.cache_bytes(4096, 1)?, [initial[4096] ^ 1]);
            if denied {
                // An attribute-only handle to the same synthetic origin exercises a real OS read error.
                cache.origin = OpenOptions::new()
                    .access_mode(0x80)
                    .open(images.dir.join("origin.img"))?;
                assert_eq!(
                    cache
                        .origin
                        .read_exact(&mut [0])
                        .unwrap_err()
                        .raw_os_error(),
                    Some(5)
                );
            }
        }
        let before = cache.counts;
        let result = cache.sector_io(req.first, req.count, false, req.op());
        let reply = req.response(&result)?;
        let expected = if seq == 0 {
            (2, 0, 0)
        } else if repair {
            (1, 2, 1)
        } else {
            (0, 2, 0)
        };
        assert_eq!(
            (
                cache.counts.origin_reads - before.origin_reads,
                cache.counts.cache_reads - before.cache_reads,
                cache.counts.checksum_mismatches - before.checksum_mismatches
            ),
            expected
        );
        if seq == 1 && denied {
            assert_eq!(result.unwrap_err().raw_os_error(), Some(5));
            assert_eq!(
                (reply.len(), &reply[16..20]),
                (HEADER, &[2, 3, 0x11, 0][..])
            );
            assert!(cache.visible[1].is_none());
        } else {
            assert_eq!(result?, SectorReply::Data(initial[3584..4608].to_vec()));
            assert_eq!(&reply[HEADER..], &initial[3584..4608]);
        }
        send(&mut output, &reply)?;
    }
    let mut flush = [0u8; 4];
    input.read_exact(&mut flush)?;
    assert_eq!(u32::from_le_bytes(flush), 0x464c5348);
    let result = cache.sector_io_with_sync(0, 0, false, SectorOp::Flush, |_| barrier.sync_all());
    let error = result
        .as_ref()
        .err()
        .and_then(io::Error::raw_os_error)
        .unwrap_or(i32::from(result.is_err()));
    output.write_all(&(error as u32).to_le_bytes())?;
    output.flush()?;
    assert_eq!(result?, SectorReply::Flushed);
    drop(output);
    let status = broker.0.wait()?;
    let mut logs = String::new();
    broker.0.stderr.take().unwrap().read_to_string(&mut logs)?;
    let mut trailing = Vec::new();
    input.read_to_end(&mut trailing)?;
    assert!(status.success() && trailing.is_empty(), "{status} {logs}");
    for marker in [
        "BROKER_TOKEN elevated=0",
        "RECEIVER_TOKEN elevated=0",
        "BROKER peer-verified",
        "SDK ready inner-peer=verified dispatchers=1",
        "SDK advertised write_protected=1 unmap=0",
        "SDK stopped callbacks=2 rejected=0 close_calls=1 close_error=0 waited=1",
    ] {
        assert!(
            logs.lines().any(|s| s == marker),
            "missing {marker}: {logs}"
        );
    }
    assert_eq!(
        logs.lines()
            .filter(|s| s.starts_with("SDK outer-request "))
            .count(),
        2
    );
    assert_eq!(
        logs.lines()
            .filter(|s| s.starts_with("SDK callback "))
            .count(),
        2
    );
    assert_eq!(fs::read(images.dir.join("origin.img"))?, initial);
    let mut final_cache = initial[..8192].to_vec();
    if denied {
        final_cache[4096] ^= 1;
    }
    assert_eq!(images.cache_bytes(0, 8192)?, final_cache);
    // These lines came from the separate client process via the broker's dedicated output pipe.
    for line in logs
        .lines()
        .filter(|l| l.starts_with("RECEIVED ") || l.starts_with("RECEIVER_REAPED "))
    {
        println!("CLIENT {scenario} {line}");
    }
    println!(
        "BACKEND {scenario} origin_reads={} cache_attempts={} mismatches={} origin_unchanged=1 broker_elevated=0 client_elevated=0",
        cache.counts.origin_reads, cache.counts.cache_reads, cache.counts.checksum_mismatches
    );
    Ok(())
}

use super::*;

pub(super) fn run_all() -> io::Result<()> {
    for grouped in [false, true] {
        for scenario in [
            "ro-client-clean",
            "ro-client-repair",
            "ro-client-origin-error",
            "ro-client-bad-delivery",
        ] {
            run(scenario, grouped)?;
        }
    }
    run("ro-client-short", true)?;
    run("ro-client-short-error", true)?;
    run("ro-client-pressure", true)?;
    Ok(())
}

fn run(scenario: &str, grouped: bool) -> io::Result<()> {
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
    if grouped {
        cache.enable_read_coalescing();
    }
    let pressure = scenario == "ro-client-pressure";
    let mut first_submitted = false;
    if pressure {
        cache.enable_background()?;
        cache.background.as_mut().unwrap().fail_next_growth = true;
    }
    // The broker and independent client have no knowledge of the cache layout.
    // Short reads need only the existing exact-data and medium-error verdicts.
    let wire_case = match scenario {
        "ro-client-short" | "ro-client-pressure" => "ro-client-clean",
        "ro-client-short-error" => "ro-client-origin-error",
        name => name,
    };
    let mut broker = start_broker(wire_case)?;
    let mut input = broker.0.stdout.take().unwrap();
    let mut output = broker.0.stdin.take().unwrap();
    let repair = scenario == "ro-client-repair" || scenario == "ro-client-origin-error";
    let denied = wire_case == "ro-client-origin-error";
    let short = matches!(scenario, "ro-client-short" | "ro-client-short-error");
    // In grouped mode damage a byte outside the actual 1 KiB client slice.
    let changed = if grouped { 8191 } else { 4096 };
    const TRUNCATED: usize = 4096 + 17;
    const PREFIX: usize = 7 * 512;
    for seq in 0..2 {
        let frame = receive(&mut input)?;
        let req = Request::decode(&frame)?;
        assert_eq!(
            (req.kind, req.hint as u32, req.first, req.count, req.fua),
            (READ, seq, 7, 2, false)
        );
        if seq == 1 && (repair || short) {
            let mut corrupt = images.open("cache.img", false, true)?;
            if short {
                assert_eq!(corrupt.metadata()?.len(), 8192);
                // A partial reply that retained the first requested byte would be wrong.
                assert_eq!(images.cache_bytes(PREFIX as u64, 1)?, [initial[PREFIX]]);
                corrupt.seek(SeekFrom::Start(PREFIX as u64))?;
                corrupt.write_all(&[initial[PREFIX] ^ 1])?;
                corrupt.set_len(TRUNCATED as u64)?;
                assert_eq!(images.cache_bytes(PREFIX as u64, 1)?, [initial[PREFIX] ^ 1]);
                assert_eq!(corrupt.metadata()?.len(), TRUNCATED as u64);
            } else {
                let at = changed as u64;
                assert_eq!(images.cache_bytes(at, 1)?, [initial[changed]]);
                corrupt.seek(SeekFrom::Start(at))?;
                corrupt.write_all(&[initial[changed] ^ 1])?;
                assert_eq!(images.cache_bytes(at, 1)?, [initial[changed] ^ 1]);
            }
            drop(corrupt);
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
        if pressure {
            assert_eq!(cache.counts.fill_allocation_skips, 1);
            assert_eq!(cache.counts.cache_write_errors, 0);
            if seq == 0 {
                first_submitted = cache.fill_pending();
                assert!(!first_submitted);
                assert_eq!(cache.visible, [None, None]);
                assert!(images.cache_bytes(0, 8192)?.iter().all(|&b| b == 0));
            } else {
                assert!(cache.fill_pending());
                cache.collect_fills(true);
                assert_eq!(cache.visible, [Some(0), Some(1)]);
            }
        }
        let expected = if pressure {
            (1, 0, 0)
        } else if seq == 0 {
            (if grouped { 1 } else { 2 }, 0, 0)
        } else if short {
            (1, 1, 0)
        } else if repair {
            (1, 2, 1)
        } else {
            (0, if grouped { 1 } else { 2 }, 0)
        };
        assert_eq!(
            (
                cache.counts.origin_reads - before.origin_reads,
                cache.counts.cache_reads - before.cache_reads,
                cache.counts.checksum_mismatches - before.checksum_mismatches
            ),
            expected
        );
        let stopped = seq == 1 && short;
        assert_eq!(cache.counts.cache_read_errors, u64::from(stopped));
        assert_eq!(matches!(cache.cache, CacheFile::Off), stopped);
        if grouped {
            let verified = if seq == 0 || short || denied || pressure {
                0
            } else if repair {
                1
            } else {
                2
            };
            assert_eq!(cache.counts.cache_hit_lines, verified);
        }
        if seq == 1 && denied {
            assert_eq!(result.unwrap_err().raw_os_error(), Some(5));
            assert_eq!(
                (reply.len(), &reply[16..20]),
                (HEADER, &[2, 3, 0x11, 0][..])
            );
            if short {
                assert!(cache.visible.is_empty());
            } else {
                assert!(cache.visible[1].is_none());
            }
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
    if short {
        final_cache.truncate(TRUNCATED);
        final_cache[PREFIX] ^= 1;
    } else if denied {
        final_cache[changed] ^= 1;
    }
    assert_eq!(fs::read(images.dir.join("cache.img"))?, final_cache);
    let label = if grouped {
        scenario.replacen("ro-client-", "grouped-", 1)
    } else {
        scenario.to_owned()
    };
    // These lines came from the separate client process via the broker's dedicated output pipe.
    for line in logs
        .lines()
        .filter(|l| l.starts_with("RECEIVED ") || l.starts_with("RECEIVER_REAPED "))
    {
        println!("CLIENT {label} {line}");
    }
    let counts = cache.counts;
    if grouped {
        let extra = if pressure {
            format!(
                " skipped={} first_submitted={} second_published={}",
                counts.fill_allocation_skips,
                u8::from(first_submitted),
                cache.visible.iter().flatten().count()
            )
        } else {
            String::new()
        };
        println!(
            "BACKEND {label} origin_reads={} cache_attempts={} hit_lines={} mismatches={} read_errors={} stopped={} origin_unchanged=1 broker_elevated=0 client_elevated=0{extra}",
            counts.origin_reads,
            counts.cache_reads,
            counts.cache_hit_lines,
            counts.checksum_mismatches,
            counts.cache_read_errors,
            u8::from(matches!(cache.cache, CacheFile::Off))
        );
    } else {
        println!(
            "BACKEND {label} origin_reads={} cache_attempts={} mismatches={} origin_unchanged=1 broker_elevated=0 client_elevated=0",
            counts.origin_reads, counts.cache_reads, counts.checksum_mismatches
        );
    }
    Ok(())
}

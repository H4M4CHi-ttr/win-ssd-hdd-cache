//! A bounded read cache over two ordinary files for host experiments.
use cache_types::range::{LineSize, checked_range, line_span};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

#[path = "background.rs"]
mod background;
#[path = "hit_runs.rs"]
mod hit_runs;

const BLOCK_BYTES: usize = 4096;
const DEFAULT_CACHE_BYTES: u64 = 2 * BLOCK_BYTES as u64;
// Experiment limit: at most 2^20 volatile metadata entries for 4 KiB lines.
const MAX_CACHE_BYTES: u64 = 1 << 32;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Mapping {
    Direct,
    TwoWayLru,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum ReadGrouping {
    Default,
    Misses,
    Reads,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum ReadFrom {
    Origin,
    Cache,
}

#[derive(Debug, Eq, PartialEq)]
struct BlockRead {
    bytes: Vec<u8>,
    from: ReadFrom,
}

#[derive(Debug)]
enum SectorOp<'a> {
    Read,
    ReadOnce,
    Write(&'a [u8]),
    Flush,
    Unmap,
}

#[derive(Debug, Eq, PartialEq)]
enum SectorReply {
    Data(Vec<u8>),
    Written,
    Flushed,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Publication {
    Published,
    Stale,
}

#[derive(Default, Debug, Clone, Copy)]
struct Counts {
    origin_reads: u64,
    origin_syncs: u64,
    cache_reads: u64,
    cache_hit_lines: u64,
    cache_read_errors: u64,
    checksum_mismatches: u64,
    cache_write_errors: u64,
    fill_allocation_skips: u64,
}

struct Fill {
    block: u64,
    slot: usize,
    bytes: Vec<u8>,
    publishable: bool,
}

enum CacheFile {
    Active(File),
    // The unique file is owned by the worker or its unread reply.
    Writing,
    // Same owner, but the reply can only release the file, never reactivate it.
    Stopping,
    // The already reserved fill alone may finish using this file.
    Draining(File),
    Off,
}

impl CacheFile {
    fn active(&mut self) -> io::Result<&mut File> {
        match self {
            Self::Active(file) => Ok(file),
            _ => Err(io::ErrorKind::Unsupported.into()),
        }
    }
}

struct FileCache {
    // Drop the worker (including any unread completion) and the cache file
    // before releasing the guarded origin, even on transport errors.
    background: Option<Box<background::Worker>>,
    cache: CacheFile,
    origin: File,
    bypass_on_io_error: bool,
    grouping: ReadGrouping,
    capacity: u64,
    visible: Vec<Option<u64>>,
    // Meaningful only while the corresponding block is visible.
    checksums: Vec<u32>,
    // Empty for direct mapping (including a one-slot cache). Otherwise there is
    // one least-recently-used way per set. A trailing singleton never consults it.
    victim_way: Vec<u8>,
    pending: Option<Fill>,
    counts: Counts,
}

// Row n is the contribution of one byte with n zero bytes following it.
static CRC32_TABLES: [[u32; 256]; 8] = {
    let mut tables = [[0; 256]; 8];
    let mut index = 0;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 0 {
                value >> 1
            } else {
                (value >> 1) ^ 0xedb8_8320
            };
            bit += 1;
        }
        tables[0][index] = value;
        index += 1;
    }
    let mut row = 1;
    while row < 8 {
        let mut index = 0;
        while index < 256 {
            let prev = tables[row - 1][index];
            tables[row][index] = (prev >> 8) ^ tables[0][(prev as u8) as usize];
            index += 1;
        }
        row += 1;
    }
    tables
};

fn line_checksum(block: u64, bytes: &[u8]) -> u32 {
    let byte_step =
        |crc: u32, byte: u8| (crc >> 8) ^ CRC32_TABLES[0][((crc as u8) ^ byte) as usize];
    let mut crc = u32::MAX;
    for byte in block
        .to_le_bytes()
        .into_iter()
        .chain((bytes.len() as u32).to_le_bytes())
    {
        crc = byte_step(crc, byte);
    }
    let (chunks, tail) = bytes.as_chunks::<8>();
    for &[a, b, c, d, e, f, g, h] in chunks {
        let [r0, r1, r2, r3] = crc.to_le_bytes();
        crc = CRC32_TABLES[7][(a ^ r0) as usize]
            ^ CRC32_TABLES[6][(b ^ r1) as usize]
            ^ CRC32_TABLES[5][(c ^ r2) as usize]
            ^ CRC32_TABLES[4][(d ^ r3) as usize]
            ^ CRC32_TABLES[3][e as usize]
            ^ CRC32_TABLES[2][f as usize]
            ^ CRC32_TABLES[1][g as usize]
            ^ CRC32_TABLES[0][h as usize];
    }
    for &byte in tail {
        crc = byte_step(crc, byte);
    }
    !crc
}

fn slot_offset(slot: usize) -> u64 {
    slot as u64 * BLOCK_BYTES as u64
}

fn write_cache_line(file: &mut File, slot: usize, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(slot_offset(slot)))?;
    file.write_all(bytes)
}

fn read_at(file: &mut File, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; length];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn invalid_range() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "range outside origin file")
}

// Both file handles stay open while their keys are compared. No path is reopened.
#[cfg(unix)]
fn backing_key(_: &File, metadata: &std::fs::Metadata) -> io::Result<(u64, u128)> {
    use std::os::unix::fs::MetadataExt;
    Ok((metadata.dev(), u128::from(metadata.ino())))
}

#[cfg(windows)]
fn backing_key(file: &File, _: &std::fs::Metadata) -> io::Result<(u64, u128)> {
    let id = fs_id::FileID::new(file)?;
    Ok((id.storage_id(), id.internal_file_id()))
}

#[cfg(not(any(unix, windows)))]
fn backing_key(_: &File, _: &std::fs::Metadata) -> io::Result<(u64, u128)> {
    Err(io::ErrorKind::Unsupported.into())
}

fn require_distinct_backings(origin: (u64, u128), cache: (u64, u128)) -> io::Result<()> {
    if origin.1 == 0 || cache.1 == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "file identity unavailable",
        ));
    }
    if origin == cache {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "origin and cache refer to the same file",
        ));
    }
    Ok(())
}

fn check_cache_bytes(cache_bytes: u64) -> io::Result<()> {
    let line_bytes = BLOCK_BYTES as u64;
    if !(line_bytes..=MAX_CACHE_BYTES).contains(&cache_bytes)
        || !cache_bytes.is_multiple_of(line_bytes)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid cache byte budget",
        ));
    }
    Ok(())
}

// Fully checked, unpublished storage. Preparation borrows the authoritative
// handle, so a failed cold restart cannot release the origin.
struct ColdStorage {
    file: File,
    capacity: u64,
    visible: Vec<Option<u64>>,
    checksums: Vec<u32>,
    victim_way: Vec<u8>,
}

impl ColdStorage {
    fn prepare(origin: &File, cache: File, cache_bytes: u64, mapping: Mapping) -> io::Result<Self> {
        let line_bytes = BLOCK_BYTES as u64;
        check_cache_bytes(cache_bytes)?;
        let original = origin.metadata()?;
        let backing = cache.metadata()?;
        if !original.is_file() || !backing.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected ordinary files",
            ));
        }
        require_distinct_backings(
            backing_key(origin, &original)?,
            backing_key(&cache, &backing)?,
        )?;
        // Slots above the last origin block are unreachable. Keep one for empty
        // origins, whose range checks reject all reads before slot selection.
        let reachable = original.len().div_ceil(line_bytes).max(1);
        let slots = (cache_bytes / line_bytes).min(reachable) as usize;
        let mut visible = Vec::new();
        let mut checksums = Vec::new();
        visible
            .try_reserve_exact(slots)
            .map_err(|_| io::ErrorKind::OutOfMemory)?;
        checksums
            .try_reserve_exact(slots)
            .map_err(|_| io::ErrorKind::OutOfMemory)?;
        let mut victim_way = Vec::new();
        if mapping == Mapping::TwoWayLru && slots > 1 {
            let sets = slots.div_ceil(2);
            victim_way
                .try_reserve_exact(sets)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
            victim_way.resize(sets, 0);
        }
        visible.resize(slots, None);
        checksums.resize(slots, 0);
        Ok(Self {
            file: cache,
            capacity: original.len(),
            visible,
            checksums,
            victim_way,
        })
    }
}

impl FileCache {
    fn new(origin: File, cache: File) -> io::Result<Self> {
        Self::with_cache_bytes(origin, cache, DEFAULT_CACHE_BYTES)
    }

    fn with_cache_bytes(origin: File, cache: File, cache_bytes: u64) -> io::Result<Self> {
        Self::with_mapping(origin, cache, cache_bytes, Mapping::Direct)
    }

    fn with_mapping(
        origin: File,
        cache: File,
        cache_bytes: u64,
        mapping: Mapping,
    ) -> io::Result<Self> {
        let storage = ColdStorage::prepare(&origin, cache, cache_bytes, mapping)?;
        let mut session = Self::origin_only(origin, storage.capacity);
        session.install_storage(storage, None);
        Ok(session)
    }

    fn origin_only(origin: File, capacity: u64) -> Self {
        Self {
            background: None,
            origin,
            cache: CacheFile::Off,
            bypass_on_io_error: false,
            grouping: ReadGrouping::Default,
            capacity,
            visible: Vec::new(),
            checksums: Vec::new(),
            victim_way: Vec::new(),
            pending: None,
            counts: Counts::default(),
        }
    }

    fn stopped_and_idle(&self) -> bool {
        matches!(self.cache, CacheFile::Off) && self.pending.is_none() && self.background.is_none()
    }

    // Preparation must have finished before the new state is made visible.
    fn install_storage(&mut self, storage: ColdStorage, worker: Option<Box<background::Worker>>) {
        debug_assert!(self.stopped_and_idle());
        debug_assert_eq!(storage.capacity, self.capacity);
        self.visible = storage.visible;
        self.checksums = storage.checksums;
        self.victim_way = storage.victim_way;
        self.background = worker;
        self.cache = CacheFile::Active(storage.file);
    }

    // The guarded reader opts out of retrying a failing cache. The lower-level
    // caller-managed experiment can still examine individual repair attempts.
    fn with_io_error_bypass(mut self) -> Self {
        self.bypass_on_io_error = true;
        self
    }

    fn enable_miss_coalescing(&mut self) {
        self.grouping = ReadGrouping::Misses;
    }

    fn enable_read_coalescing(&mut self) {
        self.grouping = ReadGrouping::Reads;
        self.bypass_on_io_error = true;
    }

    fn stop_cache(&mut self) -> io::Result<()> {
        self.drain_background();
        self.begin_stop();
        if matches!(self.cache, CacheFile::Draining(_)) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    // Exclusive access serializes this with synchronous read replies and writes.
    // A sampled fill still owns its slot until complete_fill returns.
    fn begin_stop(&mut self) {
        self.background = None;
        if let Some(fill) = &mut self.pending {
            self.visible.fill(None);
            fill.publishable = false;
            self.cache = match std::mem::replace(&mut self.cache, CacheFile::Off) {
                CacheFile::Active(file) | CacheFile::Draining(file) => CacheFile::Draining(file),
                CacheFile::Off | CacheFile::Writing | CacheFile::Stopping => {
                    unreachable!("a pending fill owns its cache file")
                }
            };
            return;
        }
        self.cache = CacheFile::Off;
        self.visible = Vec::new();
        self.checksums = Vec::new();
        self.victim_way = Vec::new();
    }

    fn set_count(&self) -> usize {
        if self.victim_way.is_empty() {
            self.visible.len()
        } else {
            self.victim_way.len()
        }
    }

    fn set_slots(&self, block: u64) -> std::ops::Range<usize> {
        let set = (block % self.set_count() as u64) as usize;
        let ways = if self.victim_way.is_empty() { 1 } else { 2 };
        let start = set * ways;
        start..(start + ways).min(self.visible.len())
    }

    fn slot(&self, block: u64) -> usize {
        let ways = self.set_slots(block);
        if ways.len() == 1 {
            return ways.start;
        }
        ways.clone()
            .find(|&s| self.visible[s] == Some(block))
            .or_else(|| ways.clone().find(|&s| self.visible[s].is_none()))
            .unwrap_or_else(|| ways.start + usize::from(self.victim_way[ways.start / 2]))
    }

    fn record_use(&mut self, slot: usize) {
        if let Some(victim) = self.victim_way.get_mut(slot / 2) {
            *victim = (1 - slot % 2) as u8;
        }
    }

    fn sector_io(
        &mut self,
        first: u64,
        count: u32,
        force_unit_access: bool,
        op: SectorOp<'_>,
    ) -> io::Result<SectorReply> {
        self.sector_io_with_sync(first, count, force_unit_access, op, File::sync_all)
    }

    // Each request holds an exclusive borrow until its origin I/O and any barrier finish.
    fn sector_io_with_sync(
        &mut self,
        first: u64,
        count: u32,
        force_unit_access: bool,
        op: SectorOp<'_>,
        sync_origin: impl FnOnce(&File) -> io::Result<()>,
    ) -> io::Result<SectorReply> {
        self.sector_io_with_origin(
            first,
            count,
            force_unit_access,
            op,
            File::write_all,
            sync_origin,
        )
    }

    fn sector_io_with_origin(
        &mut self,
        first: u64,
        count: u32,
        force_unit_access: bool,
        op: SectorOp<'_>,
        write_origin: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
        sync_origin: impl FnOnce(&File) -> io::Result<()>,
    ) -> io::Result<SectorReply> {
        const SECTOR_BYTES: u64 = 512;
        const MAX_SECTORS: u32 = 128;

        if matches!(op, SectorOp::Unmap) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if self.capacity == 0 || !self.capacity.is_multiple_of(SECTOR_BYTES) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid sector geometry",
            ));
        }
        let offset = first.checked_mul(SECTOR_BYTES).ok_or_else(invalid_range)?;
        let length = u64::from(count) * SECTOR_BYTES;
        let range = checked_range(offset, length, self.capacity).map_err(|_| invalid_range())?;

        if !matches!(op, SectorOp::Flush) && !(1..=MAX_SECTORS).contains(&count) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid sector count",
            ));
        }
        if matches!(op, SectorOp::Read) && !force_unit_access {
            self.collect_fills(false);
        }
        match op {
            SectorOp::Flush => {
                // A zero count means through end of device. Flushing the whole origin
                // covers both the explicit range and every earlier accepted write.
                if force_unit_access || range.start == self.capacity {
                    return Err(invalid_range());
                }
                self.counts.origin_syncs += 1;
                sync_origin(&self.origin)?;
                return Ok(SectorReply::Flushed);
            }
            SectorOp::Write(bytes) => {
                if bytes.len() != length as usize {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "write payload length mismatch",
                    ));
                }
                self.write_at_with(range.start, bytes, write_origin)?;
                if force_unit_access {
                    self.counts.origin_syncs += 1;
                    sync_origin(&self.origin)?;
                }
                return Ok(SectorReply::Written);
            }
            SectorOp::Read if !force_unit_access && matches!(self.cache, CacheFile::Active(_)) => {}
            SectorOp::ReadOnce if force_unit_access => return Err(invalid_range()),
            SectorOp::Read | SectorOp::ReadOnce => {
                if force_unit_access {
                    self.counts.origin_syncs += 1;
                    sync_origin(&self.origin)?;
                }
                self.counts.origin_reads += 1;
                return read_at(&mut self.origin, range.start, length as usize)
                    .map(SectorReply::Data);
            }
            SectorOp::Unmap => return Err(io::ErrorKind::Unsupported.into()),
        }
        // The count check above guarantees a nonempty, end-exclusive range.
        let first_block = range.start / BLOCK_BYTES as u64;
        let last_block = (range.end - 1) / BLOCK_BYTES as u64;
        let mut batch = background::Batch::default();
        // Preserve the original single-allocation cold path for both modes.
        if first_block < last_block
            && range.start.is_multiple_of(BLOCK_BYTES as u64)
            && range.end.is_multiple_of(BLOCK_BYTES as u64)
            && self.pending.is_none()
            && (first_block..=last_block).all(|block| {
                self.set_slots(block)
                    .all(|slot| self.visible[slot].is_none())
            })
        {
            let bytes = self.read_origin_run(first_block, last_block, last_block, &mut batch)?;
            self.submit_fills(batch);
            return Ok(SectorReply::Data(bytes));
        }

        // A complete ordered hit can return its verified file buffer directly.
        // Allocate a separate reply only when the first slice needs copying.
        let mut output = Vec::new();
        let mut hit_lines = 0;
        let mut pos = range.start;
        while pos < range.end {
            let block = pos / BLOCK_BYTES as u64;
            let within = (pos % BLOCK_BYTES as u64) as usize;
            if let Some(run) = self.hit_run(block, last_block) {
                match run.append(self, block, within, length as usize, &mut output) {
                    Ok(verified) => {
                        hit_lines += verified as u64;
                        pos = range.start + output.len() as u64;
                        continue;
                    }
                    Err(_) => break,
                }
            }
            // Reserve the reply before an origin read can queue optional fills.
            output.reserve_exact(length as usize - output.len());
            let bytes = match self.miss_run_end(block, last_block) {
                Some(end) => self.read_origin_run(block, end, last_block, &mut batch)?,
                None => {
                    let Some(part) = self.read_block_through(block, last_block, &mut batch)? else {
                        break;
                    };
                    hit_lines += u64::from(part.from == ReadFrom::Cache);
                    part.bytes
                }
            };
            let part = bytes
                .get(within..)
                .filter(|part| !part.is_empty())
                .ok_or(io::ErrorKind::UnexpectedEof)?;
            let take = part.len().min((range.end - pos) as usize);
            output.extend_from_slice(&part[..take]);
            pos += take as u64;
        }
        // Only a failed cache read breaks the loop. Earlier hits and queued
        // fills belong to the abandoned reply, even when a prefix passed CRC.
        if pos != range.end {
            drop(batch);
            drop(output);
            let retry = self.fallback_after_cache_read_error(range.start, length as usize)?;
            return Ok(SectorReply::Data(retry.bytes));
        }
        self.submit_fills(batch);
        self.counts.cache_hit_lines += hit_lines;
        Ok(SectorReply::Data(output))
    }

    // This is a tag lookup only. A resident tag ends the run even if its CRC
    // will fail. Its data must still take the normal verification/repair path.
    fn miss_run_end(&self, first: u64, last: u64) -> Option<u64> {
        if self.grouping == ReadGrouping::Default
            || first == last
            || self.pending.is_some()
            || !matches!(self.cache, CacheFile::Active(_))
        {
            return None;
        }
        // An unaligned 64 KiB request can touch 17 lines. Bound the actual
        // origin read to 64 KiB including the parts needed to fill each line.
        let end = (first..=last)
            .take(65536 / BLOCK_BYTES)
            .take_while(|&block| {
                self.set_slots(block)
                    .all(|slot| self.visible[slot] != Some(block))
            })
            .last()?;
        (end > first).then_some(end)
    }

    fn read_origin_run(
        &mut self,
        first: u64,
        end: u64,
        request_last: u64,
        batch: &mut background::Batch,
    ) -> io::Result<Vec<u8>> {
        let (offset, _) = self.block_range(first)?;
        let (last_offset, tail) = self.block_range(end)?;
        let length = (last_offset - offset) as usize + tail;
        debug_assert!(first <= end && end <= request_last && length <= 65536);
        self.counts.origin_reads += 1;
        let bytes = read_at(&mut self.origin, offset, length)?;
        // Nothing from a short run may be published. Select ways in order
        // and protect later hits in the whole request, even beyond this run.
        for (block, line) in (first..=end).zip(bytes.chunks(BLOCK_BYTES)) {
            if self
                .fill_or_queue(batch, block, request_last, self.slot(block), line)
                .is_err()
                && self.bypass_on_io_error
            {
                break;
            }
        }
        Ok(bytes)
    }

    fn block_range(&self, block: u64) -> io::Result<(u64, usize)> {
        let offset = block
            .checked_mul(BLOCK_BYTES as u64)
            .filter(|&offset| offset < self.capacity)
            .ok_or_else(invalid_range)?;
        let length = (self.capacity - offset).min(BLOCK_BYTES as u64);
        Ok((offset, length as usize))
    }

    fn sample(&mut self, block: u64, offset: u64, length: usize, slot: usize) -> io::Result<Fill> {
        self.counts.origin_reads += 1;
        let bytes = read_at(&mut self.origin, offset, length)?;
        Ok(Fill {
            block,
            slot,
            bytes,
            publishable: true,
        })
    }

    fn store(&mut self, fill: &Fill) -> io::Result<Publication> {
        // A delayed fill completes in the physical way reserved at capture.
        self.store_line(fill.block, fill.slot, &fill.bytes, fill.publishable)
    }

    fn store_line(
        &mut self,
        block: u64,
        slot: usize,
        bytes: &[u8],
        publishable: bool,
    ) -> io::Result<Publication> {
        let cache = match &mut self.cache {
            CacheFile::Active(file) => file,
            CacheFile::Draining(file) if !publishable => file,
            _ => return Err(io::ErrorKind::Unsupported.into()),
        };
        // A failed or partial physical write makes the former contents unusable.
        self.visible[slot] = None;
        if let Err(e) = write_cache_line(cache, slot, bytes) {
            self.counts.cache_write_errors += 1;
            if self.bypass_on_io_error {
                self.begin_stop();
            }
            return Err(e);
        }
        if publishable {
            self.publish_line(block, slot, line_checksum(block, bytes));
            Ok(Publication::Published)
        } else {
            Ok(Publication::Stale)
        }
    }

    fn publish_line(&mut self, block: u64, slot: usize, checksum: u32) {
        self.checksums[slot] = checksum;
        self.visible[slot] = Some(block);
        self.record_use(slot);
    }

    fn read_block(&mut self, block: u64) -> io::Result<BlockRead> {
        let mut batch = background::Batch::default();
        let Some(reply) = self.read_block_through(block, block, &mut batch)? else {
            let (offset, length) = self.block_range(block)?;
            return self.fallback_after_cache_read_error(offset, length);
        };
        self.submit_fills(batch);
        Ok(reply)
    }

    fn origin_block(&mut self, offset: u64, length: usize) -> io::Result<BlockRead> {
        self.counts.origin_reads += 1;
        Ok(BlockRead {
            bytes: read_at(&mut self.origin, offset, length)?,
            from: ReadFrom::Origin,
        })
    }

    fn fallback_after_cache_read_error(
        &mut self,
        offset: u64,
        length: usize,
    ) -> io::Result<BlockRead> {
        self.counts.cache_read_errors += 1;
        self.begin_stop();
        self.origin_block(offset, length)
    }

    // Ok(None) asks the caller to retry its entire request. Origin errors
    // propagate directly and must never be reinterpreted as cache failures.
    fn read_block_through(
        &mut self,
        block: u64,
        last_block: u64,
        batch: &mut background::Batch,
    ) -> io::Result<Option<BlockRead>> {
        let (offset, length) = self.block_range(block)?;
        self.collect_fills(false);
        if !matches!(self.cache, CacheFile::Active(_)) {
            return self.origin_block(offset, length).map(Some);
        }
        let slot = self.slot(block);
        if self.visible[slot] == Some(block) {
            self.counts.cache_reads += 1;
            match read_at(self.cache.active()?, slot_offset(slot), length) {
                Ok(bytes) if line_checksum(block, &bytes) == self.checksums[slot] => {
                    self.record_use(slot);
                    return Ok(Some(BlockRead {
                        bytes,
                        from: ReadFrom::Cache,
                    }));
                }
                Ok(_) => self.counts.checksum_mismatches += 1,
                Err(_) if self.bypass_on_io_error => return Ok(None),
                Err(_) => self.counts.cache_read_errors += 1,
            }
            self.visible[slot] = None;
        }
        let fill = self.sample(block, offset, length, slot)?;
        // The origin read has already succeeded. Cache storage is best effort.
        let _ = self.fill_or_queue(batch, block, last_block, fill.slot, &fill.bytes);
        Ok(Some(BlockRead {
            bytes: fill.bytes,
            from: ReadFrom::Origin,
        }))
    }

    // Splitting capture and completion gives the test a deterministic delayed write.
    fn begin_fill(&mut self, block: u64) -> io::Result<()> {
        if !matches!(self.cache, CacheFile::Active(_)) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if self.pending.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "another fill is pending",
            ));
        }
        let (offset, length) = self.block_range(block)?;
        let slot = self.slot(block);
        let fill = self.sample(block, offset, length, slot)?;
        self.visible[slot] = None;
        self.pending = Some(fill);
        Ok(())
    }

    fn complete_fill(&mut self) -> io::Result<Publication> {
        let fill = self
            .pending
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no pending fill"))?;
        // This exclusive borrow holds the slot through the physical write and publication.
        self.store(&fill)
    }

    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.write_at_with(offset, bytes, File::write_all)
    }

    fn write_at_with(
        &mut self,
        offset: u64,
        bytes: &[u8],
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let span = line_span(offset, bytes.len() as u64, self.capacity, LineSize::K4)
            .map_err(|_| invalid_range())?;
        if span.count == 0 {
            return Ok(());
        }
        let blocks = span.first..span.first + span.count;
        if let Some(worker) = &mut self.background {
            worker.invalidate(&blocks);
        }
        // Visit each affected set once, including both ways. Check the tag so
        // a colliding origin block outside the write range stays readable.
        let visits = span.count.min(self.set_count() as u64);
        for offset_in_lines in 0..visits {
            for slot in self.set_slots(span.first + offset_in_lines) {
                if self.visible[slot].is_some_and(|block| blocks.contains(&block)) {
                    self.visible[slot] = None;
                }
            }
        }
        if let Some(fill) = &mut self.pending
            && blocks.contains(&fill.block)
        {
            fill.publishable = false;
        }
        // Invalidation precedes any fallible origin I/O, including partial writes.
        self.origin.seek(SeekFrom::Start(offset))?;
        write(&mut self.origin, bytes)
    }
}

#[cfg(test)]
#[path = "checks.rs"]
mod tests;

#[cfg(windows)]
#[path = "buffered_read.rs"]
mod buffered_read;

#[cfg(windows)]
#[path = "read_stream.rs"]
pub(crate) mod read_stream;

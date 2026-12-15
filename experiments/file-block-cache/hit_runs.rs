//! Read a dense span of resident slots in one logical file operation.
use super::{BLOCK_BYTES, CacheFile, FileCache, ReadGrouping, line_checksum, read_at, slot_offset};
use std::io;

const MAX_LINES: usize = 65536 / BLOCK_BYTES;

pub(super) struct HitRun {
    // The first count slots are in logical block order, not file offset order.
    slots: [usize; MAX_LINES],
    count: usize,
    lowest: usize,
    bytes: usize,
}

impl FileCache {
    pub(super) fn hit_run(&self, first: u64, last: u64) -> Option<HitRun> {
        if self.grouping != ReadGrouping::Reads
            || self.pending.is_some()
            || !matches!(self.cache, CacheFile::Active(_))
        {
            return None;
        }
        let mut run = HitRun {
            slots: [0; MAX_LINES],
            count: 0,
            lowest: 0,
            bytes: 0,
        };
        let mut low = usize::MAX;
        let mut high = 0;
        for (index, block) in (first..=last).take(MAX_LINES).enumerate() {
            let slot = self.slot(block);
            if self.visible[slot] != Some(block) {
                break;
            }
            run.slots[index] = slot;
            low = low.min(slot);
            high = high.max(slot);
            // Distinct visible blocks occupy distinct slots. A later tag can
            // close an earlier gap, e.g. two-way placement [0, 2, 1].
            if high - low != index {
                continue;
            }
            let remaining = self.capacity - block * BLOCK_BYTES as u64;
            let line_len = remaining.min(BLOCK_BYTES as u64) as usize;
            if line_len < BLOCK_BYTES && slot != high {
                // Never read padding following a short final line.
                break;
            }
            run.count = index + 1;
            run.lowest = low;
            run.bytes = index * BLOCK_BYTES + line_len;
        }
        (run.count > 0).then_some(run)
    }
}

impl HitRun {
    fn line<'a>(&self, data: &'a [u8], slot: usize) -> &'a [u8] {
        let begin = (slot - self.lowest) * BLOCK_BYTES;
        &data[begin..(begin + BLOCK_BYTES).min(data.len())]
    }

    // Return zero only after invalidating at least one tag. The next lookup
    // then finds a shorter prefix or a miss. No failed batch changes LRU.
    pub(super) fn append(
        &self,
        cache: &mut FileCache,
        first: u64,
        within: usize,
        limit: usize,
        output: &mut Vec<u8>,
    ) -> io::Result<usize> {
        cache.counts.cache_reads += 1;
        let data = read_at(cache.cache.active()?, slot_offset(self.lowest), self.bytes)?;
        let slots = &self.slots[..self.count];
        let mut intact = true;
        for (i, &slot) in slots.iter().enumerate() {
            let bytes = self.line(&data, slot);
            if line_checksum(first + i as u64, bytes) != cache.checksums[slot] {
                cache.visible[slot] = None;
                cache.counts.checksum_mismatches += 1;
                intact = false;
            }
        }
        if !intact {
            return Ok(0);
        }
        // Slots are distinct and dense. Only an ordered, fully verified run
        // spanning the exact reply can transfer its allocation to the caller.
        if output.is_empty() && within == 0 && data.len() == limit && slots.is_sorted() {
            *output = data;
        } else {
            output.reserve_exact(limit - output.len());
            for (i, &slot) in slots.iter().enumerate() {
                let line = self.line(&data, slot);
                let skip = if i == 0 { within } else { 0 };
                let take = (line.len() - skip).min(limit - output.len());
                output.extend_from_slice(&line[skip..skip + take]);
            }
        }
        for &slot in slots {
            cache.record_use(slot);
        }
        Ok(self.count)
    }
}

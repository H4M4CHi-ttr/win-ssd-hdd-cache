//! One optional, bounded transfer for the ordinary-file reader.
//! The worker owns the cache file during a write. Only the caller owns tags.

use super::{BLOCK_BYTES, CacheFile, FileCache, ReadGrouping, line_checksum, write_cache_line};
use std::fs::File;
use std::io;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread::{self, JoinHandle};

const PER_IO: usize = 65536 / BLOCK_BYTES;
const MAX_LINES: usize = PER_IO + 1;

struct Line {
    block: u64,
    slot: usize,
}

#[derive(Default)]
pub(super) struct Batch {
    // Logical request order. Only the final entry may be short.
    lines: Vec<Line>,
    payload: Vec<u8>,
}

impl Batch {
    fn push(&mut self, line: Line, bytes: &[u8], remaining: usize) -> io::Result<()> {
        // Reserve once. Appending the 17th line must not double a 64 KiB Vec.
        if self.lines.is_empty() {
            let count = remaining.min(MAX_LINES);
            self.lines
                .try_reserve_exact(count)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
            self.payload
                .try_reserve_exact(count * BLOCK_BYTES)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
        }
        debug_assert!(self.lines.len() < MAX_LINES && self.lines.len() < self.lines.capacity());
        debug_assert_eq!(self.payload.len(), self.lines.len() * BLOCK_BYTES);
        debug_assert!(!bytes.is_empty() && bytes.len() <= BLOCK_BYTES);
        debug_assert!(self.payload.len() + bytes.len() <= self.payload.capacity());
        self.lines.push(line);
        self.payload.extend_from_slice(bytes);
        Ok(())
    }

    fn write_to(
        mut self,
        file: &mut File,
        group: bool,
        write: &mut impl FnMut(&mut File, usize, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if !group {
            for (line, bytes) in self.lines.iter().zip(self.payload.chunks(BLOCK_BYTES)) {
                write(file, line.slot, bytes)?;
            }
            return Ok(());
        }
        // Reservations stay with the caller in logical order. Reorder only
        // the worker's private full lines, with at most one swap per position.
        let (blocks, tail) = self.payload.as_chunks_mut::<BLOCK_BYTES>();
        let (lines, short) = self.lines.split_at_mut(blocks.len());
        for i in 0..lines.len() {
            let mut next = i;
            for j in i + 1..lines.len() {
                if lines[j].slot < lines[next].slot {
                    next = j;
                }
            }
            if next != i {
                lines.swap(i, next);
                blocks.swap(i, next);
            }
        }
        let mut start = 0;
        while start < lines.len() {
            let mut end = start + 1;
            while end < lines.len()
                && end - start < PER_IO
                && lines[end].slot == lines[end - 1].slot + 1
            {
                end += 1;
            }
            write(file, lines[start].slot, blocks[start..end].as_flattened())?;
            start = end;
        }
        if let Some(line) = short.first() {
            write(file, line.slot, tail)?;
        }
        Ok(())
    }
}

struct Transfer {
    file: File,
    batch: Batch,
    group: bool,
}

// These permissions live on the calling thread, including after the worker
// has sent its reply but before that reply has been consumed.
struct Reservation {
    block: u64,
    slot: usize,
    checksum: u32,
}

pub(super) struct Worker {
    input: Option<SyncSender<Transfer>>,
    output: Receiver<io::Result<File>>,
    handle: Option<JoinHandle<()>>,
    reservations: Vec<Reservation>,
}

impl Worker {
    #[cfg(windows)]
    pub(super) fn file_writer() -> io::Result<Box<Self>> {
        Self::start(write_cache_line).map(Box::new)
    }

    // End the producer in a test to establish that its real completion is
    // already queued, without letting the caller inspect the result first.
    #[cfg(test)]
    pub(super) fn finish_producer_for_test(&mut self) {
        drop(self.input.take());
        self.handle.take().unwrap().join().unwrap();
    }

    fn start(
        mut write: impl FnMut(&mut File, usize, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let (input, work) = sync_channel::<Transfer>(1);
        // One reply fits even while the owner is closing and joining.
        let (done, output) = sync_channel(1);
        let handle = thread::Builder::new()
            .name("file-cache-fill".into())
            .spawn(move || {
                for mut transfer in work {
                    // write_to consumes the batch. Drop its private payload before
                    // sending the reply which admits the next transfer.
                    let result =
                        transfer
                            .batch
                            .write_to(&mut transfer.file, transfer.group, &mut write);
                    let reply = result.map(|()| transfer.file);
                    if done.send(reply).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            input: Some(input),
            output,
            handle: Some(handle),
            reservations: Vec::new(),
        })
    }

    pub(super) fn invalidate(&mut self, blocks: &std::ops::Range<u64>) {
        self.reservations.retain(|r| !blocks.contains(&r.block));
    }

    fn completion(&self, wait: bool) -> Option<io::Result<File>> {
        if wait {
            return Some(
                self.output
                    .recv()
                    .unwrap_or_else(|_| Err(io::ErrorKind::BrokenPipe.into())),
            );
        }
        match self.output.try_recv() {
            Ok(reply) => Some(reply),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(io::ErrorKind::BrokenPipe.into())),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Also covers malformed input, a broken output stream and unwinding.
        drop(self.input.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl FileCache {
    pub(super) fn enable_background(&mut self) -> io::Result<()> {
        self.enable_background_with(write_cache_line)
    }

    pub(super) fn enable_background_with(
        &mut self,
        write: impl FnMut(&mut File, usize, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> io::Result<()> {
        if self.background.is_some()
            || self.pending.is_some()
            || !matches!(self.cache, CacheFile::Active(_))
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.background = Some(Box::new(Worker::start(write)?));
        self.bypass_on_io_error = true;
        Ok(())
    }

    pub(super) fn fill_pending(&self) -> bool {
        matches!(self.cache, CacheFile::Writing)
    }

    pub(super) fn fill_or_queue(
        &mut self,
        batch: &mut Batch,
        block: u64,
        last_block: u64,
        preferred: usize,
        bytes: &[u8],
    ) -> io::Result<()> {
        if self.pending.is_some() {
            return Ok(());
        }
        let needed_later =
            |slot: usize| self.visible[slot].is_some_and(|tag| block < tag && tag <= last_block);
        if self.background.is_none() {
            if !needed_later(preferred) {
                self.store_line(block, preferred, bytes, true)?;
            }
            return Ok(());
        }
        // A 128-sector request intersects at most 17 lines. No physical way
        // may be written twice in this batch, even on wrap or a singleton set.
        let free = |slot: &usize| {
            !needed_later(*slot) && !batch.lines.iter().any(|line| line.slot == *slot)
        };
        if let Some(slot) = std::iter::once(preferred)
            .chain(self.set_slots(block))
            .find(free)
        {
            let remaining = (last_block - block + 1).min(self.visible.len() as u64) as usize;
            batch.push(Line { block, slot }, bytes, remaining)?;
        }
        Ok(())
    }

    pub(super) fn submit_fills(&mut self, batch: Batch) {
        if batch.lines.is_empty() {
            return;
        }
        // A later line in the same request may already have triggered bypass.
        let Some(worker) = &mut self.background else {
            return;
        };
        let CacheFile::Active(file) = std::mem::replace(&mut self.cache, CacheFile::Writing) else {
            unreachable!("only an active backing can submit a fill")
        };
        // One exclusive borrow covers the first origin sample through this
        // handoff. All subsequent origin writes can revoke these permissions.
        debug_assert!(worker.reservations.is_empty());
        for (line, bytes) in batch.lines.iter().zip(batch.payload.chunks(BLOCK_BYTES)) {
            self.visible[line.slot] = None;
            worker.reservations.push(Reservation {
                block: line.block,
                slot: line.slot,
                checksum: line_checksum(line.block, bytes),
            });
        }
        let sender = worker.input.as_ref().expect("live worker");
        let group = self.grouping == ReadGrouping::Reads;
        if sender.try_send(Transfer { file, batch, group }).is_err() {
            self.counts.cache_write_errors += 1;
            self.begin_stop();
        }
    }

    pub(super) fn collect_fills(&mut self, wait: bool) {
        if !self.fill_pending() {
            return;
        }
        let worker = self.background.as_mut().expect("active transfer");
        match worker.completion(wait) {
            None => {}
            Some(Err(_)) => {
                // Even a successfully written prefix must stay unpublished.
                self.counts.cache_write_errors += 1;
                self.begin_stop();
            }
            Some(Ok(file)) => {
                self.cache = CacheFile::Active(file);
                for entry in std::mem::take(&mut worker.reservations) {
                    self.publish_line(entry.block, entry.slot, entry.checksum);
                }
            }
        }
    }

    pub(super) fn drain_background(&mut self) {
        if let Some(worker) = &mut self.background {
            worker.reservations.clear();
            self.collect_fills(true);
            self.background = None;
        }
    }
}

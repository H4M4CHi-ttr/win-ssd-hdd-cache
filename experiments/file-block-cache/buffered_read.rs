//! Windows buffered reads from two existing files in a caller-controlled local fixture directory.
use super::{Counts, FileCache, Mapping, SectorOp, SectorReply};
use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

const FILE_SHARE_READ: u32 = 1;

pub(super) struct BufferedReadSession {
    // The data handle in this cache also holds the origin's sharing restriction.
    cache: FileCache,
}

impl BufferedReadSession {
    pub(super) fn open_in(dir: &Path, cache_bytes: u64, mapping: Mapping) -> io::Result<Self> {
        let origin = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join("origin.img"))?;
        let cache = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join("cache.img"))?;
        Ok(Self {
            cache: FileCache::with_mapping(origin, cache, cache_bytes, mapping)?,
        })
    }

    pub(super) fn read_sectors(&mut self, first: u64, count: u32) -> io::Result<Vec<u8>> {
        match self.cache.sector_io(first, count, false, SectorOp::Read)? {
            SectorReply::Data(bytes) => Ok(bytes),
            _ => Err(io::Error::other("buffered read returned a non-read reply")),
        }
    }

    pub(super) fn counts(&self) -> Counts {
        self.cache.counts
    }
}

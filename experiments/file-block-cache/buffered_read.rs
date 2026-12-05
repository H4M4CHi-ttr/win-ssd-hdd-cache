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

fn origin_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).share_mode(FILE_SHARE_READ);
    options
}

impl BufferedReadSession {
    pub(super) fn open_in(dir: &Path, cache_bytes: u64, mapping: Mapping) -> io::Result<Self> {
        let origin = origin_options().open(dir.join("origin.img"))?;
        let cache = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join("cache.img"))?;
        Ok(Self {
            cache: FileCache::with_mapping(origin, cache, cache_bytes, mapping)?,
        })
    }

    /// Fresh backing for the stdio example; never open an existing cache for writing.
    pub(super) fn open_with_scratch(
        dir: &Path,
        cache_bytes: u64,
        mapping: Mapping,
    ) -> io::Result<Self> {
        use std::os::windows::fs::MetadataExt;
        use std::path::{Component, Prefix};

        super::check_cache_bytes(cache_bytes)?;
        if !dir.is_absolute()
            || !matches!(dir.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a trusted local drive directory",
            ));
        }
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const REPARSE_POINT: u32 = 0x400;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;

        let origin = origin_options()
            .custom_flags(OPEN_REPARSE_POINT)
            .open(dir.join("origin.img"))?;
        let m = origin.metadata()?;
        if !m.is_file()
            || m.file_attributes() & REPARSE_POINT != 0
            || m.len() == 0
            || !m.len().is_multiple_of(512)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "origin.img must be a nonempty ordinary image of whole sectors",
            ));
        }
        let scratch = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(DELETE_ON_CLOSE | OPEN_REPARSE_POINT)
            .open(dir.join("buffered-reader.tmp"))?;
        Ok(Self {
            cache: FileCache::with_mapping(origin, scratch, cache_bytes, mapping)?,
        })
    }

    pub(super) fn sectors(&self) -> u64 {
        self.cache.capacity / 512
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

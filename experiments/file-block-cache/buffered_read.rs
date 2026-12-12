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

fn ordinary_cache_component(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    if name.ends_with([' ', '.'])
        || name.contains(|c: char| {
            c.is_ascii_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
    {
        return false;
    }
    // DOS device names also apply before an extension, including superscript port digits.
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !matches!(
        port,
        Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

/// Caller controls the drive mapping and the complete directory tree during the session.
pub(super) fn explicit_cache_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let mut parts = path.components();
    matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        && parts.next() == Some(Component::RootDir)
        && parts
            .all(|part| matches!(part, Component::Normal(name) if ordinary_cache_component(name)))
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
            cache: FileCache::with_mapping(origin, cache, cache_bytes, mapping)?
                .with_io_error_bypass(),
        })
    }

    /// Fresh backing for the stdio example; never open an existing cache for writing.
    pub(super) fn open_with_scratch(
        dir: &Path,
        scratch_dir: Option<&Path>,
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

        let normalized;
        let scratch_dir = if let Some(path) = scratch_dir {
            if !explicit_cache_path(path) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "expected a drive-rooted cache directory",
                ));
            }
            // Check the selected directory itself even with a trailing separator or dot.
            normalized = path.components().collect::<std::path::PathBuf>();
            let entry = std::fs::symlink_metadata(&normalized)?;
            if !entry.is_dir() || entry.file_attributes() & REPARSE_POINT != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "cache directory must be an existing ordinary directory",
                ));
            }
            normalized.as_path()
        } else {
            dir
        };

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
            .open(scratch_dir.join("buffered-reader.tmp"))?;
        Ok(Self {
            cache: FileCache::with_mapping(origin, scratch, cache_bytes, mapping)?
                .with_io_error_bypass(),
        })
    }

    pub(super) fn sectors(&self) -> u64 {
        self.cache.capacity / 512
    }

    pub(super) fn stop_cache(&mut self) -> io::Result<()> {
        self.cache.stop_cache()
    }

    pub(super) fn enable_miss_coalescing(&mut self) {
        self.cache.enable_miss_coalescing();
    }

    pub(super) fn enable_background(&mut self) -> io::Result<()> {
        self.cache.enable_background()
    }

    pub(super) fn background_enabled(&self) -> bool {
        self.cache.background.is_some()
    }

    pub(super) fn fill_pending(&self) -> bool {
        self.cache.fill_pending()
    }

    pub(super) fn wait_fill(&mut self) {
        self.cache.collect_fills(true);
    }

    #[cfg(test)]
    pub(super) fn finish_producer_for_test(&mut self) {
        self.cache
            .background
            .as_mut()
            .unwrap()
            .finish_producer_for_test();
    }

    #[cfg(test)]
    pub(super) fn background_for_test(
        &mut self,
        write: impl FnMut(&mut std::fs::File, usize, &[u8]) -> io::Result<()> + Send + 'static,
    ) -> io::Result<()> {
        self.cache.enable_background_with(write)
    }

    pub(super) fn read_sectors(&mut self, first: u64, count: u32) -> io::Result<Vec<u8>> {
        self.read_data(first, count, SectorOp::Read)
    }

    pub(super) fn read_once(&mut self, first: u64, count: u32) -> io::Result<Vec<u8>> {
        self.read_data(first, count, SectorOp::ReadOnce)
    }

    fn read_data(&mut self, first: u64, count: u32, op: SectorOp<'_>) -> io::Result<Vec<u8>> {
        match self.cache.sector_io(first, count, false, op)? {
            SectorReply::Data(bytes) => Ok(bytes),
            _ => Err(io::Error::other("buffered read returned a non-read reply")),
        }
    }

    pub(super) fn counts(&self) -> Counts {
        self.cache.counts
    }

    #[cfg(test)]
    pub(super) fn test_cache_file(&mut self) -> io::Result<&mut std::fs::File> {
        self.cache.cache.active()
    }
}

//! Protected Windows buffered reads from an ordinary file in a caller-controlled directory.
use super::{
    ColdStorage, Counts, FileCache, Mapping, SectorOp, SectorReply, background::Worker, backing_key,
};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const FILE_SHARE_READ: u32 = 1;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REPARSE_POINT: u32 = 0x400;
type FileKey = (u64, u128);

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Startup {
    Active,
    Restartable,
    Off,
}

struct Restart {
    directory: PathBuf,
    directory_key: FileKey,
    origin_key: FileKey,
    cache_bytes: u64,
    mapping: Mapping,
    background: bool,
}

fn check_directory(path: &Path) -> io::Result<(File, FileKey)> {
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_SHARE_WRITE: u32 = 2;
    // Keep this directory open without delete sharing through create_new.
    // Ancestors and drive mappings must still be controlled by the caller.
    let directory = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = directory.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let key = backing_key(&directory, &metadata)?;
    if key.1 == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok((directory, key))
}

fn create_scratch(directory: &Path) -> io::Result<File> {
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(DELETE_ON_CLOSE | OPEN_REPARSE_POINT)
        .open(directory.join("buffered-reader.tmp"))
}

pub(super) struct BufferedReadSession {
    // The data handle in this cache also holds the origin's sharing restriction.
    cache: FileCache,
    restart: Option<Restart>,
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
            restart: None,
        })
    }

    /// Fresh backing for the stdio example; never open an existing cache for writing.
    pub(super) fn open_with_scratch(
        dir: &Path,
        scratch_dir: Option<&Path>,
        cache_bytes: u64,
        mapping: Mapping,
        startup: Startup,
    ) -> io::Result<Self> {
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
        let guard = (startup != Startup::Active)
            .then(|| check_directory(scratch_dir))
            .transpose()?;
        let restart = if let Some((_, directory_key)) = &guard {
            let origin_key = backing_key(&origin, &m)?;
            if origin_key.1 == 0 {
                return Err(io::ErrorKind::Unsupported.into());
            }
            Some(Restart {
                directory: scratch_dir.to_owned(),
                directory_key: *directory_key,
                origin_key,
                cache_bytes,
                mapping,
                background: false,
            })
        } else {
            None
        };
        let cache = if startup == Startup::Off {
            // Deliberately do not probe or create the scratch name.
            FileCache::origin_only(origin, m.len())
        } else {
            FileCache::with_mapping(origin, create_scratch(scratch_dir)?, cache_bytes, mapping)?
        };
        drop(guard);
        Ok(Self {
            cache: cache.with_io_error_bypass(),
            restart,
        })
    }

    pub(super) fn restart_allowed(&self) -> bool {
        self.restart.is_some()
    }

    pub(super) fn restart_cache(&mut self) -> io::Result<bool> {
        self.restart_with(Worker::file_writer)
    }

    // Ok(false) leaves active or undrained work alone. Any error opening a
    // replacement leaves the stopped session on its original handle.
    pub(super) fn restart_with(
        &mut self,
        start: impl FnOnce() -> io::Result<Box<Worker>>,
    ) -> io::Result<bool> {
        let Some(plan) = &self.restart else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let cache = &mut self.cache;
        if !cache.stopped_and_idle() {
            return Ok(false);
        }
        let origin = cache.origin.metadata()?;
        if !origin.is_file()
            || origin.file_attributes() & REPARSE_POINT != 0
            || origin.len() != cache.capacity
            || backing_key(&cache.origin, &origin)? != plan.origin_key
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let (_guard, key) = check_directory(&plan.directory)?;
        if key != plan.directory_key {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let file = create_scratch(&plan.directory)?;
        let storage = ColdStorage::prepare(&cache.origin, file, plan.cache_bytes, plan.mapping)?;
        if storage.capacity != cache.capacity {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let worker = plan.background.then(start).transpose()?;
        // The guarded origin, error policy, counters and read mode never move.
        // No fallible operation remains once the fresh state becomes visible.
        cache.install_storage(storage, worker);
        Ok(true)
    }

    pub(super) fn sectors(&self) -> u64 {
        self.cache.capacity / 512
    }

    pub(super) fn stop_cache(&mut self) -> io::Result<()> {
        self.cache.stop_cache()
    }

    pub(super) fn try_stop_cache(&mut self) -> bool {
        self.cache.try_stop_cache()
    }

    pub(super) fn enable_miss_coalescing(&mut self) {
        self.cache.enable_miss_coalescing();
    }

    pub(super) fn enable_read_coalescing(&mut self) {
        self.cache.enable_read_coalescing();
    }

    pub(super) fn coalesces_hits(&self) -> bool {
        self.cache.grouping == super::ReadGrouping::Reads
    }

    pub(super) fn enable_background(&mut self) -> io::Result<()> {
        // While starting off, remember the policy without creating a worker.
        if !(self.cache.stopped_and_idle() && self.restart.is_some()) {
            self.cache.enable_background()?;
        }
        if let Some(plan) = &mut self.restart {
            plan.background = true;
        }
        Ok(())
    }

    pub(super) fn background_requested(&self) -> bool {
        self.background_enabled() || self.restart.as_ref().is_some_and(|plan| plan.background)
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
        self.cache.enable_background_with(write)?;
        if let Some(plan) = &mut self.restart {
            plan.background = true;
        }
        Ok(())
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
    pub(super) fn test_state(&mut self) -> &mut FileCache {
        &mut self.cache
    }

    #[cfg(test)]
    pub(super) fn test_cache_file(&mut self) -> io::Result<&mut std::fs::File> {
        self.cache.cache.active()
    }
}

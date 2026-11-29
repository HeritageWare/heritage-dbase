//! DOS filename resolution, directory summaries and atomic file updates.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn table_path(directory: &Path, name: &str) -> io::Result<PathBuf> {
    resolve(&with_extension(directory, name, "dbf")?)
}

pub(super) fn named_path(directory: &Path, name: &str, extension: &str) -> io::Result<PathBuf> {
    let path = with_extension(directory, name, extension)?;
    if !has_extension(&path, extension) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("expected a .{extension} file"),
        ));
    }
    Ok(path)
}

pub(super) fn with_extension(directory: &Path, name: &str, extension: &str) -> io::Result<PathBuf> {
    let mut path = directory.join(name);
    if path.extension().is_none() && !path.set_extension(extension) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid file name",
        ));
    }
    Ok(path)
}

pub(super) fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
}

pub(super) fn resolve(path: &Path) -> io::Result<PathBuf> {
    let invalid_name = || io::Error::new(io::ErrorKind::InvalidInput, "invalid table name");
    let parent = path.parent().ok_or_else(invalid_name)?;
    let name = path.file_name().ok_or_else(invalid_name)?;
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(_) if path.symlink_metadata().is_ok() => return Ok(path.to_owned()),
        Err(error) => return Err(error),
    };

    // Prefer exact spelling and otherwise match the DOS name case-insensitively.
    let mut matching = None;
    let mut ambiguous = false;
    for entry in entries {
        let entry = entry?;
        let entry_name = entry.file_name();
        if entry_name == name {
            return Ok(entry.path());
        }
        if entry_name.eq_ignore_ascii_case(name) {
            ambiguous |= matching.is_some();
            matching = Some(entry.path());
        }
    }
    if ambiguous {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ambiguous table name",
        ));
    }
    matching.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file does not exist"))
}

pub(super) struct DirectoryEntry {
    pub name: String,
    pub bytes: u64,
    pub records: Option<u32>,
}

pub(super) fn tables(directory: &Path) -> io::Result<Vec<DirectoryEntry>> {
    let mut tables = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(OsStr::new("dbf")))
        {
            continue;
        }
        let metadata = match path.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !metadata.is_file() {
            continue;
        }
        tables.push(DirectoryEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            bytes: metadata.len(),
            records: header_count(&path),
        });
    }
    tables.sort_unstable_by(|left, right| {
        left.name
            .to_ascii_uppercase()
            .cmp(&right.name.to_ascii_uppercase())
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(tables)
}

fn header_count(path: &Path) -> Option<u32> {
    let mut header = [0; 32];
    File::open(path).ok()?.read_exact(&mut header).ok()?;
    match header {
        [0x02, a, b, ..] => Some(u32::from(u16::from_le_bytes([a, b]))),
        [0x03 | 0x83, _, _, _, a, b, c, d, ..] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

pub(super) struct StagedFile {
    path: PathBuf,
    target: PathBuf,
}

impl StagedFile {
    pub fn new(target: &Path, bytes: &[u8]) -> io::Result<Self> {
        let parent = target
            .parent()
            .ok_or_else(|| io::Error::other("Missing parent directory"))?;
        let permissions = match target.metadata() {
            Ok(metadata) if metadata.is_file() => Some(metadata.permissions()),
            Ok(_) => return Err(io::Error::other("Destination must be a regular file")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        loop {
            let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                ".heritage-dbase-{}-{serial}.tmp",
                std::process::id()
            ));
            let mut file = match File::options().write(true).create_new(true).open(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                result => result?,
            };
            let staged = Self {
                path,
                target: target.to_owned(),
            };
            file.write_all(bytes)?;
            if let Some(permissions) = permissions {
                file.set_permissions(permissions)?;
            }
            file.sync_all()?;
            return Ok(staged);
        }
    }

    pub fn replace(&self) -> io::Result<()> {
        fs::rename(&self.path, &self.target)
    }

    pub fn create(&self) -> io::Result<()> {
        fs::hard_link(&self.path, &self.target)
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

//! Read-only DBF file resolution and directory summaries.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub(super) fn table_path(directory: &Path, name: &str) -> io::Result<PathBuf> {
    let mut path = directory.join(name);
    if path.extension().is_none() && !path.set_extension("dbf") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid table name",
        ));
    }
    let invalid_name = || io::Error::new(io::ErrorKind::InvalidInput, "invalid table name");
    let parent = path.parent().ok_or_else(invalid_name)?;
    let name = path.file_name().ok_or_else(invalid_name)?;
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(_) if path.symlink_metadata().is_ok() => return Ok(path),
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
        [0x03, _, _, _, a, b, c, d, ..] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

//! Read-only tooling for historical dBASE formats and commands.

pub mod dbf;
pub mod runtime;
pub mod session;

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Read a regular input file within a byte limit.
pub fn read_input(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let metadata = path.metadata()?;
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("input must be a regular file of at most {max_bytes} bytes"),
        )
    };
    if !metadata.is_file() || metadata.len() > max_bytes as u64 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(invalid());
    }
    Ok(bytes)
}

//! dBASE III memo blocks and their ASCII decimal DBF pointers.

use super::dbase3::{Error, MAX_FILE_BYTES};

pub(super) const BLOCK_BYTES: usize = 512;
const TERMINATOR: [u8; 2] = [0x1A, 0x1A];

pub(super) struct MemoFile {
    bytes: Vec<u8>,
    ends: Vec<usize>,
}

impl MemoFile {
    pub(super) fn parse(bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Limit("64 MiB DBT size"));
        }
        if bytes.len() < BLOCK_BYTES || !bytes.len().is_multiple_of(BLOCK_BYTES) {
            return Err(Error::Memo("expected whole 512-byte DBT blocks"));
        }
        let next = next_block(&bytes);
        if !(1..=bytes.len() / BLOCK_BYTES).contains(&next) {
            return Err(Error::Memo("next free block is outside the DBT"));
        }

        // Cache the first terminator at or after each block boundary. A pair
        // can straddle a boundary, and multiple DBF fields can share a block.
        let mut ends = vec![0; next];
        let mut end = 0;
        for block in (1..next).rev() {
            let offset = block * BLOCK_BYTES;
            let limit = (offset + BLOCK_BYTES + 1).min(next * BLOCK_BYTES);
            if let Some(index) = bytes[offset..limit]
                .windows(2)
                .position(|pair| pair == TERMINATOR)
            {
                end = offset + index;
            }
            ends[block] = end;
        }
        Ok(Self { bytes, ends })
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn content(&self, pointer: &[u8]) -> Result<&[u8], Error> {
        let block = block_number(pointer)?;
        if block == 0 {
            return Ok(&[]);
        }
        let end = *self
            .ends
            .get(block)
            .ok_or(Error::Memo("memo block is outside the DBT"))?;
        if end == 0 {
            return Err(Error::Memo("memo terminator is missing"));
        }
        Ok(&self.bytes[block * BLOCK_BYTES..end])
    }
}

pub(super) fn block_number(pointer: &[u8]) -> Result<usize, Error> {
    let text = str::from_utf8(pointer)
        .map_err(|_| Error::Memo("invalid memo block pointer"))?
        .trim_matches(|ch| ch == ' ' || ch == '\0');
    if text.is_empty() {
        return Ok(0);
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Memo("invalid memo block pointer"));
    }
    text.parse()
        .map_err(|_| Error::Memo("invalid memo block pointer"))
}

pub(super) fn empty() -> Vec<u8> {
    let mut bytes = vec![0; BLOCK_BYTES];
    bytes[..4].copy_from_slice(&1u32.to_le_bytes());
    bytes
}

pub(super) fn append(bytes: &mut Vec<u8>, text: &[u8]) -> Result<[u8; 10], &'static str> {
    if text.is_empty() {
        return Ok([b' '; 10]);
    }
    let start = next_block(bytes) * BLOCK_BYTES;
    let end = start + text.len();
    let next = (end + TERMINATOR.len()).div_ceil(BLOCK_BYTES);
    if next > MAX_FILE_BYTES / BLOCK_BYTES {
        return Err("DBT limit exceeded: 64 MiB");
    }
    bytes.resize(next * BLOCK_BYTES, 0);
    bytes[start..end].copy_from_slice(text);
    bytes[end..end + TERMINATOR.len()].copy_from_slice(&TERMINATOR);
    bytes[end + TERMINATOR.len()..].fill(0);
    bytes[..4].copy_from_slice(&(next as u32).to_le_bytes());
    let mut pointer = [b' '; 10];
    let number = (start / BLOCK_BYTES).to_string();
    pointer[10 - number.len()..].copy_from_slice(number.as_bytes());
    Ok(pointer)
}

fn next_block(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().expect("validated DBT header")) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_split_terminators_blank_pointers_and_shared_blocks() {
        let mut bytes = empty();
        let text = vec![b'x'; BLOCK_BYTES - 1];
        assert_eq!(append(&mut bytes, &text), Ok(*b"         1"));
        assert_eq!(append(&mut bytes, b"next"), Ok(*b"         3"));
        assert_eq!(append(&mut bytes, b""), Ok(*b"          "));
        let memos = MemoFile::parse(bytes).unwrap();
        assert_eq!(memos.content(b"0000000001"), Ok(text.as_slice()));
        assert_eq!(memos.content(b"         3"), Ok(b"next".as_slice()));
        for pointer in [b"          ", b"0000000000", b"\0\0\0\0\0\0\0\0\0\0"] {
            assert_eq!(memos.content(pointer), Ok(b"".as_slice()));
        }
    }

    #[test]
    fn validates_block_bounds_and_terminators() {
        assert!(matches!(MemoFile::parse(vec![0; 511]), Err(Error::Memo(_))));
        assert!(matches!(MemoFile::parse(vec![0; 512]), Err(Error::Memo(_))));
        let mut bytes = empty();
        bytes.resize(2 * BLOCK_BYTES, b'x');
        bytes[..4].copy_from_slice(&2u32.to_le_bytes());
        let memos = MemoFile::parse(bytes).unwrap();
        for pointer in [b"         1", b"         2", b"        -1", b"         X"] {
            assert!(matches!(memos.content(pointer), Err(Error::Memo(_))));
        }
    }
}

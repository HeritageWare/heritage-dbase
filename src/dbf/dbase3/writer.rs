//! Byte-preserving edits for fixed-width DBF records.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use heritage_dos_console::{CodePage, encode_char};

use crate::dbf::{dbase2, dbt};

use super::{
    DESCRIPTOR_WIDTH, Field, FieldType, HEADER_WIDTH, MAX_FIELDS, MAX_FILE_BYTES, MemoFile, Table,
};

pub(crate) struct FieldSpec {
    pub name: String,
    pub kind: FieldType,
    pub width: u8,
    pub decimals: u8,
}

impl FieldSpec {
    pub(crate) fn disk_name(&self, index: usize) -> Result<String, String> {
        let name = self.name.trim().to_ascii_uppercase();
        if !(1..=10).contains(&name.len()) || name.as_bytes().contains(&0) {
            return Err(format!("Invalid name for field {}", index + 1));
        }
        Ok(name)
    }
}

pub(crate) fn create(fields: &[FieldSpec]) -> Result<Table<'static>, String> {
    if !(1..=MAX_FIELDS).contains(&fields.len()) {
        return Err("Enter between 1 and 128 fields".into());
    }
    let header_width = HEADER_WIDTH + DESCRIPTOR_WIDTH * fields.len() + 1;
    let mut bytes = vec![0; header_width];
    let has_memos = fields.iter().any(|field| field.kind == FieldType::Memo);
    bytes[0] = if has_memos { 0x83 } else { 0x03 };
    bytes[8..10].copy_from_slice(&(header_width as u16).to_le_bytes());
    let mut record_width = 1u16;
    for (index, field) in fields.iter().enumerate() {
        let name = field.disk_name(index)?;
        let offset = HEADER_WIDTH + index * DESCRIPTOR_WIDTH;
        let descriptor = &mut bytes[offset..offset + DESCRIPTOR_WIDTH];
        descriptor[..name.len()].copy_from_slice(name.as_bytes());
        descriptor[11] = field.kind.marker() as u8;
        descriptor[12..16].copy_from_slice(&u32::from(record_width).to_le_bytes());
        descriptor[16] = field.width;
        descriptor[17] = field.decimals;
        record_width += u16::from(field.width);
    }
    bytes[10..12].copy_from_slice(&record_width.to_le_bytes());
    bytes[header_width - 1] = 0x0D;
    let table = finish(bytes, 0)?;
    if has_memos {
        table
            .with_memos(dbt::empty())
            .map_err(|error| error.to_string())
    } else {
        Ok(table)
    }
}

pub(crate) struct Edit {
    bytes: Vec<u8>,
    count: usize,
    width: usize,
    header: usize,
    memos: Option<Arc<MemoFile>>,
    memo_bytes: Option<Vec<u8>>,
}

impl Edit {
    pub fn new(table: &Table<'_>) -> Self {
        Self {
            bytes: table.bytes[..table.record_range.end].to_vec(),
            count: table.record_count,
            width: table.record_width,
            header: table.record_range.start,
            memos: table.memos.clone(),
            memo_bytes: None,
        }
    }

    pub fn append(&mut self) -> Result<usize, &'static str> {
        if self.bytes.len() + self.width >= MAX_FILE_BYTES {
            return Err("DBF limit exceeded: 64 MiB");
        }
        if self.bytes[0] == dbase2::MARKER && self.count == usize::from(u16::MAX) {
            return Err("dBASE II supports at most 65535 records");
        }
        self.bytes.resize(self.bytes.len() + self.width, b' ');
        self.count += 1;
        Ok(self.count)
    }

    pub fn field(&mut self, number: usize, field: &Field, value: &[u8]) {
        let record = self.header + (number - 1) * self.width;
        self.bytes[record + field.span.start..record + field.span.end].copy_from_slice(value);
    }

    pub fn write_field(
        &mut self,
        number: usize,
        field: &Field,
        input: &str,
    ) -> Result<(), &'static str> {
        if field.kind() == FieldType::Memo {
            self.write_memo(number, field, &encode_memo(input)?)?;
        } else {
            self.field(number, field, &format_field(field, input)?);
        }
        Ok(())
    }

    pub fn write_memo(
        &mut self,
        number: usize,
        field: &Field,
        text: &[u8],
    ) -> Result<(), &'static str> {
        let memos = self.memos.as_ref().ok_or("DBT memo file is missing")?;
        let pointer = if text.is_empty() {
            [b' '; 10]
        } else {
            let bytes = self
                .memo_bytes
                .get_or_insert_with(|| memos.bytes().to_vec());
            dbt::append(bytes, text)?
        };
        self.field(number, field, &pointer);
        Ok(())
    }

    pub fn mark(&mut self, number: usize, deleted: bool) {
        self.bytes[self.header + (number - 1) * self.width] = if deleted { b'*' } else { b' ' };
    }

    pub fn empty(table: &Table<'_>) -> Self {
        let header = table.record_range.start;
        Self {
            bytes: table.bytes[..header].to_vec(),
            count: 0,
            width: table.record_width,
            header,
            memos: table.memos.clone(),
            memo_bytes: table.memos.as_ref().map(|_| dbt::empty()),
        }
    }

    pub fn pack(&mut self, fields: &[Field]) -> Result<(), String> {
        let mut output = self.header;
        for input in (self.header..self.bytes.len()).step_by(self.width) {
            if self.bytes[input] == b' ' {
                self.bytes.copy_within(input..input + self.width, output);
                output += self.width;
            }
        }
        self.bytes.truncate(output);
        self.count = (output - self.header) / self.width;
        if let Some(memos) = &self.memos {
            let fields: Vec<_> = fields
                .iter()
                .filter(|field| field.kind() == FieldType::Memo)
                .collect();
            let mut compacted = dbt::empty();
            let mut moved = HashMap::new();
            for record in self.bytes[self.header..].chunks_exact_mut(self.width) {
                for field in &fields {
                    let pointer = &mut record[field.span.clone()];
                    let block = dbt::block_number(pointer).map_err(|error| error.to_string())?;
                    let updated = match moved.entry(block) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let text = memos.content(pointer).map_err(|error| error.to_string())?;
                            entry.insert(dbt::append(&mut compacted, text)?)
                        }
                    };
                    pointer.copy_from_slice(updated);
                }
            }
            self.memo_bytes = Some(compacted);
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Table<'static>, String> {
        let table = finish(self.bytes, self.count)?;
        if let Some(bytes) = self.memo_bytes {
            table.with_memos(bytes)
        } else {
            table.attach_memos(self.memos)
        }
        .map_err(|error| error.to_string())
    }
}

fn finish(mut bytes: Vec<u8>, count: usize) -> Result<Table<'static>, String> {
    let date = today();
    if bytes[0] == dbase2::MARKER {
        return dbase2::finish(bytes, count, date);
    }
    bytes[1..4].copy_from_slice(&date);
    bytes[4..8].copy_from_slice(&(count as u32).to_le_bytes());
    bytes.push(0x1A);
    Table::parse_owned(bytes).map_err(|error| error.to_string())
}

pub(crate) fn today() -> [u8; 3] {
    let (year, month, day) = calendar_today();
    [(year - 1900) as u8, month, day]
}

pub(crate) fn calendar_today() -> (u16, u8, u8) {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400;
    // Convert Unix days to a March-based Gregorian date.
    let days = days + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = (month + 2) % 12 + 1;
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    (year as u16, month as u8, day as u8)
}

pub(crate) fn encode(text: &str) -> Result<Vec<u8>, &'static str> {
    text.chars()
        .map(|ch| {
            encode_char(CodePage::Cp437, ch)
                .filter(|_| !ch.is_control())
                .ok_or("Text contains a character outside CP437")
        })
        .collect()
}

fn encode_memo(text: &str) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let byte = match ch {
            '\r' => b'\r',
            '\n' => b'\n',
            '\t' => b'\t',
            _ => encode_char(CodePage::Cp437, ch)
                .filter(|&byte| !ch.is_control() && byte != 0x1A)
                .ok_or("Text contains a character outside CP437 memo text")?,
        };
        bytes.push(byte);
    }
    Ok(bytes)
}

pub(crate) fn format_field(field: &Field, input: &str) -> Result<Vec<u8>, &'static str> {
    let trimmed = input.trim_ascii();
    let value = match field.kind() {
        FieldType::Character => encode(input)?,
        FieldType::Memo => return Err("Memo values require a DBT"),
        _ if trimmed.is_empty() => Vec::new(),
        FieldType::Numeric => decimal(trimmed, usize::from(field.decimals()))?,
        FieldType::Logical => match trimmed.to_ascii_uppercase().as_str() {
            "T" | "Y" | ".T." | ".TRUE." => vec![b'T'],
            "F" | "N" | ".F." | ".FALSE." => vec![b'F'],
            "?" => vec![b'?'],
            _ => return Err("Enter T, F, Y, N or ?"),
        },
        FieldType::Date if valid_date(trimmed) => trimmed.as_bytes().to_vec(),
        FieldType::Date => return Err("Enter a valid date as YYYYMMDD"),
    };
    let width = field.width();
    if value.len() > width {
        return Err("Value does not fit field width");
    }
    let mut result = vec![b' '; width];
    let start = if field.kind() == FieldType::Numeric {
        width - value.len()
    } else {
        0
    };
    result[start..start + value.len()].copy_from_slice(&value);
    Ok(result)
}

fn decimal(text: &str, places: usize) -> Result<Vec<u8>, &'static str> {
    let negative = text.starts_with('-');
    let text = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (integer, fraction) = text.split_once('.').unwrap_or((text, ""));
    if (integer.is_empty() && fraction.is_empty())
        || !integer
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err("Enter a decimal number");
    }
    let integer = integer.trim_start_matches('0');
    let mut digits = Vec::from(if integer.is_empty() {
        b"0"
    } else {
        integer.as_bytes()
    });
    let length = digits.len() + places;
    digits.extend(fraction.bytes().take(places));
    digits.resize(length, b'0');
    if fraction
        .as_bytes()
        .get(places)
        .is_some_and(|&digit| digit >= b'5')
    {
        if let Some(index) = digits.iter().rposition(|&digit| digit < b'9') {
            digits[index] += 1;
            digits[index + 1..].fill(b'0');
        } else {
            digits.fill(b'0');
            digits.insert(0, b'1');
        }
    }
    if negative && digits.iter().any(|&digit| digit != b'0') {
        digits.insert(0, b'-');
    }
    if places > 0 {
        digits.insert(digits.len() - places, b'.');
    }
    Ok(digits)
}

fn valid_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 8 || !bytes.iter().all(u8::is_ascii_digit) {
        return false;
    }
    let year: u16 = text[..4].parse().expect("year digits");
    let month: u8 = text[4..6].parse().expect("month digits");
    let day: u8 = text[6..].parse().expect("day digits");
    valid_calendar_date(year, month, day)
}

pub(crate) fn valid_calendar_date(year: u16, month: u8, day: u8) -> bool {
    let limit = match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    year != 0 && day != 0 && day <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_c_n_l_and_d_without_losing_decimal_digits() {
        let table = create(&[
            FieldSpec {
                name: "TEXT".into(),
                kind: FieldType::Character,
                width: 4,
                decimals: 0,
            },
            FieldSpec {
                name: "NUM".into(),
                kind: FieldType::Numeric,
                width: 20,
                decimals: 2,
            },
            FieldSpec {
                name: "FLAG".into(),
                kind: FieldType::Logical,
                width: 1,
                decimals: 0,
            },
            FieldSpec {
                name: "STAMP".into(),
                kind: FieldType::Date,
                width: 8,
                decimals: 0,
            },
        ])
        .unwrap();
        let [text, number, logical, date] = table.fields() else {
            unreachable!()
        };
        assert_eq!(format_field(text, "é"), Ok(b"\x82   ".to_vec()));
        assert!(format_field(text, "abcdx").is_err());
        assert!(format_field(text, "🎉").is_err());
        assert_eq!(
            format_field(number, "9007199254740993.125"),
            Ok(b" 9007199254740993.13".to_vec())
        );
        assert_eq!(
            format_field(number, "-.995"),
            Ok(b"               -1.00".to_vec())
        );
        assert_eq!(format_field(number, ""), Ok(vec![b' '; 20]));
        assert!(format_field(number, "99999999999999999.995").is_err());
        assert!(format_field(number, "1.2.3").is_err());
        assert_eq!(format_field(logical, ".FALSE."), Ok(b"F".to_vec()));
        assert_eq!(format_field(logical, "?"), Ok(b"?".to_vec()));
        assert_eq!(format_field(date, "20000229"), Ok(b"20000229".to_vec()));
        assert!(format_field(date, "19000229").is_err());
        assert!(format_field(date, "20240431").is_err());
    }

    #[test]
    fn rejects_duplicate_and_invalid_field_descriptors() {
        let field = |name: &str, width| FieldSpec {
            name: name.to_owned(),
            kind: FieldType::Character,
            width,
            decimals: 0,
        };
        assert!(create(&[]).is_err());
        assert!(create(&[field("name", 1), field("NAME", 1)]).is_err());
        assert!(create(&[field("TOO_LONG_FIELD", 1)]).is_err());
        assert!(create(&[field("INVALID!", 1)]).is_err());
        assert!(create(&[field("NAME", 255)]).is_err());
    }
}

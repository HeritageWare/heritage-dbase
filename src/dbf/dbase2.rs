//! Fixed-header DBF reader and writer for the DOS dBASE II profile.

use std::borrow::Cow;

use super::dbase3::{
    Error, FieldType, MAX_FILE_BYTES, Table, UpdateDate, read_fields, writer::FieldSpec,
};

const HEADER_WIDTH: usize = 8;
const DESCRIPTOR_WIDTH: usize = 16;
pub(crate) const MAX_FIELDS: usize = 32;
const DATA_START: usize = HEADER_WIDTH + MAX_FIELDS * DESCRIPTOR_WIDTH;

pub(crate) const MARKER: u8 = 0x02;

pub fn parse(bytes: &[u8]) -> Result<Table<'_>, Error> {
    parse_input(Cow::Borrowed(bytes))
}

pub(crate) fn parse_owned(bytes: Vec<u8>) -> Result<Table<'static>, Error> {
    parse_input(Cow::Owned(bytes))
}

fn parse_input(bytes: Cow<'_, [u8]>) -> Result<Table<'_>, Error> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Error::Limit("64 MiB input size"));
    }
    let header = bytes
        .get(..HEADER_WIDTH)
        .ok_or(Error::Header("truncated fixed header"))?;
    if header[0] != MARKER {
        return Err(Error::UnsupportedMarker(header[0]));
    }
    let count = usize::from(u16::from_le_bytes([header[1], header[2]]));
    let date = UpdateDate([header[5], header[3], header[4]]);
    let width = usize::from(u16::from_le_bytes([header[6], header[7]]));
    let descriptors = bytes
        .get(HEADER_WIDTH..DATA_START)
        .ok_or(Error::Header("truncated dBASE II field region"))?;
    let (descriptors, _) = descriptors.as_chunks::<DESCRIPTOR_WIDTH>();
    let descriptors = descriptors
        .iter()
        .take_while(|d| !matches!(d[0], 0x00 | 0x0D));
    let fields = read_fields(descriptors.map(|d| (&d[..11], d[11], d[12], d[15])))?;
    if fields.iter().any(|f| !supported(f.kind())) {
        return Err(Error::Header("dBASE II supports only C, N and L fields"));
    }
    if fields.is_empty() {
        return Err(Error::Header("expected at least one field descriptor"));
    }
    let rest = &bytes[HEADER_WIDTH + fields.len() * DESCRIPTOR_WIDTH..DATA_START];
    if rest.first() == Some(&0) && rest.iter().any(|&b| b != 0) {
        return Err(Error::Header("invalid dBASE II descriptor padding"));
    }

    Table::from_layout(bytes, MARKER, date, DATA_START, width, count, fields)
}

pub(crate) fn create(fields: &[FieldSpec]) -> Result<Table<'static>, String> {
    if !(1..=MAX_FIELDS).contains(&fields.len()) {
        return Err("Enter between 1 and 32 fields".into());
    }
    let mut bytes = vec![0; DATA_START];
    bytes[0] = MARKER;
    let mut record_width = 1u16;
    for (index, field) in fields.iter().enumerate() {
        if !supported(field.kind) {
            return Err("dBASE II supports only C, N and L fields".into());
        }
        let name = field.disk_name(index)?;
        let offset = HEADER_WIDTH + index * DESCRIPTOR_WIDTH;
        let descriptor = &mut bytes[offset..offset + DESCRIPTOR_WIDTH];
        descriptor[..name.len()].copy_from_slice(name.as_bytes());
        descriptor[11] = field.kind.marker() as u8;
        descriptor[12] = field.width;
        descriptor[13..15].copy_from_slice(&record_width.to_le_bytes());
        descriptor[15] = field.decimals;
        record_width += u16::from(field.width);
    }
    bytes[6..8].copy_from_slice(&record_width.to_le_bytes());
    if fields.len() < MAX_FIELDS {
        bytes[HEADER_WIDTH + fields.len() * DESCRIPTOR_WIDTH] = 0x0D;
    }
    finish(bytes, 0, super::dbase3::writer::today())
}

pub(super) fn finish(
    mut bytes: Vec<u8>,
    count: usize,
    [year, month, day]: [u8; 3],
) -> Result<Table<'static>, String> {
    let count = u16::try_from(count).map_err(|_| "dBASE II supports at most 65535 records")?;
    bytes[1..3].copy_from_slice(&count.to_le_bytes());
    bytes[3..6].copy_from_slice(&[month, day, year % 100]);
    bytes.push(0x1A);
    parse_owned(bytes).map_err(|error| error.to_string())
}

fn supported(kind: FieldType) -> bool {
    matches!(
        kind,
        FieldType::Character | FieldType::Numeric | FieldType::Logical
    )
}

#[cfg(test)]
mod tests {
    use super::super::dbase3::writer::Edit;
    use super::*;

    #[test]
    fn reads_zero_padding_and_month_day_year_in_an_independent_fixture() {
        let mut bytes = vec![0; 520];
        bytes[..8].copy_from_slice(&[0x02, 1, 0, 12, 31, 85, 4, 0]);
        bytes[8..24].copy_from_slice(b"FIELD\0\0\0\0\0\0C\x03\x01\0\0");
        bytes.extend_from_slice(b"*DOS\x1a");

        let table = parse(&bytes).unwrap();
        assert_eq!(table.update_date(), UpdateDate([85, 12, 31]));
        let record = table.record(1).unwrap();
        assert!(record.deleted());
        assert_eq!(record.values().next(), Some(b"DOS".as_slice()));

        bytes[520] = b'!';
        assert!(matches!(parse(&bytes), Err(Error::DeletionFlag { .. })));
        assert!(matches!(parse(&bytes[..519]), Err(Error::Header(_))));
        bytes[9 + DESCRIPTOR_WIDTH] = 1;
        assert!(matches!(parse(&bytes), Err(Error::Header(_))));
    }

    #[test]
    fn full_descriptor_region_leaves_the_first_record_at_byte_520() {
        let mut fields: Vec<_> = (0..32)
            .map(|i| FieldSpec {
                name: format!("FIELD{i}"),
                kind: FieldType::Logical,
                width: 1,
                decimals: 0,
            })
            .collect();
        let table = create(&fields).unwrap();
        assert_eq!(table.fields().len(), 32);
        assert_eq!(table.bytes()[504..515], *b"FIELD31\0\0\0\0");
        let mut edit = Edit::new(&table);
        edit.append().unwrap();
        let updated = edit.finish().unwrap();
        assert_eq!(
            updated.bytes()[520..],
            *b"                                 \x1a"
        );

        fields[0].kind = FieldType::Date;
        assert!(create(&fields).is_err());
    }
}

//! Bounded reader for the non-memo, fixed-width DOS dBASE III DBF profile.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use xbase_core::records::RecordArea;

pub(crate) mod writer;

const HEADER_WIDTH: usize = 32;
const DESCRIPTOR_WIDTH: usize = 32;
const MAX_FIELDS: usize = 128;

/// Maximum DBF input and output size.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Limit(&'static str),
    UnsupportedMarker(u8),
    Header(&'static str),
    Field { index: usize, reason: &'static str },
    Records(&'static str),
    DeletionFlag { record: usize, flag: u8 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Limit(reason) => write!(f, "DBF limit exceeded: {reason}"),
            Self::UnsupportedMarker(marker) => write!(f, "unsupported DBF marker 0x{marker:02X}"),
            Self::Header(reason) => write!(f, "invalid DBF header: {reason}"),
            Self::Field { index, reason } => write!(f, "invalid DBF field {index}: {reason}"),
            Self::Records(reason) => write!(f, "invalid DBF record area: {reason}"),
            Self::DeletionFlag { record, flag } => {
                write!(
                    f,
                    "invalid deletion flag 0x{flag:02X} in physical record {record}"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    Character,
    Numeric,
    Logical,
    Date,
}

impl FieldType {
    pub const fn marker(self) -> char {
        match self {
            Self::Character => 'C',
            Self::Numeric => 'N',
            Self::Logical => 'L',
            Self::Date => 'D',
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Field {
    name: String,
    kind: FieldType,
    span: Range<usize>,
    decimals: u8,
}

impl Field {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> FieldType {
        self.kind
    }

    pub fn width(&self) -> usize {
        self.span.len()
    }

    pub fn decimals(&self) -> u8 {
        self.decimals
    }
}

/// The three raw update-date bytes from the header, in year/month/day order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateDate(pub [u8; 3]);

pub struct Table<'a> {
    update_date: UpdateDate,
    record_width: usize,
    record_count: usize,
    fields: Vec<Field>,
    bytes: Cow<'a, [u8]>,
    record_range: Range<usize>,
}

impl<'a> Table<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::parse_input(Cow::Borrowed(bytes))
    }

    fn parse_input(bytes: Cow<'a, [u8]>) -> Result<Self, Error> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Limit("64 MiB input size"));
        }

        let header = bytes
            .get(..HEADER_WIDTH)
            .ok_or(Error::Header("truncated fixed header"))?;
        if header[0] != 0x03 {
            return Err(Error::UnsupportedMarker(header[0]));
        }

        let update_date = UpdateDate([header[1], header[2], header[3]]);
        let record_count = usize::try_from(u32::from_le_bytes([
            header[4], header[5], header[6], header[7],
        ]))
        .map_err(|_| Error::Limit("record count"))?;
        let header_width = usize::from(u16::from_le_bytes([header[8], header[9]]));
        let record_width = usize::from(u16::from_le_bytes([header[10], header[11]]));
        let descriptors = bytes
            .get(..header_width)
            .and_then(|header| header.strip_suffix(&[0x0D]))
            .and_then(|header| header.get(HEADER_WIDTH..))
            .ok_or(Error::Header("invalid descriptor bounds or terminator"))?;
        let (descriptors, remainder) = descriptors.as_chunks::<DESCRIPTOR_WIDTH>();
        if descriptors.is_empty() || !remainder.is_empty() {
            return Err(Error::Header("expected whole field descriptors"));
        }
        if descriptors.len() > MAX_FIELDS {
            return Err(Error::Limit("128 fields"));
        }

        let mut fields = Vec::with_capacity(descriptors.len());
        let mut width = 1;
        for (index, descriptor) in descriptors.iter().enumerate() {
            let field = parse_field(index + 1, descriptor, width)?;
            width = field.span.end;
            if fields
                .iter()
                .any(|other: &Field| other.name.eq_ignore_ascii_case(&field.name))
            {
                return Err(Error::Field {
                    index: index + 1,
                    reason: "duplicate field name",
                });
            }
            fields.push(field);
        }
        if width != record_width {
            return Err(Error::Header("record width differs from field widths"));
        }

        let payload_width = record_width
            .checked_mul(record_count)
            .ok_or(Error::Records("declared dimensions overflow"))?;
        let record_end = header_width
            .checked_add(payload_width)
            .filter(|end| *end <= bytes.len())
            .ok_or(Error::Records("declared records extend beyond input"))?;
        if !matches!(&bytes[record_end..], [] | [0x1A]) {
            return Err(Error::Records(
                "unexpected bytes after the declared records",
            ));
        }
        let area = RecordArea::new(&bytes[header_width..record_end], record_width, record_count)
            .map_err(|_| Error::Records("declared dimensions do not match the record area"))?;
        for (index, bytes) in area.iter().enumerate() {
            if !matches!(bytes[0], b' ' | b'*') {
                return Err(Error::DeletionFlag {
                    record: index + 1,
                    flag: bytes[0],
                });
            }
        }

        Ok(Self {
            update_date,
            record_width,
            record_count,
            fields,
            bytes,
            record_range: header_width..record_end,
        })
    }

    pub fn update_date(&self) -> UpdateDate {
        self.update_date
    }

    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    pub fn record_width(&self) -> usize {
        self.record_width
    }

    pub fn record_count(&self) -> usize {
        self.record_count
    }

    pub fn records(&self) -> impl ExactSizeIterator<Item = Record<'_>> + DoubleEndedIterator + '_ {
        let area = RecordArea::new(
            &self.bytes[self.record_range.clone()],
            self.record_width,
            self.record_count,
        )
        .expect("validated record dimensions");
        area.iter().enumerate().map(|(index, bytes)| Record {
            bytes,
            fields: &self.fields,
            number: index + 1,
        })
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Look up a record by one-based physical number, including deleted rows.
    pub fn record(&self, number: usize) -> Option<Record<'_>> {
        let index = number.checked_sub(1)?;
        if index >= self.record_count {
            return None;
        }
        let start = self.record_range.start + index * self.record_width;
        Some(Record {
            bytes: &self.bytes[start..start + self.record_width],
            fields: &self.fields,
            number,
        })
    }
}

impl Table<'static> {
    pub(crate) fn parse_owned(bytes: Vec<u8>) -> Result<Self, Error> {
        Self::parse_input(Cow::Owned(bytes))
    }
}

pub struct Record<'a> {
    bytes: &'a [u8],
    fields: &'a [Field],
    number: usize,
}

impl Record<'_> {
    pub fn number(&self) -> usize {
        self.number
    }

    pub fn deleted(&self) -> bool {
        self.bytes[0] == b'*'
    }

    /// Iterate original field bytes, including spaces, in descriptor order.
    pub fn values(&self) -> impl ExactSizeIterator<Item = &[u8]> {
        self.fields
            .iter()
            .map(|field| &self.bytes[field.span.clone()])
    }
}

fn parse_field(
    index: usize,
    descriptor: &[u8; DESCRIPTOR_WIDTH],
    start: usize,
) -> Result<Field, Error> {
    let invalid = |reason| Error::Field { index, reason };
    let end = descriptor[..11]
        .iter()
        .position(|&byte| byte == 0)
        .filter(|&end| end > 0)
        .ok_or_else(|| invalid("field name needs a terminator"))?;
    let name = &descriptor[..end];
    if !name
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        return Err(invalid("unsupported field name"));
    }

    let width = usize::from(descriptor[16]);
    let decimals = descriptor[17];
    let kind = match descriptor[11] {
        b'C' if (1..=254).contains(&width) && decimals == 0 => FieldType::Character,
        b'N' if (1..=20).contains(&width)
            && (decimals == 0 || usize::from(decimals) + 2 <= width) =>
        {
            FieldType::Numeric
        }
        b'L' if width == 1 && decimals == 0 => FieldType::Logical,
        b'D' if width == 8 && decimals == 0 => FieldType::Date,
        b'C' | b'N' | b'L' | b'D' => return Err(invalid("unsupported width or precision")),
        _ => return Err(invalid("unsupported field type")),
    };

    Ok(Field {
        name: std::str::from_utf8(name)
            .expect("validated ASCII field name")
            .to_owned(),
        kind,
        span: start..start + width,
        decimals,
    })
}

//! Bounded reader for the fixed-width DOS dBASE III DBF profiles.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use xbase_core::records::RecordArea;

use super::dbt::MemoFile;

pub(crate) mod writer;

const HEADER_WIDTH: usize = 32;
const DESCRIPTOR_WIDTH: usize = 32;
pub(crate) const MAX_FIELDS: usize = 128;

/// Maximum DBF input and output size.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Limit(&'static str),
    UnsupportedMarker(u8),
    Header(&'static str),
    Field { index: usize, reason: &'static str },
    Records(&'static str),
    Memo(&'static str),
    DeletionFlag { record: usize, flag: u8 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Limit(reason) => write!(f, "DBF limit exceeded: {reason}"),
            Self::UnsupportedMarker(marker) => write!(f, "unsupported DBF marker 0x{marker:02X}"),
            Self::Header(reason) => write!(f, "invalid DBF header: {reason}"),
            Self::Field { index, reason } => write!(f, "invalid DBF field {index}: {reason}"),
            Self::Memo(reason) => write!(f, "invalid DBT memo data: {reason}"),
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
    Memo,
}

impl FieldType {
    pub const fn marker(self) -> char {
        match self {
            Self::Character => 'C',
            Self::Numeric => 'N',
            Self::Logical => 'L',
            Self::Date => 'D',
            Self::Memo => 'M',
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
    marker: u8,
    memos: Option<Arc<MemoFile>>,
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
        let marker = header[0];
        if !matches!(marker, 0x03 | 0x83) {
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

        let fields = read_fields(descriptors.iter().map(|descriptor| {
            (
                &descriptor[..11],
                descriptor[11],
                descriptor[16],
                descriptor[17],
            )
        }))?;
        let has_memos = fields.iter().any(|field| field.kind() == FieldType::Memo);
        if (marker == 0x83) != has_memos {
            return Err(Error::UnsupportedMarker(marker));
        }
        Self::from_layout(
            bytes,
            marker,
            update_date,
            header_width,
            record_width,
            record_count,
            fields,
        )
    }

    pub(super) fn from_layout(
        bytes: Cow<'a, [u8]>,
        marker: u8,
        update_date: UpdateDate,
        header_width: usize,
        record_width: usize,
        record_count: usize,
        fields: Vec<Field>,
    ) -> Result<Self, Error> {
        if fields
            .last()
            .is_none_or(|field| field.span.end != record_width)
        {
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
            marker,
            memos: None,
            update_date,
            record_width,
            record_count,
            fields,
            bytes,
            record_range: header_width..record_end,
        })
    }

    pub fn marker(&self) -> u8 {
        self.marker
    }

    /// Attach a dBASE III DBT sidecar and validate every physical record's memo pointers.
    pub fn with_memos(self, bytes: Vec<u8>) -> Result<Self, Error> {
        self.attach_memos(Some(Arc::new(MemoFile::parse(bytes)?)))
    }

    fn attach_memos(mut self, memos: Option<Arc<MemoFile>>) -> Result<Self, Error> {
        if let Some(file) = &memos {
            if self.marker != 0x83 {
                return Err(Error::Memo("table does not use a dBASE III DBT"));
            }
            let fields: Vec<_> = self
                .fields
                .iter()
                .filter(|f| f.kind == FieldType::Memo)
                .collect();
            for record in self.records() {
                for field in &fields {
                    file.content(&record.bytes[field.span.clone()])?;
                }
            }
        }
        self.memos = memos;
        Ok(self)
    }

    pub(crate) fn memo_bytes(&self) -> Option<&[u8]> {
        self.memos.as_deref().map(MemoFile::bytes)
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
            memos: self.memos.as_deref(),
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
            memos: self.memos.as_deref(),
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
    memos: Option<&'a MemoFile>,
    number: usize,
}

impl Record<'_> {
    pub fn number(&self) -> usize {
        self.number
    }

    pub fn deleted(&self) -> bool {
        self.bytes[0] == b'*'
    }

    /// Read the memo text at a zero-based field index when a DBT is attached.
    pub fn memo(&self, index: usize) -> Option<&[u8]> {
        let field = self.fields.get(index)?;
        if field.kind != FieldType::Memo {
            return None;
        }
        self.memos?.content(&self.bytes[field.span.clone()]).ok()
    }

    /// Iterate original field bytes, including spaces, in descriptor order.
    pub fn values(&self) -> impl ExactSizeIterator<Item = &[u8]> {
        self.fields
            .iter()
            .map(|field| &self.bytes[field.span.clone()])
    }
}

pub(super) fn read_fields<'a>(
    descriptors: impl Iterator<Item = (&'a [u8], u8, u8, u8)>,
) -> Result<Vec<Field>, Error> {
    let mut fields = Vec::new();
    let mut start = 1;
    for (index, (name, marker, width, decimals)) in descriptors.enumerate() {
        let field = parse_field(index + 1, name, marker, usize::from(width), decimals, start)?;
        start = field.span.end;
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
    Ok(fields)
}

fn parse_field(
    index: usize,
    raw_name: &[u8],
    marker: u8,
    width: usize,
    decimals: u8,
    start: usize,
) -> Result<Field, Error> {
    let invalid = |reason| Error::Field { index, reason };
    let end = raw_name
        .iter()
        .position(|&byte| byte == 0)
        .filter(|&end| end > 0)
        .ok_or_else(|| invalid("field name needs a terminator"))?;
    let name = &raw_name[..end];
    if !name
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        return Err(invalid("unsupported field name"));
    }

    let kind = match marker {
        b'C' if (1..=254).contains(&width) && decimals == 0 => FieldType::Character,
        b'N' if (1..=20).contains(&width)
            && (decimals == 0 || usize::from(decimals) + 2 <= width) =>
        {
            FieldType::Numeric
        }
        b'L' if width == 1 && decimals == 0 => FieldType::Logical,
        b'D' if width == 8 && decimals == 0 => FieldType::Date,
        b'M' if width == 10 && decimals == 0 => FieldType::Memo,
        b'C' | b'N' | b'L' | b'D' | b'M' => return Err(invalid("unsupported width or precision")),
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

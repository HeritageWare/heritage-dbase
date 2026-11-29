//! The 512-byte dBASE NDX header, branch pages and leaf pages.

use std::cmp::Ordering;

use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Record, Table, writer};
use crate::runtime::dbase3::Cursor;

use super::expression::{Binary, Context, Expression, Value};
use super::functions::Function;

const PAGE_SIZE: usize = 512;
const EXPRESSION_START: usize = 24;
const INVALID: &str = "Invalid or stale NDX index";
const TYPE: &str = "Index key must be a character or numeric value";

struct Layout {
    width: usize,
    numeric: bool,
    stride: usize,
    capacity: usize,
}

impl Layout {
    fn new(width: usize, numeric: bool) -> Result<Self, &'static str> {
        if !(1..=254).contains(&width) || (numeric && width != 8) {
            return Err("Invalid NDX key width");
        }
        let stride = 8 + width.next_multiple_of(4);
        let capacity = (PAGE_SIZE - 8) / stride;
        Ok(Self {
            width,
            numeric,
            stride,
            capacity,
        })
    }

    fn offset(&self, entry: usize) -> usize {
        4 + entry * self.stride
    }

    fn key(&self, value: Value, pad: bool) -> Result<Key, &'static str> {
        let value = match value {
            Value::Date(date) => Value::Text(date.disk()),
            value => value,
        };
        match value {
            Value::Number(number) if self.numeric => Ok(Key::Number(number)),
            Value::Text(text) if !self.numeric => {
                let mut bytes = writer::encode(text.trim_end_matches(' '))?;
                if pad {
                    if bytes.len() > self.width {
                        return Err("Value exceeds NDX key width");
                    }
                    bytes.resize(self.width, b' ');
                }
                Ok(Key::Text(bytes))
            }
            _ => Err(TYPE),
        }
    }

    fn check_size(&self, count: usize) -> Result<(), &'static str> {
        let leaves = count.div_ceil(self.capacity).max(1);
        let mut level = leaves;
        let mut pages = 1 + leaves;
        while level > 1 {
            level = level.div_ceil(self.capacity + 1);
            pages += level;
        }
        if pages > MAX_FILE_BYTES / PAGE_SIZE {
            return Err("NDX limit exceeded: 64 MiB");
        }
        Ok(())
    }
}

enum Key {
    Text(Vec<u8>),
    Number(f64),
}

impl Key {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(left), Self::Text(right)) => left.cmp(right),
            (Self::Number(left), Self::Number(right)) => {
                left.partial_cmp(right).expect("finite NDX key")
            }
            _ => unreachable!("single NDX key type"),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(left), Self::Text(right)) => left.starts_with(right),
            _ => self.cmp(other) == Ordering::Equal,
        }
    }

    fn write(&self, destination: &mut [u8]) {
        match self {
            Self::Text(bytes) => destination.copy_from_slice(bytes),
            Self::Number(value) => destination.copy_from_slice(&value.to_le_bytes()),
        }
    }
}

struct Entry {
    key: Key,
    record: usize,
}

pub(super) struct Index {
    source: String,
    entries: Vec<Entry>,
    layout: Layout,
    pub bytes: Vec<u8>,
}

impl Index {
    pub fn build(table: &Table<'_>, source: &str) -> Result<Self, &'static str> {
        let expression = Expression::parse(source, table.fields())?;
        let kind = key_width(&expression, table.fields())?;
        let layout = Layout::new(kind.unwrap_or(8), kind.is_none())?;
        Self::build_with(table, source, &expression, layout)
    }

    pub fn rebuild(&self, table: &Table<'_>) -> Result<Self, &'static str> {
        let expression = Expression::parse(&self.source, table.fields())?;
        let layout = Layout::new(self.layout.width, self.layout.numeric)?;
        Self::build_with(table, &self.source, &expression, layout)
    }

    fn build_with(
        table: &Table<'_>,
        source: &str,
        expression: &Expression,
        layout: Layout,
    ) -> Result<Self, &'static str> {
        let source_bytes = writer::encode(source)?;
        if source_bytes.len() >= PAGE_SIZE - EXPRESSION_START {
            return Err("Index expression is too long");
        }
        layout.check_size(table.record_count())?;
        let mut entries = table
            .records()
            .map(|record| {
                Ok(Entry {
                    key: record_key(&layout, expression, &record, table.record_count())?,
                    record: record.number(),
                })
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        entries.sort_unstable_by(|left, right| {
            left.key
                .cmp(&right.key)
                .then(left.record.cmp(&right.record))
        });
        let bytes = write_pages(&entries, &layout, &source_bytes);
        Ok(Self {
            source: source.to_owned(),
            entries,
            layout,
            bytes,
        })
    }

    pub fn read(table: &Table<'_>, bytes: Vec<u8>) -> Result<Self, &'static str> {
        let pages = bytes.len() / PAGE_SIZE;
        if pages < 2
            || !bytes.len().is_multiple_of(PAGE_SIZE)
            || read_u32(&bytes, 4) != pages
            || bytes[23] != 0
        {
            return Err(INVALID);
        }
        let width = usize::from(u16::from_le_bytes([bytes[12], bytes[13]]));
        let numeric = match [bytes[16], bytes[17]] {
            [0, 0] => false,
            [1, 0] => true,
            _ => return Err(INVALID),
        };
        let layout = Layout::new(width, numeric)?;
        if read_u32(&bytes, 18) != layout.stride
            || usize::from(u16::from_le_bytes([bytes[14], bytes[15]])) != layout.capacity
        {
            return Err(INVALID);
        }
        let expression_bytes = &bytes[EXPRESSION_START..PAGE_SIZE];
        let end = expression_bytes
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(INVALID)?;
        let source = super::expression::decode_field(&expression_bytes[..end]);
        let expression = Expression::parse(&source, table.fields())?;
        let entries = read_entries(table, &expression, &bytes, &layout)?;
        Ok(Self {
            source,
            entries,
            layout,
            bytes,
        })
    }

    pub fn order(&self) -> Vec<usize> {
        self.entries.iter().map(|entry| entry.record).collect()
    }

    pub fn is_numeric(&self) -> bool {
        self.layout.numeric
    }

    pub fn seek(
        &self,
        value: Value,
        visible: impl Fn(usize) -> bool,
    ) -> Result<Option<usize>, &'static str> {
        let search = self.layout.key(value, false)?;
        let start = self
            .entries
            .partition_point(|entry| entry.key.cmp(&search).is_lt());
        Ok(self.entries[start..]
            .iter()
            .take_while(|entry| entry.key.matches(&search))
            .map(|entry| entry.record)
            .find(|&number| visible(number)))
    }
}

// A numeric key has a fixed eight-byte representation. Text length comes from the
// expression and table descriptors, even when the table has no records.
fn key_width(expression: &Expression, fields: &[Field]) -> Result<Option<usize>, &'static str> {
    match expression {
        Expression::Text(text) => Ok(Some(text.chars().count().max(1))),
        Expression::Field(index, FieldType::Character | FieldType::Date) => {
            Ok(Some(fields[*index].width()))
        }
        Expression::Field(_, FieldType::Numeric)
        | Expression::Number(_)
        | Expression::Function(Function::Recno | Function::RecCount, _) => Ok(None),
        Expression::Signed { operand, .. } if key_width(operand, fields)?.is_none() => Ok(None),
        Expression::Binary(
            operator @ (Binary::Add | Binary::Subtract | Binary::Multiply | Binary::Divide),
            left,
            right,
        ) => match (key_width(left, fields)?, key_width(right, fields)?) {
            (None, None) => Ok(None),
            (Some(left), Some(right)) if matches!(operator, Binary::Add) => Ok(Some(left + right)),
            _ => Err(TYPE),
        },
        Expression::Function(
            Function::Trim | Function::Ltrim | Function::Rtrim | Function::Upper | Function::Lower,
            arguments,
        ) => key_width(&arguments[0], fields)?.map(Some).ok_or(TYPE),
        _ => Err(TYPE),
    }
}

fn record_key(
    layout: &Layout,
    expression: &Expression,
    record: &Record<'_>,
    count: usize,
) -> Result<Key, &'static str> {
    layout.key(
        expression.evaluate(&Context {
            record: Some(record),
            cursor: Some(Cursor {
                recno: record.number(),
                eof: false,
                bof: false,
                deleted: record.deleted(),
            }),
            count,
            found: false,
            work: None,
            type_depth: 0,
        })?,
        true,
    )
}

fn read_entries(
    table: &Table<'_>,
    expression: &Expression,
    bytes: &[u8],
    layout: &Layout,
) -> Result<Vec<Entry>, &'static str> {
    let mut pending = vec![read_u32(bytes, 0)];
    let mut visited = vec![false; bytes.len() / PAGE_SIZE];
    let mut records = vec![false; table.record_count()];
    let mut entries: Vec<Entry> = Vec::new();
    while let Some(number) = pending.pop() {
        if number == 0 || *visited.get(number).ok_or(INVALID)? {
            return Err(INVALID);
        }
        visited[number] = true;
        let page = &bytes[number * PAGE_SIZE..][..PAGE_SIZE];
        let count = read_u32(page, 0);
        if count > layout.capacity {
            return Err(INVALID);
        }
        let right = read_u32(page, layout.offset(count));
        if read_u32(page, 4) != 0 {
            pending.push(right);
            for slot in (0..count).rev() {
                let offset = layout.offset(slot);
                if read_u32(page, offset + 4) != 0 {
                    return Err(INVALID);
                }
                pending.push(read_u32(page, offset));
            }
        } else {
            if right != 0 {
                return Err(INVALID);
            }
            for slot in 0..count {
                let offset = layout.offset(slot);
                let number = read_u32(page, offset + 4);
                if number == 0
                    || read_u32(page, offset) != 0
                    || *records.get(number - 1).ok_or(INVALID)?
                {
                    return Err(INVALID);
                }
                records[number - 1] = true;
                let data = &page[offset + 8..][..layout.width];
                let key = if layout.numeric {
                    let value = f64::from_le_bytes(data.try_into().expect("numeric key width"));
                    if !value.is_finite() {
                        return Err(INVALID);
                    }
                    Key::Number(value)
                } else {
                    Key::Text(data.to_vec())
                };
                let record = table.record(number).ok_or(INVALID)?;
                let expected = record_key(layout, expression, &record, table.record_count())?;
                if key.cmp(&expected) != Ordering::Equal
                    || entries
                        .last()
                        .is_some_and(|prior| prior.key.cmp(&key).is_gt())
                {
                    return Err(INVALID);
                }
                entries.push(Entry {
                    key,
                    record: number,
                });
            }
        }
    }
    if entries.len() != table.record_count() {
        return Err(INVALID);
    }
    Ok(entries)
}

fn write_pages(entries: &[Entry], layout: &Layout, source: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; PAGE_SIZE];
    let mut nodes = Vec::new();
    for chunk in entries.chunks(layout.capacity) {
        let (number, page) = add_page(&mut bytes);
        write_u32(page, 0, chunk.len());
        for (slot, entry) in chunk.iter().enumerate() {
            let offset = layout.offset(slot);
            write_u32(page, offset + 4, entry.record);
            entry.key.write(&mut page[offset + 8..][..layout.width]);
        }
        nodes.push((number, &chunk.last().expect("nonempty leaf").key));
    }
    let root = if nodes.is_empty() {
        add_page(&mut bytes).0
    } else {
        while nodes.len() > 1 {
            let mut parents = Vec::new();
            let fanout = layout.capacity + 1;
            let groups = nodes.len().div_ceil(fanout);
            let mut remaining = nodes.as_slice();
            for group in 0..groups {
                let len = remaining.len().div_ceil(groups - group);
                let (children, tail) = remaining.split_at(len);
                remaining = tail;
                let (number, page) = add_page(&mut bytes);
                write_u32(page, 0, children.len() - 1);
                for (slot, &(child, max_key)) in children.iter().enumerate() {
                    let offset = layout.offset(slot);
                    write_u32(page, offset, child);
                    if slot + 1 < children.len() {
                        max_key.write(&mut page[offset + 8..][..layout.width]);
                    }
                }
                parents.push((number, children.last().expect("nonempty branch").1));
            }
            nodes = parents;
        }
        nodes[0].0
    };
    let pages = bytes.len() / PAGE_SIZE;
    write_u32(&mut bytes, 0, root);
    write_u32(&mut bytes, 4, pages);
    bytes[12..14].copy_from_slice(&(layout.width as u16).to_le_bytes());
    bytes[14..16].copy_from_slice(&(layout.capacity as u16).to_le_bytes());
    bytes[16] = u8::from(layout.numeric);
    write_u32(&mut bytes, 18, layout.stride);
    bytes[EXPRESSION_START..][..source.len()].copy_from_slice(source);
    bytes
}

fn add_page(bytes: &mut Vec<u8>) -> (usize, &mut [u8]) {
    let start = bytes.len();
    bytes.resize(start + PAGE_SIZE, 0);
    (start / PAGE_SIZE, &mut bytes[start..])
}

fn read_u32(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..][..4].try_into().expect("four bytes")) as usize
}

fn write_u32(bytes: &mut [u8], offset: usize, value: usize) {
    bytes[offset..][..4].copy_from_slice(&(value as u32).to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbf::dbase3::writer::{Edit, FieldSpec};

    #[test]
    fn numeric_branch_pages_store_ieee_keys_and_physical_record_numbers() {
        let table = writer::create(&[FieldSpec {
            name: "KEY".into(),
            kind: FieldType::Numeric,
            width: 5,
            decimals: 0,
        }])
        .unwrap();
        let field = &table.fields()[0];
        let mut edits = Edit::new(&table);
        for value in (1..=130).rev() {
            let record = edits.append().unwrap();
            edits.field(
                record,
                field,
                &writer::format_field(field, &(value - 65).to_string()).unwrap(),
            );
        }
        let table = edits.finish().unwrap();
        let index = Index::build(&table, "KEY").unwrap();
        assert_eq!(index.bytes.len(), 7 * PAGE_SIZE);
        assert_eq!(&index.bytes[..8], &[6, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(
            &index.bytes[12..24],
            &[8, 0, 31, 0, 1, 0, 16, 0, 0, 0, 0, 0]
        );
        let leaf = &index.bytes[PAGE_SIZE..2 * PAGE_SIZE];
        assert_eq!(read_u32(leaf, 0), 31);
        assert_eq!(read_u32(leaf, 4), 0);
        assert_eq!(read_u32(leaf, 8), 130);
        assert_eq!(&leaf[12..20], &(-64.0f64).to_le_bytes());
        let branch = &index.bytes[6 * PAGE_SIZE..];
        assert_eq!(read_u32(branch, 0), 4);
        assert_eq!(read_u32(branch, 4), 1);
        assert_eq!(&branch[12..20], &(-34.0f64).to_le_bytes());
        assert_eq!(read_u32(branch, 68), 5);

        let bytes = index.bytes.clone();
        let read = Index::read(&table, bytes.clone()).unwrap();
        assert!(read.order().into_iter().eq((1..=130).rev()));
        assert_eq!(read.seek(Value::Number(0.0), |_| true), Ok(Some(66)));
        assert_eq!(read.seek(Value::Number(18.5), |_| true), Ok(None));
        assert_eq!(read.seek(Value::Number(18.0), |_| false), Ok(None));

        let mut cycle = bytes.clone();
        write_u32(&mut cycle, 6 * PAGE_SIZE + 4, 6);
        assert!(matches!(Index::read(&table, cycle), Err(INVALID)));
        let mut stale = bytes;
        stale[PAGE_SIZE + 12..PAGE_SIZE + 20].copy_from_slice(&0.0f64.to_le_bytes());
        assert!(matches!(Index::read(&table, stale), Err(INVALID)));
    }

    #[test]
    fn character_expression_width_is_known_on_an_empty_table() {
        let table = writer::create(&[FieldSpec {
            name: "KEY".into(),
            kind: FieldType::Character,
            width: 10,
            decimals: 0,
        }])
        .unwrap();
        let index = Index::build(&table, "UPPER(KEY) + 'X'").unwrap();
        assert_eq!(index.bytes[12], 11);
        assert!(index.order().is_empty());
        assert!(Index::read(&table, index.bytes).is_ok());
        assert!(matches!(Index::build(&table, "KEY + 1"), Err(TYPE)));
    }
}

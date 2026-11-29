//! Dot-prompt DBF and CP437 text transfers.

use std::cmp::Ordering;

use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Record, Table, writer};
use crate::read_input;

use super::command::{Scan, TransferFormat};
use super::expression::{Expression, decode_field, field_value};
use super::files::{self, StagedFile};
use super::write::{ensure_new, io_error, read_memos};
use super::{Session, matches_filter};

impl Session {
    pub(super) fn copy_to(
        &self,
        file: &str,
        fields: Option<Vec<&str>>,
        scan: Scan<'_>,
        format: TransferFormat,
    ) -> Result<(), String> {
        let table = self.area()?.table();
        let indexes = field_indexes(table, fields)?;
        let work = self.work();
        if format != TransferFormat::Dbf
            && indexes
                .iter()
                .all(|&index| table.fields()[index].kind() == FieldType::Memo)
        {
            return Err("No fields available for text transfer".into());
        }
        if format == TransferFormat::Dbf {
            let layout = output_layout(table, &indexes)?;
            let mut output = writer::Edit::new(&layout);
            work.scan(&scan, |record, _| {
                copy_record(&mut output, layout.fields(), record, &indexes, true)
            })?;
            self.publish_table(file, &output.finish()?)?;
        } else {
            let mut output = Vec::new();
            work.scan(&scan, |record, _| {
                write_text(&mut output, table, record, &indexes, format)
            })?;
            let path = files::with_extension(&self.directory, file, "txt").map_err(io_error)?;
            ensure_new(&path).map_err(io_error)?;
            StagedFile::new(&path, &output)
                .and_then(|staged| staged.create())
                .map_err(io_error)?;
        }
        Ok(())
    }

    pub(super) fn copy_structure(
        &self,
        file: &str,
        fields: Option<Vec<&str>>,
    ) -> Result<(), String> {
        let table = self.area()?.table();
        let indexes = field_indexes(table, fields)?;
        self.publish_table(file, &output_layout(table, &indexes)?)
    }

    pub(super) fn sort_to(
        &self,
        file: &str,
        name: &str,
        descending: bool,
        filter: Option<&str>,
    ) -> Result<(), String> {
        let table = self.area()?.table();
        let index = field_index(table, name)?;
        let kind = table.fields()[index].kind();
        if kind == FieldType::Memo {
            return Err("Cannot sort on a memo field".into());
        }
        let mut rows = Vec::new();
        self.work().scan(
            &Scan {
                filter,
                ..Scan::default()
            },
            |record, _| {
                let numeric = if kind == FieldType::Numeric {
                    field_value(kind, record, index)?.number()?
                } else {
                    0.0
                };
                rows.push((record.number(), numeric));
                Ok(())
            },
        )?;
        rows.sort_by(|&(left, left_numeric), &(right, right_numeric)| {
            let order = if kind == FieldType::Numeric {
                left_numeric
                    .partial_cmp(&right_numeric)
                    .expect("finite sort key")
            } else {
                let left = table.record(left).expect("sort record");
                let right = table.record(right).expect("sort record");
                sort_field(kind, &left, &right, index)
            };
            if descending { order.reverse() } else { order }
        });
        let indexes: Vec<_> = (0..table.fields().len()).collect();
        let mut output = writer::Edit::empty(table);
        for (number, _) in rows {
            let record = table.record(number).expect("sorted physical record");
            copy_record(&mut output, table.fields(), &record, &indexes, true)?;
        }
        self.publish_table(file, &output.finish()?)
    }

    fn publish_table(&self, file: &str, table: &Table<'_>) -> Result<(), String> {
        let path = files::named_path(&self.directory, file, "dbf").map_err(io_error)?;
        self.publish_database(&path, table)?;
        Ok(())
    }

    pub(super) fn append_from(
        &mut self,
        file: &str,
        filter: Option<&str>,
        format: TransferFormat,
    ) -> Result<(), String> {
        let table = self.area()?.table();
        let filter = filter
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let indexes: Vec<_> = (0..table.fields().len()).collect();
        let mut incoming = writer::Edit::empty(table);
        if format == TransferFormat::Dbf {
            let path = files::table_path(&self.directory, file)
                .and_then(|path| path.canonicalize())
                .map_err(io_error)?;
            let source = Table::parse_owned(read_input(&path, MAX_FILE_BYTES).map_err(io_error)?)
                .map_err(|error| error.to_string())?;
            let source = if source.marker() == 0x83 {
                read_memos(&path, source)?.1
            } else {
                source
            };
            import_dbf(&mut incoming, table, &source, self.hide_deleted)?;
        } else {
            let path = files::with_extension(&self.directory, file, "txt")
                .and_then(|path| files::resolve(&path))
                .map_err(io_error)?;
            let bytes = read_input(&path, MAX_FILE_BYTES).map_err(io_error)?;
            import_text(&mut incoming, table, &bytes, format)?;
        }
        let incoming = incoming.finish()?;
        let mut output = None;
        let mut destination = table.record_count();
        let original_count = destination;
        let work = self.work();
        for record in incoming.records() {
            if let Some(filter) = &filter {
                let mut context = work.scan_context(&record)?;
                context.cursor.as_mut().expect("append scan cursor").recno = destination + 1;
                context.count = destination + 1;
                if !matches_filter(Some(filter), &context)? {
                    continue;
                }
            }
            let edit = output.get_or_insert_with(|| writer::Edit::new(table));
            copy_record(edit, table.fields(), &record, &indexes, false)?;
            destination += 1;
        }
        if let Some(output) = output {
            self.commit(self.selected, output, Some(destination))?;
            self.sync_relation()?;
        }
        self.screen
            .line(&format!("{} records added", destination - original_count));
        Ok(())
    }
}

pub(super) fn field_index(table: &Table<'_>, name: &str) -> Result<usize, &'static str> {
    table
        .fields()
        .iter()
        .position(|field| field.name().eq_ignore_ascii_case(name))
        .ok_or("Variable not found")
}

pub(super) fn field_indexes(
    table: &Table<'_>,
    fields: Option<Vec<&str>>,
) -> Result<Vec<usize>, &'static str> {
    if let Some(fields) = fields {
        fields
            .into_iter()
            .map(|field| field_index(table, field))
            .collect()
    } else {
        Ok((0..table.fields().len()).collect())
    }
}

fn output_layout(table: &Table<'_>, indexes: &[usize]) -> Result<Table<'static>, String> {
    if indexes.iter().copied().eq(0..table.fields().len()) {
        return writer::Edit::empty(table).finish();
    }
    let fields = indexes
        .iter()
        .map(|&index| {
            let field = &table.fields()[index];
            writer::FieldSpec {
                name: field.name().into(),
                kind: field.kind(),
                width: field.width() as u8,
                decimals: field.decimals(),
            }
        })
        .collect::<Vec<_>>();
    writer::create(&fields)
}

fn copy_record(
    output: &mut writer::Edit,
    fields: &[Field],
    record: &Record<'_>,
    indexes: &[usize],
    preserve_deleted: bool,
) -> Result<(), &'static str> {
    let number = output.append()?;
    for (field, &index) in fields.iter().zip(indexes) {
        if field.kind() == FieldType::Memo {
            output.write_memo(number, field, record.memo(index).unwrap_or_default())?;
        } else {
            let bytes = record.values().nth(index).expect("copy field");
            output.field(number, field, bytes);
        }
    }
    if preserve_deleted && record.deleted() {
        output.mark(number, true);
    }
    Ok(())
}

fn sort_field(kind: FieldType, left: &Record<'_>, right: &Record<'_>, index: usize) -> Ordering {
    let left = left.values().nth(index).expect("sort field");
    let right = right.values().nth(index).expect("sort field");
    if kind == FieldType::Logical {
        let logical = |bytes: &[u8]| matches!(bytes.first(), Some(b'T' | b't' | b'Y' | b'y'));
        logical(left).cmp(&logical(right))
    } else {
        left.cmp(right)
    }
}

fn import_dbf(
    output: &mut writer::Edit,
    table: &Table<'_>,
    source: &Table<'_>,
    hide_deleted: bool,
) -> Result<(), String> {
    let mut fields = Vec::new();
    for field in table.fields() {
        if let Ok(index) = field_index(source, field.name()) {
            let from = &source.fields()[index];
            if from.kind() != field.kind() {
                return Err(format!("Field {}: Data type mismatch", field.name()));
            }
            fields.push((field, index, from));
        }
    }
    if fields.is_empty() {
        return Err("No matching fields in source table".into());
    }
    for record in source
        .records()
        .filter(|record| !hide_deleted || !record.deleted())
    {
        let number = output.append()?;
        for &(field, index, from) in &fields {
            if field.kind() == FieldType::Memo {
                output.write_memo(number, field, record.memo(index).unwrap_or_default())?;
                continue;
            }
            let bytes = record.values().nth(index).expect("matched source field");
            if field.width() == from.width() && field.decimals() == from.decimals() {
                output.field(number, field, bytes);
            } else {
                let bytes = if field.kind() == FieldType::Character {
                    bytes.trim_ascii_end()
                } else {
                    bytes
                };
                write_import_field(output, number, field, bytes)?;
            }
        }
    }
    Ok(())
}

fn write_import_field(
    output: &mut writer::Edit,
    number: usize,
    field: &Field,
    bytes: &[u8],
) -> Result<(), String> {
    let text = if field.kind() == FieldType::Character {
        if bytes.len() > field.width() {
            return Err(format!(
                "Record {number}, {}: Value does not fit field width",
                field.name()
            ));
        }
        let mut padded = vec![b' '; field.width()];
        padded[..bytes.len()].copy_from_slice(bytes);
        output.field(number, field, &padded);
        return Ok(());
    } else {
        decode_field(bytes)
    };
    output
        .write_field(number, field, &text)
        .map_err(|error| format!("Record {number}, {}: {error}", field.name()))
}

fn write_text(
    output: &mut Vec<u8>,
    table: &Table<'_>,
    record: &Record<'_>,
    indexes: &[usize],
    format: TransferFormat,
) -> Result<(), &'static str> {
    let mut first = true;
    for &index in indexes {
        let kind = table.fields()[index].kind();
        if kind == FieldType::Memo {
            continue;
        }
        let raw = record.values().nth(index).expect("transfer field");
        if raw.contains(&b'\r') || raw.contains(&b'\n') {
            return Err("Text transfer fields cannot contain line breaks");
        }
        match format {
            TransferFormat::Sdf => output.extend(raw),
            TransferFormat::Delimited { separator, quote } => {
                if !first {
                    output.push(separator);
                }
                first = false;
                let bytes = if kind == FieldType::Character {
                    raw.trim_ascii_end()
                } else {
                    raw.trim_ascii()
                };
                if kind == FieldType::Character
                    && let Some(quote) = quote
                {
                    output.push(quote);
                    for &byte in bytes {
                        if byte == quote {
                            output.push(quote);
                        }
                        output.push(byte);
                    }
                    output.push(quote);
                } else {
                    if bytes.contains(&separator) {
                        return Err("Field contains an unquoted delimiter");
                    }
                    output.extend(bytes);
                }
            }
            TransferFormat::Dbf => unreachable!("text transfer format"),
        }
        if output.len() > MAX_FILE_BYTES {
            return Err("Text file limit exceeded: 64 MiB");
        }
    }
    output.extend(b"\r\n");
    if output.len() > MAX_FILE_BYTES {
        return Err("Text file limit exceeded: 64 MiB");
    }
    Ok(())
}

fn import_text(
    output: &mut writer::Edit,
    table: &Table<'_>,
    bytes: &[u8],
    format: TransferFormat,
) -> Result<(), String> {
    let fields = table
        .fields()
        .iter()
        .filter(|field| field.kind() != FieldType::Memo)
        .collect::<Vec<_>>();
    if fields.is_empty() {
        return Err("No fields available for text transfer".into());
    }
    let bytes = bytes.strip_suffix(&[0x1a]).unwrap_or(bytes);
    let width = fields.iter().map(|field| field.width()).sum::<usize>();
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let number = output.append()?;
        match format {
            TransferFormat::Sdf => {
                if line.len() > width {
                    return Err(format!("Record {number}: SDF row exceeds field widths"));
                }
                let mut rest = line;
                for field in &fields {
                    let (value, tail) = rest.split_at(rest.len().min(field.width()));
                    write_import_field(output, number, field, value)?;
                    rest = tail;
                }
            }
            TransferFormat::Delimited { separator, quote } => {
                let mut values = Delimited {
                    rest: Some(line),
                    separator,
                    quote,
                };
                for field in &fields {
                    let bytes = values.next()?.unwrap_or_default();
                    write_import_field(output, number, field, &bytes)?;
                }
                if values.rest.is_some() {
                    return Err(format!("Record {number}: Too many delimited fields"));
                }
            }
            TransferFormat::Dbf => unreachable!("text transfer format"),
        }
    }
    Ok(())
}

struct Delimited<'a> {
    rest: Option<&'a [u8]>,
    separator: u8,
    quote: Option<u8>,
}

impl Delimited<'_> {
    fn next(&mut self) -> Result<Option<Vec<u8>>, &'static str> {
        let Some(row) = self.rest.take() else {
            return Ok(None);
        };
        if let Some(quote) = self.quote
            && let Some(mut rest) = row.strip_prefix(&[quote])
        {
            let mut value = Vec::new();
            loop {
                let end = rest
                    .iter()
                    .position(|&byte| byte == quote)
                    .ok_or("Unclosed delimited field")?;
                value.extend(&rest[..end]);
                rest = &rest[end + 1..];
                if let Some(tail) = rest.strip_prefix(&[quote]) {
                    value.push(quote);
                    rest = tail;
                } else {
                    if !rest.is_empty() {
                        self.rest = Some(
                            rest.strip_prefix(&[self.separator])
                                .ok_or("Invalid delimited field")?,
                        );
                    }
                    return Ok(Some(value));
                }
            }
        }
        let end = row
            .iter()
            .position(|&byte| byte == self.separator)
            .unwrap_or(row.len());
        if end < row.len() {
            self.rest = Some(&row[end + 1..]);
        }
        Ok(Some(row[..end].to_vec()))
    }
}

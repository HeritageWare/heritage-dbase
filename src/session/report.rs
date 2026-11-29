//! Report definitions, pagination and output for the dBASE III session.

use std::fs::File;

use heritage_dos_console::{
    Attr, COLS, CodePage, Color, KeyCode, KeyEvent, ROWS, ScreenBuffer, encode_char,
};

use crate::dbf::dbase3::{FieldType, MAX_FILE_BYTES};
use crate::read_input;

use super::command::ReportForm;
use super::expression::{Expression, Value};
use super::files::{self, StagedFile};
use super::fullscreen::{self, FullScreen, ReportEditor};
use super::write::{ensure_new, io_error, lock_file, lock_snapshot, output_path};
use super::{Session, WorkAreas, file_name, logical, matches_filter};

const SIGNATURE: &str = "HERITAGE REPORT 1";
const MAX_DEFINITION_BYTES: usize = 16 * 1024;
pub(super) const MAX_COLUMNS: usize = 27;
pub(super) const MAX_EXPRESSION_CHARS: usize = 256;
const PAGE_LINES: usize = ROWS - 1;
const GAP: &str = "  ";
const EJECT: u8 = 0x0c;
const NORMAL: Attr = Attr::new(Color::LightGray, Color::Black);
const FOOTER: Attr = Attr::new(Color::Black, Color::LightGray);

#[derive(Default)]
pub(super) struct Definition {
    pub title: String,
    pub columns: Vec<Column>,
}

pub(super) struct Column {
    pub heading: String,
    pub source: String,
    pub width: usize,
    pub total: bool,
}

impl Definition {
    fn read(bytes: &[u8]) -> Result<Self, &'static str> {
        // Keep control bytes intact for parsing and validation, and decode printable DOS text.
        let text: String = bytes
            .iter()
            .map(|&byte| {
                if byte < b' ' {
                    char::from(byte)
                } else {
                    heritage_dos_console::decode_byte(CodePage::Cp437, byte)
                }
            })
            .collect();
        let mut lines = text.lines();
        if lines.next() != Some(SIGNATURE) {
            return Err("Unsupported report definition format");
        }
        let title = lines.next().ok_or("Missing report title line")?.to_owned();
        let mut columns = Vec::new();
        for line in lines {
            let parts: Vec<_> = line.splitn(5, '\t').collect();
            let [heading, source, width, flag] = parts[..] else {
                return Err("Invalid report column");
            };
            let width = width.parse().map_err(|_| "Invalid report column width")?;
            let total = match flag {
                "Y" => true,
                "N" => false,
                _ => return Err("Invalid report total flag"),
            };
            columns.push(Column {
                heading: heading.to_owned(),
                source: source.to_owned(),
                width,
                total,
            });
            if columns.len() > MAX_COLUMNS {
                return Err("Too many report columns");
            }
        }
        let definition = Self { title, columns };
        definition.validate()?;
        Ok(definition)
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.columns.is_empty() {
            return Err("Define at least one report column");
        }
        if !valid_text(&self.title, COLS) {
            return Err("Invalid report title or unsupported character");
        }
        let mut width = (self.columns.len() - 1) * GAP.len();
        for column in &self.columns {
            if !(1..=COLS).contains(&column.width) {
                return Err("Report column width must be between 1 and 80");
            }
            if !valid_text(&column.heading, COLS)
                || !valid_text(&column.source, MAX_EXPRESSION_CHARS)
            {
                return Err("Invalid column heading or expression");
            }
            Expression::validate_syntax(&column.source)?;
            width += column.width;
        }
        if width > COLS {
            return Err("Report columns exceed the 80-column page");
        }
        Ok(())
    }

    fn bytes(&self) -> Result<Vec<u8>, &'static str> {
        self.validate()?;
        let mut output = format!("{SIGNATURE}\r\n").into_bytes();
        encode_line(&mut output, &self.title);
        for column in &self.columns {
            let flag = if column.total { 'Y' } else { 'N' };
            encode_line(
                &mut output,
                &format!(
                    "{}\t{}\t{}\t{flag}",
                    column.heading, column.source, column.width
                ),
            );
        }
        Ok(output)
    }
}

fn valid_text(text: &str, limit: usize) -> bool {
    text.chars().count() <= limit && text.chars().all(|ch| printable(ch).is_some())
}

fn printable(ch: char) -> Option<u8> {
    encode_char(CodePage::Cp437, ch).filter(|&byte| byte >= b' ')
}

fn encode_line(output: &mut Vec<u8>, text: &str) {
    output.extend(text.chars().map(|ch| match ch {
        '\t' => b'\t',
        ch => printable(ch).unwrap_or(b'?'),
    }));
    output.extend(b"\r\n");
}

impl Session {
    pub(super) fn edit_report(&mut self, name: &str, create: bool) -> Result<(), String> {
        let target = files::named_path(&self.directory, name, "frm").map_err(io_error)?;
        let (path, exists) = output_path(&target, "frm").map_err(io_error)?;
        if create && exists {
            return Err("File already exists".into());
        }
        let original = if create {
            None
        } else {
            Some(read_input(&path, MAX_DEFINITION_BYTES).map_err(io_error)?)
        };
        let definition = original
            .as_deref()
            .map(Definition::read)
            .transpose()?
            .unwrap_or_default();
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Report(
            ReportEditor::new(path, original, definition),
        )));
        Ok(())
    }

    pub(super) fn save_report(&self, editor: &ReportEditor) -> Result<(), String> {
        let bytes = editor.definition()?.bytes()?;
        let staged = StagedFile::new(&editor.path, &bytes).map_err(io_error)?;
        if let Some(original) = &editor.original {
            let _lock =
                lock_snapshot(&editor.path, original, MAX_DEFINITION_BYTES).map_err(io_error)?;
            staged.replace().map_err(io_error)
        } else {
            ensure_new(&editor.path).map_err(io_error)?;
            staged.create().map_err(io_error)
        }
    }

    pub(super) fn run_report(&mut self, form: ReportForm<'_>) -> Result<(), String> {
        let path = files::named_path(&self.directory, form.name, "frm")
            .and_then(|path| files::resolve(&path))
            .map_err(io_error)?;
        let bytes = read_input(&path, MAX_DEFINITION_BYTES).map_err(io_error)?;
        let definition = Definition::read(&bytes)?;
        let work = self.work();
        let area = self.area()?;
        let fields = area.table().fields();
        let filter = form
            .filter
            .map(|source| Expression::parse(source, fields))
            .transpose()?;
        let mut columns = definition
            .columns
            .iter()
            .map(|column| {
                let expression = Expression::parse(&column.source, fields)?;
                let decimals = decimal_places(&expression, work)?;
                Ok(ReportColumn {
                    definition: column,
                    expression,
                    decimals,
                    sum: 0.0,
                    sum_decimals: decimals.unwrap_or(0),
                })
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        let mut report = Pagination::new(&definition, form.heading.as_deref(), form.plain)?;
        for record in area.ordered_records() {
            if let Some(context) = work.visible_context(&record, false)?
                && matches_filter(filter.as_ref(), &context)?
            {
                let mut line = String::new();
                for column in &mut columns {
                    let value = column.expression.evaluate(&context)?;
                    let cell = column.detail(value)?;
                    push_cell(&mut line, &cell);
                }
                report.ensure_space(1)?;
                report.line(line.trim_end())?;
            }
        }
        if definition.columns.iter().any(|column| column.total) {
            report.ensure_space(2)?;
            report.line("Totals")?;
            let mut line = String::new();
            for column in &columns {
                let width = column.definition.width;
                let cell = if column.definition.total {
                    format_number(column.sum, Some(column.sum_decimals), width)
                } else {
                    " ".repeat(width)
                };
                push_cell(&mut line, &cell);
            }
            report.line(line.trim_end())?;
        }
        let mut bytes = report.bytes;
        if let Some(output) = form.output {
            if !form.plain && !form.noeject {
                bytes.push(EJECT);
            }
            let path = files::named_path(&self.directory, output, "txt").map_err(io_error)?;
            let (path, exists) = output_path(&path, "txt").map_err(io_error)?;
            let staged = StagedFile::new(&path, &bytes).map_err(io_error)?;
            if exists {
                let _lock = lock_file(&path, File::try_lock).map_err(io_error)?;
                staged.replace().map_err(io_error)?;
            } else {
                staged.create().map_err(io_error)?;
            }
            self.screen
                .line(&format!("Report written to {}", file_name(&path)));
        } else {
            self.print_output = Some(Output::new(bytes));
        }
        self.area_mut()?.move_to_eof();
        self.sync_relation()?;
        Ok(())
    }
}

struct ReportColumn<'a> {
    definition: &'a Column,
    expression: Expression,
    decimals: Option<usize>,
    sum: f64,
    sum_decimals: usize,
}

impl ReportColumn<'_> {
    fn detail(&mut self, value: Value) -> Result<String, &'static str> {
        let width = self.definition.width;
        if let Value::Number(number) = value {
            if self.definition.total {
                self.sum += number;
                if !self.sum.is_finite() {
                    return Err("Report total is out of range");
                }
                if self.decimals.is_none()
                    && let Some((_, fraction)) = number.to_string().split_once('.')
                {
                    self.sum_decimals = self.sum_decimals.max(fraction.len().min(width));
                }
            }
            Ok(format_number(number, self.decimals, width))
        } else if self.definition.total {
            Err("Report total requires a numeric expression")
        } else {
            Ok(match value {
                Value::Text(text) => format_text(&text, width),
                Value::Logical(value) => format_text(logical(value), width),
                Value::Date(value) => format_text(&value.disk(), width),
                Value::Number(_) => unreachable!("numeric report column"),
            })
        }
    }
}

fn decimal_places(
    expression: &Expression,
    work: WorkAreas<'_>,
) -> Result<Option<usize>, &'static str> {
    let field = match expression {
        Expression::Field(index, _) => &work
            .open()
            .expect("report has a table")
            .area
            .table()
            .fields()[*index],
        Expression::QualifiedField(alias, name) => work.qualified_field(alias, name)?.2,
        _ => return Ok(None),
    };
    Ok((field.kind() == FieldType::Numeric).then(|| usize::from(field.decimals())))
}

fn format_text(text: &str, width: usize) -> String {
    let text: String = text
        .chars()
        .take(width)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    format!("{text:<width$}")
}

fn format_number(number: f64, decimals: Option<usize>, width: usize) -> String {
    let value = if let Some(places) = decimals {
        format!("{number:.places$}")
    } else {
        number.to_string()
    };
    if value.len() > width {
        "*".repeat(width)
    } else {
        format!("{value:>width$}")
    }
}

fn push_cell(line: &mut String, cell: &str) {
    if !line.is_empty() {
        line.push_str(GAP);
    }
    line.push_str(cell);
}

struct Pagination<'a> {
    definition: &'a Definition,
    title: &'a str,
    bytes: Vec<u8>,
    page: usize,
    lines: usize,
    plain: bool,
}

impl<'a> Pagination<'a> {
    fn new(
        definition: &'a Definition,
        heading: Option<&'a str>,
        plain: bool,
    ) -> Result<Self, &'static str> {
        let mut report = Self {
            definition,
            title: heading.unwrap_or(&definition.title),
            bytes: Vec::new(),
            page: 0,
            lines: 0,
            plain,
        };
        report.start_page()?;
        Ok(report)
    }

    fn line(&mut self, text: &str) -> Result<(), &'static str> {
        if self.bytes.len() + text.chars().count() + 2 >= MAX_FILE_BYTES {
            return Err("Report output exceeds 64 MiB");
        }
        encode_line(&mut self.bytes, text);
        self.lines += 1;
        Ok(())
    }

    fn ensure_space(&mut self, lines: usize) -> Result<(), &'static str> {
        if !self.plain && self.lines + lines > PAGE_LINES {
            self.start_page()?;
        }
        Ok(())
    }

    fn start_page(&mut self) -> Result<(), &'static str> {
        if self.page != 0 {
            self.bytes.push(EJECT);
        }
        self.page += 1;
        self.lines = 0;
        if !self.plain {
            self.line(&format!("Page {}", self.page))?;
            if !self.title.is_empty() {
                self.line(format_text(self.title, COLS).trim_end())?;
            }
            self.line("")?;
        }
        let mut headings = String::new();
        let mut rules = String::new();
        for column in &self.definition.columns {
            push_cell(&mut headings, &format_text(&column.heading, column.width));
            push_cell(&mut rules, &"-".repeat(column.width));
        }
        self.line(headings.trim_end())?;
        self.line(&rules)
    }
}

pub(super) struct Output {
    pub buffer: ScreenBuffer,
    bytes: Vec<u8>,
    next: usize,
}

impl Output {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        let mut output = Self {
            buffer: ScreenBuffer::new(CodePage::Cp437),
            bytes,
            next: 0,
        };
        output.draw();
        output
    }

    pub(super) fn key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.ctrl || key.modifiers.alt {
            return false;
        }
        match key.code {
            KeyCode::Esc => true,
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::PageDown => {
                if self.next == self.bytes.len() {
                    return true;
                }
                self.draw();
                false
            }
            _ => false,
        }
    }

    fn draw(&mut self) {
        self.buffer.clear(NORMAL);
        self.buffer.set_cursor_visible(false);
        for row in 0..PAGE_LINES {
            if matches!(self.bytes.get(self.next), None | Some(&EJECT)) {
                break;
            }
            let start = self.next;
            let end = self.bytes[start..]
                .iter()
                .position(|&byte| byte == b'\n')
                .expect("report line terminator")
                + start;
            self.buffer
                .write_bytes(row, 0, &self.bytes[start..end - 1], NORMAL);
            self.next = end + 1;
        }
        if self.bytes.get(self.next) == Some(&EJECT) {
            self.next += 1;
        }
        let footer = if self.next == self.bytes.len() {
            "Enter or Space Return  Esc Close"
        } else {
            "Enter, Space or PgDn Next page  Esc Close"
        };
        self.set_footer(footer);
    }

    pub(super) fn set_footer(&mut self, footer: &str) {
        self.buffer
            .clear_region(PAGE_LINES, 0, PAGE_LINES, COLS - 1, FOOTER);
        self.buffer.write_str(PAGE_LINES, 0, footer, FOOTER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_round_trip_printable_cp437_and_reject_malformed_columns() {
        let original = b"HERITAGE REPORT 1\r\nCaf\x82 totals\r\nName\tCUSTOMERS->NAME\t8\tN\r\nPrice\tPRICE\t10\tY\r\n";
        assert_eq!(
            Definition::read(original).unwrap().bytes().unwrap(),
            original
        );
        for invalid in [
            "",
            "HERITAGE REPORT 1\r\nOnly a title\r\n",
            "HERITAGE REPORT 1\r\nTitle\r\nName\tNAME\t0\tN\r\n",
            "HERITAGE REPORT 1\r\nTitle\r\nName\tNAME\t80\tN\r\nPrice\t10\t1\tY\r\n",
            "HERITAGE REPORT 1\r\nTitle\r\nName\tNAME\t10\t\x0c\r\n",
            "HERITAGE REPORT 1\r\nTitle\r\nName\tCUSTOMERS->\t10\tN\r\n",
        ] {
            assert!(Definition::read(invalid.as_bytes()).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn numeric_totals_keep_fractional_precision_and_check_types() {
        let definition = Column {
            heading: "Price".into(),
            source: "PRICE / 2".into(),
            width: 6,
            total: true,
        };
        let mut column = ReportColumn {
            definition: &definition,
            expression: Expression::Number(0.0),
            decimals: None,
            sum: 0.0,
            sum_decimals: 0,
        };
        assert_eq!(column.detail(Value::Number(0.1)).as_deref(), Ok("   0.1"));
        assert_eq!(column.detail(Value::Number(0.2)).as_deref(), Ok("   0.2"));
        assert_eq!(
            format_number(column.sum, Some(column.sum_decimals), definition.width),
            "   0.3"
        );
        assert_eq!(format_number(100.0, Some(2), 3), "***");
        assert_eq!(
            column.detail(Value::Text("x".into())),
            Err("Report total requires a numeric expression")
        );
    }
}

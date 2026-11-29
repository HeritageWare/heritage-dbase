//! Full-screen structure, record and command-file editors.

mod label;
mod records;
mod report;

use std::path::PathBuf;

use heritage_dos_console::{
    Attr, BoxStyle, COLS, CodePage, Color, KeyCode, KeyEvent, ROWS, ScreenBuffer,
};

use crate::dbf::dbase3::{FieldType, writer::FieldSpec};
use crate::dbf::{dbase2, dbase3};
use crate::runtime::dbase3::WorkArea;

use super::Profile;
pub(super) use label::LabelEditor;
pub(super) use records::{RecordMode, Records};
pub(super) use report::ReportEditor;

const NORMAL: Attr = Attr::new(Color::LightGray, Color::Blue);
const TITLE: Attr = Attr::new(Color::White, Color::Blue);
const SELECTED: Attr = Attr::new(Color::Black, Color::LightGray);
const ERROR: Attr = Attr::new(Color::Yellow, Color::Blue);
const BODY: usize = 3;
const HEIGHT: usize = ROWS - BODY - 3;
const FOOTER: usize = ROWS - 1;
const MAX_MEMO_EDIT_CHARS: usize = 65_535;
pub(super) const MAX_PROGRAM_BYTES: usize = 1024 * 1024;

pub(super) enum Action {
    Stay,
    Save,
    SaveNext,
    Cancel,
}

pub(super) enum Editor {
    Create(Structure),
    Records(Records),
    Program(Program),
    Report(ReportEditor),
    Label(Box<LabelEditor>),
}

pub(super) struct FullScreen {
    pub editor: Editor,
    pub buffer: ScreenBuffer,
    pub error: Option<String>,
}

impl FullScreen {
    pub fn new(editor: Editor) -> Self {
        Self {
            editor,
            buffer: ScreenBuffer::new(CodePage::Cp437),
            error: None,
        }
    }

    pub fn draw(&mut self, area: Option<&WorkArea<'_, '_>>) {
        let frame = &mut self.buffer;
        frame.clear(NORMAL);
        frame.draw_box(0, 0, ROWS - 2, COLS - 1, BoxStyle::Single, NORMAL);
        let keys = match &self.editor {
            Editor::Create(editor) => {
                editor.draw(frame);
                "Enter/Tab Next  Up/Down Field  Ctrl+W Save  Esc Cancel"
            }
            Editor::Records(editor) => {
                let area = area.expect("record editor has a table");
                editor.draw(frame, area);
                editor.keys(area)
            }
            Editor::Program(editor) => {
                editor.draw(frame);
                "Arrows Move  Enter New line  Ctrl+W Save  Esc Cancel"
            }
            Editor::Report(editor) => {
                editor.draw(frame);
                "Enter/Tab Next  Up/Down Column  Ctrl+W Save  Esc Cancel"
            }
            Editor::Label(editor) => {
                editor.draw(frame);
                "Enter/Tab Next  Up/Down Field  Ctrl+W Save  Esc Cancel"
            }
        };
        if let Some(error) = &self.error {
            write(frame, ROWS - 3, 2, COLS - 4, error, ERROR);
        }
        write(frame, FOOTER, 0, COLS, keys, SELECTED);
    }

    pub fn key(&mut self, key: KeyEvent, area: Option<&WorkArea<'_, '_>>) -> Action {
        if key.modifiers.alt {
            return Action::Stay;
        }
        if key.modifiers.ctrl {
            if matches!(key.code, KeyCode::Char('w' | 'W')) {
                return Action::Save;
            }
            if let Editor::Records(editor) = &mut self.editor {
                let area = area.expect("record editor has a table");
                self.error = None;
                return editor.control_key(key.code, area);
            }
            return Action::Stay;
        }
        if key.code == KeyCode::Esc {
            return Action::Cancel;
        }
        self.error = None;
        match &mut self.editor {
            Editor::Create(editor) => return editor.key(key.code),
            Editor::Records(editor) => {
                return editor.key(key, area.expect("record editor has a table"));
            }
            Editor::Program(editor) => editor.key(key.code),
            Editor::Report(editor) => editor.key(key.code),
            Editor::Label(editor) => editor.key(key.code),
        }
        Action::Stay
    }
}

fn write(frame: &mut ScreenBuffer, row: usize, col: usize, width: usize, text: &str, attr: Attr) {
    let clipped: String = text.chars().take(width).collect();
    frame.write_str(row, col, &clipped, attr);
}

fn title(frame: &mut ScreenBuffer, label: &str, path: &std::path::Path) {
    let text = format!(" {label}  {} ", super::file_name(path));
    write(frame, 0, 2, COLS - 4, &text, TITLE);
}

#[derive(Default)]
struct Input {
    chars: Vec<char>,
    cursor: usize,
    dirty: bool,
}

impl Input {
    fn new(text: &str) -> Self {
        let chars: Vec<_> = text.chars().collect();
        Self {
            cursor: chars.len(),
            chars,
            dirty: false,
        }
    }

    fn text(&self) -> String {
        self.chars.iter().collect()
    }

    fn edit(&mut self, key: KeyCode, limit: usize) {
        match key {
            KeyCode::Char(ch) if !ch.is_control() && self.chars.len() < limit => {
                self.dirty = true;
                self.chars.insert(self.cursor, ch);
                self.cursor += 1;
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.dirty = true;
                self.chars.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.chars.len() => {
                self.dirty = true;
                self.chars.remove(self.cursor);
            }
            _ => {}
        }
    }

    fn memo_break(&mut self) {
        if self.chars.len() + 2 <= MAX_MEMO_EDIT_CHARS {
            self.chars.splice(self.cursor..self.cursor, ['\r', '\n']);
            self.cursor += 2;
            self.dirty = true;
        }
    }

    fn draw(&self, frame: &mut ScreenBuffer, row: usize, col: usize, width: usize, active: bool) {
        let start = if active {
            (self.cursor + 1).saturating_sub(width)
        } else {
            0
        };
        let value: String = self
            .chars
            .iter()
            .skip(start)
            .take(width)
            .map(|&ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        let attr = if active { SELECTED } else { NORMAL };
        write(frame, row, col, width, &format!("{value:<width$}"), attr);
        if active {
            frame.set_cursor(row, col + self.cursor - start);
        }
    }
}

pub(super) struct Structure {
    pub path: PathBuf,
    profile: Profile,
    rows: Vec<[Input; 4]>,
    row: usize,
    column: usize,
}

impl Structure {
    pub fn new(path: PathBuf, profile: Profile) -> Self {
        Self {
            path,
            profile,
            rows: vec![Default::default()],
            row: 0,
            column: 0,
        }
    }

    fn key(&mut self, key: KeyCode) -> Action {
        let max_fields = match self.profile {
            Profile::Dbase2 => dbase2::MAX_FIELDS,
            Profile::Dbase3 => dbase3::MAX_FIELDS,
        };
        match key {
            KeyCode::Enter | KeyCode::Tab
                if self.column == 0
                    && self.rows[self.row][0].chars.is_empty()
                    && self.row + 1 == self.rows.len() =>
            {
                return Action::Save;
            }
            KeyCode::Enter | KeyCode::Tab => {
                if self.column < 3 {
                    self.column += 1;
                } else if self.row + 1 < max_fields {
                    if self.row + 1 == self.rows.len() {
                        self.rows.push(Default::default());
                    }
                    self.row += 1;
                    self.column = 0;
                }
            }
            KeyCode::BackTab if self.column > 0 => self.column -= 1,
            KeyCode::BackTab if self.row > 0 => {
                self.row -= 1;
                self.column = 3;
            }
            KeyCode::Up => self.row = self.row.saturating_sub(1),
            KeyCode::Down if self.row + 1 < self.rows.len() => self.row += 1,
            _ => self.rows[self.row][self.column].edit(key, [10, 1, 3, 2][self.column]),
        }
        Action::Stay
    }

    pub fn fields(&self) -> Result<Vec<FieldSpec>, String> {
        let mut fields = Vec::new();
        for (index, [name, kind, width, decimals]) in self.rows.iter().enumerate() {
            let name = name.text();
            if name.trim().is_empty() && index + 1 == self.rows.len() {
                break;
            }
            let invalid = |message: &str| format!("Field {}: {message}", index + 1);
            let kind = match kind.text().to_ascii_uppercase().as_str() {
                "C" => FieldType::Character,
                "N" => FieldType::Numeric,
                "L" => FieldType::Logical,
                "D" if matches!(self.profile, Profile::Dbase3) => FieldType::Date,
                "M" if matches!(self.profile, Profile::Dbase3) => FieldType::Memo,
                _ => {
                    return Err(invalid(match self.profile {
                        Profile::Dbase2 => "Enter type C, N or L",
                        Profile::Dbase3 => "Enter type C, N, L, D or M",
                    }));
                }
            };
            let width = match (width.text().as_str(), kind) {
                ("", FieldType::Logical) => 1,
                ("", FieldType::Date) => 8,
                ("", FieldType::Memo) => 10,
                (value, _) => value.parse().map_err(|_| invalid("Enter a field width"))?,
            };
            let decimals = match decimals.text().as_str() {
                "" => 0,
                value => value.parse().map_err(|_| invalid("Enter decimal places"))?,
            };
            fields.push(FieldSpec {
                name,
                kind,
                width,
                decimals,
            });
        }
        Ok(fields)
    }

    fn draw(&self, frame: &mut ScreenBuffer) {
        title(frame, "CREATE", &self.path);
        let columns = [8, 24, 38, 52];
        let widths = [12, 7, 7, 7];
        for (column, label) in columns
            .into_iter()
            .zip(["Field Name", "Type", "Width", "Dec"])
        {
            write(frame, 2, column, COLS - column - 1, label, TITLE);
        }
        let top = (self.row + 1).saturating_sub(HEIGHT);
        for (screen_row, cells) in self.rows.iter().enumerate().skip(top).take(HEIGHT) {
            let row = BODY + screen_row - top;
            write(frame, row, 2, 4, &format!("{:>3}", screen_row + 1), NORMAL);
            for (column, cell) in cells.iter().enumerate() {
                cell.draw(
                    frame,
                    row,
                    columns[column],
                    widths[column],
                    self.row == screen_row && self.column == column,
                );
            }
        }
    }
}

pub(super) struct Program {
    pub path: PathBuf,
    pub original: Option<Vec<u8>>,
    lines: Vec<Vec<char>>,
    row: usize,
    column: usize,
    size: usize,
}

impl Program {
    pub fn new(path: PathBuf, original: Option<Vec<u8>>) -> Self {
        let text = original.as_deref().map(program_text).unwrap_or_default();
        let lines: Vec<Vec<char>> = text
            .split('\n')
            .map(|line| line.chars().collect())
            .collect();
        let size = lines.iter().map(Vec::len).sum::<usize>() + (lines.len() - 1) * 2;
        Self {
            path,
            original,
            lines,
            row: 0,
            column: 0,
            size,
        }
    }

    pub fn bytes(&self) -> Result<Vec<u8>, &'static str> {
        let mut bytes = Vec::with_capacity(self.size);
        for (index, line) in self.lines.iter().enumerate() {
            if index != 0 {
                bytes.extend_from_slice(b"\r\n");
            }
            for &ch in line {
                bytes.push(if ch == '\t' {
                    b'\t'
                } else {
                    heritage_dos_console::encode_char(CodePage::Cp437, ch)
                        .ok_or("Text contains a character outside CP437")?
                });
            }
        }
        if bytes.len() > MAX_PROGRAM_BYTES {
            return Err("PRG limit exceeded: 1 MiB");
        }
        Ok(bytes)
    }

    fn key(&mut self, key: KeyCode) {
        let last = self.lines.len() - 1;
        let line = &mut self.lines[self.row];
        match key {
            KeyCode::Char(ch) if !ch.is_control() && self.size < MAX_PROGRAM_BYTES => {
                line.insert(self.column, ch);
                self.column += 1;
                self.size += 1;
            }
            KeyCode::Tab if self.size < MAX_PROGRAM_BYTES => {
                line.insert(self.column, '\t');
                self.column += 1;
                self.size += 1;
            }
            KeyCode::Enter if self.size + 2 <= MAX_PROGRAM_BYTES => {
                let next = line.split_off(self.column);
                self.row += 1;
                self.lines.insert(self.row, next);
                self.column = 0;
                self.size += 2;
            }
            KeyCode::Backspace if self.column > 0 => {
                self.column -= 1;
                line.remove(self.column);
                self.size -= 1;
            }
            KeyCode::Backspace if self.row > 0 => {
                let tail = self.lines.remove(self.row);
                self.row -= 1;
                self.column = self.lines[self.row].len();
                self.lines[self.row].extend(tail);
                self.size -= 2;
            }
            KeyCode::Delete if self.column < line.len() => {
                line.remove(self.column);
                self.size -= 1;
            }
            KeyCode::Delete if self.row < last => {
                let tail = self.lines.remove(self.row + 1);
                self.lines[self.row].extend(tail);
                self.size -= 2;
            }
            KeyCode::Left if self.column > 0 => self.column -= 1,
            KeyCode::Left if self.row > 0 => {
                self.row -= 1;
                self.column = self.lines[self.row].len();
            }
            KeyCode::Right if self.column < line.len() => self.column += 1,
            KeyCode::Right if self.row < last => {
                self.row += 1;
                self.column = 0;
            }
            KeyCode::Home => self.column = 0,
            KeyCode::End => self.column = line.len(),
            KeyCode::Up => self.row = self.row.saturating_sub(1),
            KeyCode::Down => self.row = (self.row + 1).min(last),
            KeyCode::PageUp => self.row = self.row.saturating_sub(HEIGHT),
            KeyCode::PageDown => self.row = (self.row + HEIGHT).min(last),
            _ => {}
        }
        self.column = self.column.min(self.lines[self.row].len());
    }

    fn draw(&self, frame: &mut ScreenBuffer) {
        title(frame, "MODIFY COMMAND", &self.path);
        let width = COLS - 4;
        let top = (self.row + 1).saturating_sub(HEIGHT);
        let left = (self.column + 1).saturating_sub(width);
        for (row, line) in self.lines.iter().skip(top).take(HEIGHT).enumerate() {
            let text: String = line
                .iter()
                .skip(left)
                .take(width)
                .map(|&ch| if ch == '\t' { ' ' } else { ch })
                .collect();
            write(frame, BODY + row, 2, width, &text, NORMAL);
        }
        frame.set_cursor(BODY + self.row - top, 2 + self.column - left);
    }
}

pub(super) fn program_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_suffix(&[0x1A]).unwrap_or(bytes);
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        && let Ok(text) = str::from_utf8(&bytes[3..])
    {
        return text.replace("\r\n", "\n").replace('\r', "\n");
    }
    let decoded: String = bytes
        .iter()
        .map(|&byte| match byte {
            b'\r' => '\r',
            b'\n' => '\n',
            b'\t' => '\t',
            _ => heritage_dos_console::decode_byte(CodePage::Cp437, byte),
        })
        .collect();
    decoded.replace("\r\n", "\n").replace('\r', "\n")
}

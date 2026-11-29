//! Full-screen structure, record and command-file editors.

mod label;
mod report;

use std::collections::BTreeMap;
use std::path::PathBuf;

use heritage_dos_console::{
    Attr, BoxStyle, COLS, CodePage, Color, KeyCode, KeyEvent, ROWS, ScreenBuffer,
};

use crate::dbf::dbase3::{Field, FieldType, Record, writer::FieldSpec};
use crate::dbf::{dbase2, dbase3};
use crate::runtime::dbase3::WorkArea;

use super::{
    Profile,
    expression::{decode_memo, display_field},
};
pub(super) use label::LabelEditor;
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
                if editor.is_memo(area) {
                    if editor.mode == RecordMode::Browse {
                        "Arrows Move  Ctrl+N New line  Ctrl+T Delete/Recall  Ctrl+W Save  Esc Cancel"
                    } else {
                        "Enter/Tab Next  Ctrl+N New line  Ctrl+W Save  Esc Cancel"
                    }
                } else if editor.mode == RecordMode::Browse {
                    "Arrows Move  PgUp/PgDn Page  Ctrl+T Delete/Recall  Ctrl+W Save  Esc Cancel"
                } else if editor.mode == RecordMode::Edit {
                    "Enter/Tab Next  PgUp/PgDn Record  Ctrl+W Save  Esc Cancel"
                } else {
                    "Enter/Tab Next  Up/Down Field  Ctrl+W Save  Esc Cancel"
                }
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
                match key.code {
                    KeyCode::Char('t' | 'T') if editor.mode == RecordMode::Browse => {
                        editor.toggle(area);
                        self.error = None;
                    }
                    KeyCode::Char('n' | 'N')
                        if editor.position.is_some() && editor.is_memo(area) =>
                    {
                        editor.edit(area, KeyCode::Char('\n'));
                        self.error = None;
                    }
                    _ => {}
                }
            }
            return Action::Stay;
        }
        if key.code == KeyCode::Esc {
            return Action::Cancel;
        }
        self.error = None;
        match &mut self.editor {
            Editor::Create(editor) => return editor.key(key.code),
            Editor::Records(editor) => editor.key(key, area.expect("record editor has a table")),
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordMode {
    Append,
    Edit,
    Browse,
}

#[derive(Default)]
pub(super) struct Draft {
    fields: BTreeMap<usize, Input>,
    pub deleted: Option<bool>,
}

impl Draft {
    pub fn is_dirty(&self) -> bool {
        self.deleted.is_some() || self.fields.values().any(|input| input.dirty)
    }

    pub fn fields(&self) -> impl Iterator<Item = (usize, String)> + '_ {
        self.fields
            .iter()
            .filter(|(_, input)| input.dirty)
            .map(|(&index, input)| (index, input.text()))
    }
}

pub(super) struct Records {
    pub mode: RecordMode,
    pub position: Option<usize>,
    pub drafts: BTreeMap<usize, Draft>,
    field: usize,
    editing: bool,
}

impl Records {
    pub fn new(mode: RecordMode, position: Option<usize>) -> Self {
        Self {
            mode,
            position,
            drafts: BTreeMap::new(),
            field: 0,
            editing: false,
        }
    }

    fn key(&mut self, key: KeyEvent, area: &WorkArea<'_, '_>) {
        if self.position.is_none() {
            return;
        }
        let max = area.table().fields().len() - 1;
        match (self.mode, key.code) {
            (_, KeyCode::BackTab) | (RecordMode::Browse, KeyCode::Left)
                if !key.modifiers.shift || key.code == KeyCode::BackTab =>
            {
                self.select_field(self.field.saturating_sub(1));
            }
            (_, KeyCode::Tab | KeyCode::Enter) | (RecordMode::Browse, KeyCode::Right)
                if !key.modifiers.shift =>
            {
                self.select_field((self.field + 1).min(max));
            }
            (RecordMode::Browse, KeyCode::Up) => self.move_rows(area, -1),
            (RecordMode::Browse, KeyCode::Down) => self.move_rows(area, 1),
            (RecordMode::Browse, KeyCode::PageUp) => self.move_rows(area, -(HEIGHT as i32)),
            (RecordMode::Browse, KeyCode::PageDown) => self.move_rows(area, HEIGHT as i32),
            (RecordMode::Edit, KeyCode::PageUp) => self.move_rows(area, -1),
            (RecordMode::Edit, KeyCode::PageDown) => self.move_rows(area, 1),
            (_, KeyCode::Up) => self.select_field(self.field.saturating_sub(1)),
            (_, KeyCode::Down) => self.select_field((self.field + 1).min(max)),
            (
                _,
                KeyCode::Char(_)
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::Backspace
                | KeyCode::Delete,
            ) => {
                self.edit(area, key.code);
            }
            _ => {}
        }
    }

    fn select_field(&mut self, field: usize) {
        self.field = field;
        self.editing = false;
    }

    fn move_rows(&mut self, area: &WorkArea<'_, '_>, steps: i32) {
        let mut rank = area.rank(self.position.expect("active row"));
        for _ in 0..steps.unsigned_abs() {
            let next = if steps > 0 {
                area.ordered_records()
                    .skip(rank + 1)
                    .find(|record| area.is_visible(record))
            } else {
                area.ordered_records()
                    .take(rank)
                    .rev()
                    .find(|record| area.is_visible(record))
            };
            let Some(record) = next else { break };
            self.position = Some(record.number());
            rank = area.rank(record.number());
        }
        self.editing = false;
    }

    fn edit(&mut self, area: &WorkArea<'_, '_>, key: KeyCode) {
        let number = self.position.expect("active row");
        let record = area.table().record(number);
        let field = &area.table().fields()[self.field];
        let draft = self.drafts.entry(number).or_default();
        let replace = !self.editing && matches!(key, KeyCode::Char(ch) if !ch.is_control());
        if replace {
            draft.fields.insert(self.field, Input::default());
        }
        let input = draft
            .fields
            .entry(self.field)
            .or_insert_with(|| initial(record.as_ref(), self.field, field));
        self.editing = true;
        let limit = match field.kind() {
            FieldType::Logical => 7,
            FieldType::Numeric => field.width() + 4,
            FieldType::Memo => MAX_MEMO_EDIT_CHARS,
            _ => field.width(),
        };
        if key == KeyCode::Char('\n') {
            input.memo_break();
        } else {
            input.edit(key, limit);
        }
    }

    fn is_memo(&self, area: &WorkArea<'_, '_>) -> bool {
        area.table().fields()[self.field].kind() == FieldType::Memo
    }

    fn toggle(&mut self, area: &WorkArea<'_, '_>) {
        if let Some(record) = self.position.and_then(|number| area.table().record(number)) {
            let mark = &mut self.drafts.entry(record.number()).or_default().deleted;
            *mark = Some(!mark.unwrap_or_else(|| record.deleted()));
        }
    }

    fn draw(&self, frame: &mut ScreenBuffer, area: &WorkArea<'_, '_>) {
        if self.mode == RecordMode::Browse {
            self.draw_grid(frame, area);
        } else {
            self.draw_form(frame, area);
        }
    }

    fn draw_form(&self, frame: &mut ScreenBuffer, area: &WorkArea<'_, '_>) {
        let number = self.position.expect("form has a record number");
        let name = if self.mode == RecordMode::Append {
            "APPEND"
        } else {
            "EDIT"
        };
        write(
            frame,
            0,
            2,
            COLS - 4,
            &format!(" {name}  Record {number} "),
            TITLE,
        );
        let record = area.table().record(number);
        let top = (self.field + 1).saturating_sub(HEIGHT);
        for (index, field) in area
            .table()
            .fields()
            .iter()
            .enumerate()
            .skip(top)
            .take(HEIGHT)
        {
            let row = BODY + index - top;
            write(frame, row, 3, 12, field.name(), TITLE);
            let width = if field.kind() == FieldType::Memo {
                COLS - 19
            } else {
                (field.width() + 1).clamp(10, COLS - 19)
            };
            self.draw_field(
                frame,
                (row, 16, width),
                (record.as_ref(), number),
                (index, field),
                index == self.field,
            );
        }
    }

    fn draw_grid(&self, frame: &mut ScreenBuffer, area: &WorkArea<'_, '_>) {
        write(frame, 0, 2, COLS - 4, " BROWSE ", TITLE);
        write(frame, 2, 2, 8, "Record#", TITLE);
        let fields = area.table().fields();
        let mut left = self.field;
        let mut width = grid_width(&fields[left]);
        while left > 0 && width + grid_width(&fields[left - 1]) <= COLS - 13 {
            left -= 1;
            width += grid_width(&fields[left]);
        }
        let mut column = 12;
        let mut columns = Vec::new();
        for (index, field) in fields.iter().enumerate().skip(left) {
            let width = grid_width(field);
            if column + width >= COLS {
                break;
            }
            write(frame, 2, column, width - 1, field.name(), TITLE);
            columns.push((index, column, width - 1, field));
            column += width;
        }
        let Some(number) = self.position else {
            write(frame, BODY, 2, COLS - 4, "No records", NORMAL);
            frame.set_cursor(2, 2);
            return;
        };
        let rank = area.rank(number);
        let top = area
            .ordered_records()
            .take(rank)
            .rev()
            .filter(|record| area.is_visible(record))
            .nth(HEIGHT - 2)
            .map_or(0, |record| area.rank(record.number()));
        let mut rows = area
            .ordered_records()
            .skip(top)
            .filter(|record| record.number() == number || area.is_visible(record));
        for row in BODY..BODY + HEIGHT {
            let Some(record) = rows.next() else { break };
            let number = record.number();
            let deleted = self
                .drafts
                .get(&number)
                .and_then(|draft| draft.deleted)
                .unwrap_or_else(|| record.deleted());
            let marker = if deleted { '*' } else { ' ' };
            write(frame, row, 2, 10, &format!("{number:>8}{marker}"), NORMAL);
            for &(index, col, width, field) in &columns {
                self.draw_field(
                    frame,
                    (row, col, width),
                    (Some(&record), number),
                    (index, field),
                    self.position == Some(number) && index == self.field,
                );
            }
        }
    }

    fn draw_field(
        &self,
        frame: &mut ScreenBuffer,
        (row, column, width): (usize, usize, usize),
        (record, number): (Option<&Record<'_>>, usize),
        (index, field): (usize, &Field),
        active: bool,
    ) {
        let draft = self
            .drafts
            .get(&number)
            .and_then(|draft| draft.fields.get(&index));
        if let Some(input) = draft {
            input.draw(frame, row, column, width, active);
        } else {
            let mut input = if field.kind() == FieldType::Memo {
                let memo = record
                    .and_then(|record| record.memo(index))
                    .unwrap_or_default();
                Input::new(&decode_memo(&memo[..width.min(memo.len())]))
            } else {
                initial(record, index, field)
            };
            input.cursor = 0;
            input.draw(frame, row, column, width, active);
        }
    }
}

fn grid_width(field: &Field) -> usize {
    field.width().max(field.name().len()).clamp(4, 28) + 1
}

fn initial(record: Option<&Record<'_>>, index: usize, field: &Field) -> Input {
    let Some(record) = record else {
        return Input::default();
    };
    let text = display_field(record, index, field.kind());
    let text = match field.kind() {
        FieldType::Numeric => text.trim_ascii(),
        FieldType::Memo => &text,
        _ => text.trim_end_matches(' '),
    };
    Input::new(text)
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

//! Full-screen record grid and forms.

use std::collections::BTreeMap;

use heritage_dos_console::{COLS, KeyCode, KeyEvent, ScreenBuffer};

use crate::dbf::dbase3::{Field, FieldType, Record};
use crate::runtime::dbase3::WorkArea;

use super::{Action, BODY, HEIGHT, Input, MAX_MEMO_EDIT_CHARS, NORMAL, TITLE, write};
use crate::session::expression::{decode_memo, display_field};

const RECORD_HEIGHT: usize = HEIGHT - 1;
const STATUS: usize = BODY + RECORD_HEIGHT;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum RecordMode {
    Append { multiple: bool },
    Edit,
    Change,
    Browse { nofollow: bool },
}

#[derive(Default)]
pub(in crate::session) struct Draft {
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

    fn has_values(&self) -> bool {
        self.fields
            .values()
            .any(|input| input.dirty && input.chars.iter().any(|ch| !ch.is_whitespace()))
    }
}

pub(in crate::session) struct Records {
    pub mode: RecordMode,
    pub drafts: BTreeMap<usize, Draft>,
    rows: Vec<usize>,
    row: usize,
    new_record: Option<usize>,
    fields: Vec<usize>,
    field: usize,
    editing: bool,
}

impl Records {
    pub fn new(
        mode: RecordMode,
        mut rows: Vec<usize>,
        row: usize,
        new_record: Option<usize>,
        fields: Vec<usize>,
    ) -> Self {
        rows.extend(new_record);
        Self {
            mode,
            drafts: BTreeMap::new(),
            rows,
            row,
            new_record,
            fields,
            field: 0,
            editing: false,
        }
    }

    pub fn position(&self) -> Option<usize> {
        self.rows.get(self.row).copied()
    }

    pub fn existing_position(&self) -> Option<usize> {
        match self.position() {
            Some(number) if Some(number) == self.new_record => {
                self.row.checked_sub(1).map(|previous| self.rows[previous])
            }
            position => position,
        }
    }

    pub fn new_record(&self) -> Option<usize> {
        self.new_record
    }

    pub fn append_number(&self) -> Option<usize> {
        self.new_record.filter(|number| {
            self.mode == (RecordMode::Append { multiple: false })
                || self.drafts.get(number).is_some_and(Draft::has_values)
        })
    }

    pub fn start_next_append(&mut self) {
        let number = self.rows[0] + 1;
        self.rows[0] = number;
        self.new_record = Some(number);
        self.drafts.clear();
        self.select_field(0);
    }

    fn is_browse(&self) -> bool {
        matches!(self.mode, RecordMode::Browse { .. })
    }

    pub(super) fn key(&mut self, key: KeyEvent, area: &WorkArea<'_, '_>) -> Action {
        if self.position().is_none() {
            return Action::Stay;
        }
        let last_field = self.fields.len() - 1;
        let browse = self.is_browse();
        let code = if key.code == KeyCode::Tab && key.modifiers.shift {
            KeyCode::BackTab
        } else {
            key.code
        };
        match code {
            KeyCode::Enter
                if self.field == last_field
                    && matches!(self.mode, RecordMode::Append { multiple: true }) =>
            {
                return if self.append_number().is_some() {
                    Action::SaveNext
                } else {
                    Action::Cancel
                };
            }
            KeyCode::BackTab => self.select_field(self.field.saturating_sub(1)),
            KeyCode::Left if browse && !key.modifiers.shift => {
                self.select_field(self.field.saturating_sub(1));
            }
            KeyCode::Tab | KeyCode::Enter => self.select_field((self.field + 1).min(last_field)),
            KeyCode::Right if browse && !key.modifiers.shift => {
                self.select_field((self.field + 1).min(last_field));
            }
            KeyCode::Up if browse => self.move_rows(-1),
            KeyCode::Down if browse => self.move_rows(1),
            KeyCode::PageUp => self.move_rows(if browse {
                -(RECORD_HEIGHT as isize)
            } else {
                -1
            }),
            KeyCode::PageDown => self.move_rows(if browse { RECORD_HEIGHT as isize } else { 1 }),
            KeyCode::Up => self.select_field(self.field.saturating_sub(1)),
            KeyCode::Down => self.select_field((self.field + 1).min(last_field)),
            KeyCode::Char(_)
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Backspace
            | KeyCode::Delete => self.edit(area, code),
            _ => {}
        }
        Action::Stay
    }

    pub(super) fn control_key(&mut self, code: KeyCode, area: &WorkArea<'_, '_>) -> Action {
        match code {
            KeyCode::End => return Action::Save,
            KeyCode::Char('u' | 'U') => self.toggle(area),
            KeyCode::Char('t' | 'T') if self.is_browse() => self.toggle(area),
            KeyCode::Char('n' | 'N') if self.position().is_some() && self.is_memo(area) => {
                self.edit(area, KeyCode::Char('\n'));
            }
            _ => {}
        }
        Action::Stay
    }

    fn select_field(&mut self, field: usize) {
        self.field = field;
        self.editing = false;
    }

    fn move_rows(&mut self, steps: isize) {
        self.row = self
            .row
            .saturating_add_signed(steps)
            .min(self.rows.len() - 1);
        self.editing = false;
    }

    fn edit(&mut self, area: &WorkArea<'_, '_>, key: KeyCode) {
        let number = self.position().expect("active row");
        let record = area.table().record(number);
        let index = self.fields[self.field];
        let field = &area.table().fields()[index];
        let draft = self.drafts.entry(number).or_default();
        let replace = !self.editing && matches!(key, KeyCode::Char(ch) if !ch.is_control());
        if replace {
            draft.fields.insert(index, Input::default());
        }
        let input = draft
            .fields
            .entry(index)
            .or_insert_with(|| initial(record.as_ref(), index, field));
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
        area.table().fields()[self.fields[self.field]].kind() == FieldType::Memo
    }

    fn toggle(&mut self, area: &WorkArea<'_, '_>) {
        if let Some(record) = self
            .position()
            .and_then(|number| area.table().record(number))
        {
            let mark = &mut self.drafts.entry(record.number()).or_default().deleted;
            let deleted = record.deleted();
            *mark = (mark.unwrap_or(deleted) == deleted).then_some(!deleted);
        }
    }

    pub(super) fn keys(&self, area: &WorkArea<'_, '_>) -> &'static str {
        match self.mode {
            RecordMode::Browse { .. } if self.is_memo(area) => {
                "Arrows/Tab Move  Ctrl+N New line  Ctrl+U Mark  Ctrl+W Save  Esc Cancel"
            }
            RecordMode::Browse { .. } => {
                "Arrows/Tab Move  PgUp/PgDn Page  Ctrl+U Mark  Ctrl+W Save  Esc Cancel"
            }
            RecordMode::Edit | RecordMode::Change if self.is_memo(area) => {
                "PgUp/PgDn Record  Ctrl+N New line  Ctrl+U Mark  Ctrl+W Save  Esc Cancel"
            }
            RecordMode::Edit | RecordMode::Change => {
                "Enter/Tab Next  PgUp/PgDn Record  Ctrl+U Mark  Ctrl+W Save  Esc Cancel"
            }
            RecordMode::Append { .. } if self.is_memo(area) => {
                "Enter/Tab Next  Ctrl+N New line  Ctrl+W Save  Esc Cancel"
            }
            RecordMode::Append { multiple: true } => {
                "Enter/Tab Next  Enter at last field Saves  Ctrl+W Save & Exit  Esc Cancel"
            }
            RecordMode::Append { multiple: false } => {
                "Enter/Tab Next  Up/Down Field  Ctrl+W Save  Esc Cancel"
            }
        }
    }

    pub(super) fn draw(&self, frame: &mut ScreenBuffer, area: &WorkArea<'_, '_>) {
        if self.is_browse() {
            self.draw_grid(frame, area);
        } else {
            self.draw_form(frame, area);
        }
        if let Some(number) = self.position() {
            let record = area.table().record(number);
            let marker = if self.deleted(number, record.as_ref()) {
                "  Del"
            } else {
                ""
            };
            let status = if Some(number) == self.new_record {
                format!("Record {number}  New")
            } else {
                format!("Record {number}/{}{marker}", area.table().record_count())
            };
            write(frame, STATUS, 2, COLS - 4, &status, TITLE);
        }
    }

    fn deleted(&self, number: usize, record: Option<&Record<'_>>) -> bool {
        self.drafts
            .get(&number)
            .and_then(|draft| draft.deleted)
            .unwrap_or_else(|| record.is_some_and(Record::deleted))
    }

    fn draw_form(&self, frame: &mut ScreenBuffer, area: &WorkArea<'_, '_>) {
        let name = match self.mode {
            RecordMode::Append { .. } => "APPEND",
            RecordMode::Change => "CHANGE",
            _ => "EDIT",
        };
        let Some(number) = self.position() else {
            write(frame, 0, 2, COLS - 4, &format!(" {name} "), TITLE);
            no_records(frame);
            return;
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
        let top = (self.field + 1).saturating_sub(RECORD_HEIGHT);
        for (field_row, &index) in self.fields.iter().enumerate().skip(top).take(RECORD_HEIGHT) {
            let row = BODY + field_row - top;
            let field = &area.table().fields()[index];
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
                field_row == self.field,
            );
        }
    }

    fn draw_grid(&self, frame: &mut ScreenBuffer, area: &WorkArea<'_, '_>) {
        write(frame, 0, 2, COLS - 4, " BROWSE ", TITLE);
        write(frame, 2, 2, 8, "Record#", TITLE);
        let fields = |column: usize| &area.table().fields()[self.fields[column]];
        let mut left = self.field;
        let mut width = grid_width(fields(left));
        while left > 0 && width + grid_width(fields(left - 1)) <= COLS - 13 {
            left -= 1;
            width += grid_width(fields(left));
        }
        let mut column = 12;
        let mut columns = Vec::new();
        for (field_col, &index) in self.fields.iter().enumerate().skip(left) {
            let field = fields(field_col);
            let width = grid_width(field);
            if column + width >= COLS {
                break;
            }
            write(frame, 2, column, width - 1, field.name(), TITLE);
            columns.push((field_col, index, column, width - 1, field));
            column += width;
        }
        if self.rows.is_empty() {
            no_records(frame);
            return;
        }
        let top = (self.row + 1).saturating_sub(RECORD_HEIGHT);
        for (offset, &number) in self.rows.iter().skip(top).take(RECORD_HEIGHT).enumerate() {
            let row = BODY + offset;
            let record = area.table().record(number);
            let marker = if self.deleted(number, record.as_ref()) {
                '*'
            } else {
                ' '
            };
            write(frame, row, 2, 10, &format!("{number:>8}{marker}"), NORMAL);
            for &(field_col, index, col, width, field) in &columns {
                self.draw_field(
                    frame,
                    (row, col, width),
                    (record.as_ref(), number),
                    (index, field),
                    top + offset == self.row && field_col == self.field,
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

fn no_records(frame: &mut ScreenBuffer) {
    write(frame, BODY, 2, COLS - 4, "No records", NORMAL);
    frame.set_cursor(BODY, 2);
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

//! Positioned output and keyboard-driven dBASE GET forms.

use std::path::PathBuf;

use heritage_dos_console::{COLS, KeyCode, KeyEvent};

use crate::dbf::dbase3::{Field, FieldType, writer};

use super::command::{Positioned, word};
use super::expression::{Value, field_value, finite};
use super::functions::{Date, transform};
use super::screen::Screen;
use super::variables::Binding;
use super::{Session, write};

const MAX_GETS: usize = 128;
const INVALID_VALUE: &str = "Invalid GET value";

enum Target {
    Memory(Binding),
    Field {
        area: usize,
        path: PathBuf,
        record: usize,
        index: usize,
    },
}

pub(super) struct Get {
    target: Target,
    row: usize,
    column: usize,
    value: Value,
    original: Vec<char>,
    cells: Vec<char>,
    slots: Vec<(usize, char)>,
    cursor: usize,
    decimal: Option<usize>,
    uppercase: bool,
    insert_literals: bool,
    raw: bool,
    started: bool,
}

pub(super) struct Read {
    gets: Vec<Get>,
    active: usize,
    message: Option<&'static str>,
    pub program_line: Option<usize>,
}

impl Session {
    pub(super) fn positioned(&mut self, command: Positioned<'_>) -> Result<(), String> {
        let row = coordinate(self.evaluate(command.row)?, self.screen.bottom())?;
        let column = coordinate(self.evaluate(command.column)?, COLS - 1)?;
        let say = command
            .say
            .map(|source| self.evaluate(source).map(|value| value.to_string()))
            .transpose()?;
        let get = if let Some((name, picture)) = command.get {
            if self.gets.len() == MAX_GETS {
                return Err("GET field limit exceeded".into());
            }
            let start = column + say.as_ref().map_or(0, |text| text.chars().count());
            if start >= COLS {
                return Err("GET field is outside the screen".into());
            }
            let picture = picture
                .map(|source| self.evaluate(source)?.text())
                .transpose()?;
            let (target, value, field) = self.get_target(name)?;
            Some(Get::new(
                target,
                value,
                field,
                picture.as_deref(),
                row,
                start,
            )?)
        } else {
            None
        };
        if let Some(say) = say {
            self.screen.form_text(row, column, &say, false);
        }
        if let Some(get) = get {
            get.draw(&mut self.screen, false);
            self.gets.push(get);
        }
        self.screen.position(row);
        Ok(())
    }

    fn get_target(&self, target: &str) -> Result<(Target, Value, Option<&Field>), &'static str> {
        let (qualifier, name) = target.split_once("->").unwrap_or(("", target));
        if !qualifier.eq_ignore_ascii_case("M") {
            let open = self.work().open();
            let field = open.and_then(|open| {
                open.area
                    .table()
                    .fields()
                    .iter()
                    .enumerate()
                    .find(|(_, field)| field.name().eq_ignore_ascii_case(name))
                    .map(|(index, field)| (open, index, field))
            });
            if let Some((open, index, field)) = field {
                if !qualifier.is_empty()
                    && !qualifier.eq_ignore_ascii_case("FIELD")
                    && super::area_number(&self.areas, qualifier)? != self.selected
                {
                    return Err("GET must reference the selected work area");
                }
                if field.kind() == FieldType::Memo {
                    return Err("GET cannot edit memo fields");
                }
                let record = open.area.current().ok_or("End of file encountered")?;
                let value = field_value(field.kind(), &record, index)?;
                let target = Target::Field {
                    area: self.selected,
                    path: open.dbf_path.clone(),
                    record: record.number(),
                    index,
                };
                return Ok((target, value, Some(field)));
            }
            if !qualifier.is_empty() {
                return Err("Field not found in the selected work area");
            }
        }
        let name = name.to_ascii_uppercase();
        let binding = self
            .variables
            .reference(&name)
            .ok_or("Variable not found")?;
        let value = self.variables.get(&name).ok_or("Variable not found")?;
        Ok((Target::Memory(binding), value, None))
    }

    pub(super) fn start_read(&mut self) {
        if !self.gets.is_empty() {
            self.pending_read = Some(Read {
                gets: std::mem::take(&mut self.gets),
                active: 0,
                message: None,
                program_line: None,
            });
        }
    }

    pub(super) fn read_key(&mut self, mut read: Read, key: KeyEvent) {
        let mut save = key.modifiers.ctrl && matches!(key.code, KeyCode::Char('w' | 'W'));
        if !key.modifiers.ctrl && !key.modifiers.alt {
            match key.code {
                KeyCode::Esc => {
                    read.restore(&mut self.screen);
                    return;
                }
                KeyCode::Tab if key.modifiers.shift => read.back(),
                KeyCode::Up => read.back(),
                KeyCode::Enter | KeyCode::Tab | KeyCode::Down => save = read.advance(),
                _ => {
                    read.gets[read.active].edit(key.code);
                    read.message = None;
                }
            }
        }
        if save {
            let values: Result<Vec<_>, _> = read
                .gets
                .iter()
                .enumerate()
                .map(|(index, get)| get.edited_value().map_err(|error| (index, error)))
                .collect();
            match values {
                Ok(values) => {
                    match self.commit_gets(&read.gets, values) {
                        Ok(()) => {
                            self.screen.form_message("");
                            for get in &read.gets {
                                get.draw(&mut self.screen, false);
                            }
                        }
                        Err(error) => {
                            read.restore(&mut self.screen);
                            if let Some(line) = read.program_line {
                                self.program_error(line, &error);
                            } else {
                                self.screen.line(&error);
                            }
                        }
                    }
                    return;
                }
                Err((index, error)) => {
                    read.active = index;
                    read.message = Some(error);
                }
            }
        }
        self.pending_read = Some(read);
    }

    fn commit_gets(&mut self, gets: &[Get], values: Vec<Option<Value>>) -> Result<(), String> {
        let open = self.work().open();
        let mut fields = None;
        let mut memory = Vec::new();
        for (get, value) in gets.iter().zip(values) {
            let Some(value) = value else {
                continue;
            };
            match &get.target {
                Target::Memory(binding) => memory.push((binding, value)),
                Target::Field {
                    area,
                    path,
                    record,
                    index,
                } => {
                    let open = open
                        .filter(|open| self.selected == *area && open.dbf_path == *path)
                        .filter(|open| {
                            open.area
                                .current()
                                .is_some_and(|row| row.number() == *record)
                        })
                        .ok_or("GET record is no longer current")?;
                    let table = open.area.table();
                    let field = table
                        .fields()
                        .get(*index)
                        .ok_or("GET field is no longer available")?;
                    let text = write::replacement(field.kind(), value)?;
                    fields
                        .get_or_insert_with(|| (writer::Edit::new(table), *record))
                        .0
                        .write_field(*record, field, &text)?;
                }
            }
        }
        if let Some((edit, record)) = fields {
            self.commit(self.selected, edit, Some(record))?;
        }
        for (binding, value) in memory {
            binding.set(value);
        }
        Ok(())
    }
}

fn coordinate(value: Value, limit: usize) -> Result<usize, &'static str> {
    let number = value.number()?;
    if number.fract() != 0.0 || !(0.0..=limit as f64).contains(&number) {
        return Err("Screen coordinate out of range");
    }
    Ok(number as usize)
}

impl Read {
    pub fn draw(&self, screen: &mut Screen) {
        screen.form_message(self.message.unwrap_or_default());
        for (index, get) in self.gets.iter().enumerate() {
            get.draw(screen, index == self.active);
        }
    }

    fn restore(&self, screen: &mut Screen) {
        screen.form_message("");
        for get in &self.gets {
            let text: String = get.original.iter().collect();
            screen.form_text(get.row, get.column, &text, false);
        }
    }

    fn back(&mut self) {
        self.active = self.active.saturating_sub(1);
        self.message = None;
    }

    fn advance(&mut self) -> bool {
        if let Err(error) = self.gets[self.active].edited_value() {
            self.message = Some(error);
            return false;
        }
        if self.active + 1 == self.gets.len() {
            return true;
        }
        self.active += 1;
        self.message = None;
        false
    }
}

impl Get {
    fn new(
        target: Target,
        value: Value,
        field: Option<&Field>,
        picture: Option<&str>,
        row: usize,
        column: usize,
    ) -> Result<Self, &'static str> {
        let picture = picture.unwrap_or_default();
        let (flags, mask) = picture.strip_prefix('@').map_or(("", picture), word);
        let raw = mask.is_empty();
        let available = COLS - column;
        let (mask, display) = if raw {
            let fallback = match &value {
                Value::Text(text) => "X".repeat(text.chars().take(available).count().max(1)),
                Value::Number(_) => "n".repeat(16),
                Value::Logical(_) => "L".to_owned(),
                Value::Date(_) => "99/99/99".to_owned(),
            };
            let mask = match (&value, field) {
                (Value::Text(_), Some(field)) => "X".repeat(field.width().min(available)),
                (Value::Number(_), Some(field)) => "n".repeat(field.width()),
                _ => fallback,
            };
            let text = match &value {
                Value::Logical(value) => if *value { "T" } else { "F" }.to_owned(),
                Value::Number(number) if field.is_some() => {
                    let places = usize::from(field.expect("numeric field").decimals());
                    format!("{number:.places$}")
                }
                _ => value.to_string(),
            };
            (mask, text)
        } else {
            if mask.chars().take(available + 1).count() > available {
                return Err("GET picture is wider than the screen");
            }
            let display = if let Value::Date(date) = &value {
                date_picture(*date, mask)
            } else {
                transform(value.clone(), picture)?
            };
            (mask.to_owned(), display)
        };
        let width = mask.chars().count().min(available);
        let mut cells: Vec<_> = display.chars().take(width).collect();
        cells.resize(width, ' ');
        let slots: Vec<_> = mask
            .chars()
            .take(width)
            .enumerate()
            .filter(|&(_, marker)| match value {
                Value::Text(_) => matches!(marker, 'X' | 'A' | 'N' | '9' | '#' | '!' | 'L' | 'Y'),
                Value::Number(_) => matches!(marker, 'n' | '9' | '#' | '$' | '*'),
                Value::Logical(_) => matches!(marker, 'L' | 'Y' | '#'),
                Value::Date(_) => matches!(marker, '9' | '#'),
            })
            .collect();
        if slots.is_empty() {
            return Err("GET picture has no editable positions");
        }
        let uppercase = flags.contains('!');
        let decimal = if matches!(value, Value::Number(_)) && !raw {
            mask.chars().position(|ch| ch == '.')
        } else {
            None
        };
        if raw && uppercase {
            for cell in &mut cells {
                *cell = cell.to_uppercase().next().unwrap_or(*cell);
            }
        }
        Ok(Self {
            target,
            row,
            column,
            value,
            original: cells.clone(),
            cells,
            slots,
            cursor: 0,
            decimal,
            uppercase,
            insert_literals: flags.to_ascii_uppercase().contains('R'),
            raw,
            started: false,
        })
    }

    fn draw(&self, screen: &mut Screen, active: bool) {
        let text: String = self.cells.iter().collect();
        screen.form_text(self.row, self.column, &text, active);
        if active {
            let (cell, _) = self.slots[self.cursor.min(self.slots.len() - 1)];
            screen.buffer.set_cursor(self.row, self.column + cell);
        }
    }

    fn edit(&mut self, key: KeyCode) {
        if matches!(
            key,
            KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End
        ) {
            self.started = true;
        }
        match key {
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.slots.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.slots.len(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.delete();
            }
            KeyCode::Delete => self.delete(),
            KeyCode::Char(ch) if !ch.is_control() => self.type_character(ch),
            _ => {}
        }
    }

    fn delete(&mut self) {
        if let Some(&(index, _)) = self.slots.get(self.cursor) {
            self.cells[index] = ' ';
            self.started = true;
        }
    }

    fn type_character(&mut self, ch: char) {
        if ch == '.'
            && let Some(decimal) = self.decimal
        {
            self.begin_numeric_edit();
            self.cursor = self.slots.partition_point(|&(index, _)| index < decimal);
            return;
        }
        let Some(&(index, marker)) = self.slots.get(self.cursor) else {
            return;
        };
        let valid = match marker {
            'A' => ch.is_alphabetic() || ch == ' ',
            'N' => ch.is_alphanumeric() || ch == ' ',
            '9' | '#' | '$' | '*' if matches!(self.value, Value::Number(_)) => {
                ch.is_ascii_digit() || matches!(ch, '-' | '+' | ' ')
            }
            '9' => ch.is_ascii_digit() || ch == ' ',
            '#' if matches!(self.value, Value::Logical(_)) => "TFYNtfyn".contains(ch),
            '#' => ch.is_ascii_digit() || matches!(ch, '-' | '+' | ' '),
            'n' => ch.is_ascii_digit() || matches!(ch, '.' | '-' | '+' | ' '),
            'L' | 'Y' => "TFYNtfyn".contains(ch),
            _ => true,
        };
        if valid {
            self.begin_numeric_edit();
            self.cells[index] = if self.uppercase || matches!(marker, '!' | 'L' | 'Y') {
                ch.to_uppercase().next().unwrap_or(ch)
            } else {
                ch
            };
            self.cursor += 1;
        }
    }

    fn begin_numeric_edit(&mut self) {
        if !self.started && matches!(self.value, Value::Number(_)) {
            for &(index, _) in &self.slots {
                self.cells[index] = ' ';
            }
            if let Some(decimal) = self.decimal {
                self.cells[decimal] = '.';
            }
            self.started = true;
        }
    }

    fn edited_value(&self) -> Result<Option<Value>, &'static str> {
        if self.cells == self.original {
            return Ok(None);
        }
        let text: String = self.cells.iter().collect();
        let slots = || self.slots.iter().map(|&(index, _)| self.cells[index]);
        let value = match &self.value {
            Value::Text(original) => {
                let text = if self.raw {
                    text.chars()
                        .chain(original.chars().skip(self.cells.len()))
                        .collect()
                } else if self.insert_literals {
                    slots().collect()
                } else {
                    text
                };
                Value::Text(text)
            }
            Value::Number(_) => {
                let number = if self.raw {
                    text
                } else {
                    let mut number = String::new();
                    for &(index, _) in &self.slots {
                        if self.decimal.is_some_and(|point| index > point) && !number.contains('.')
                        {
                            number.push('.');
                        }
                        let digit = self.cells[index];
                        if digit != ' ' {
                            number.push(digit);
                        } else if number.contains('.') {
                            number.push('0');
                        }
                    }
                    number
                };
                let number = number.trim();
                let value = if matches!(number, "" | ".") {
                    0.0
                } else {
                    number.parse().map_err(|_| INVALID_VALUE)?
                };
                Value::Number(finite(value).map_err(|_| INVALID_VALUE)?)
            }
            Value::Logical(_) => {
                Value::Logical(match slots().next().map(|ch| ch.to_ascii_uppercase()) {
                    Some('T' | 'Y') => true,
                    Some('F' | 'N') => false,
                    _ => return Err(INVALID_VALUE),
                })
            }
            Value::Date(_) => {
                let date = Date::from_american(&text);
                if date == Date::default() && slots().any(|ch| ch != ' ') {
                    return Err(INVALID_VALUE);
                }
                Value::Date(date)
            }
        };
        Ok(Some(value))
    }
}

fn date_picture(date: Date, mask: &str) -> String {
    let disk = date.disk();
    let digits = if mask.chars().filter(|ch| matches!(ch, '9' | '#')).count() == 8 {
        format!("{}{}", &disk[4..], &disk[..4])
    } else {
        date.american().replace('/', "")
    };
    let mut digits = digits.chars();
    mask.chars()
        .map(|ch| {
            if matches!(ch, '9' | '#') {
                digits.next().unwrap_or(' ')
            } else {
                ch
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Binding, Get, KeyCode, Target, Value};

    #[test]
    fn enters_fractional_digits_when_a_zero_picture_hides_the_decimal() {
        let value = Value::Number(0.0);
        let target = Target::Memory(Binding::from_value(value.clone()));
        let mut get = Get::new(target, value, None, Some("@Z 999.99"), 0, 0).unwrap();
        assert_eq!(get.original, [' '; 6]);
        for ch in "-4.25".chars() {
            get.edit(KeyCode::Char(ch));
        }
        assert_eq!(get.edited_value().unwrap().unwrap().number(), Ok(-4.25));
    }
}

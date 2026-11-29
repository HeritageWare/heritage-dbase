//! Read-only DOS dBASE III 1.00 dot-prompt profile.

mod command;
mod expression;
mod files;
mod screen;

use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};

use heritage_dos_console::{ConsoleBackend, KeyCode, KeyEvent, ScreenBuffer};

use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Record, Table};
use crate::read_input;
use crate::runtime::dbase3::{Command as Navigation, Cursor, WorkArea};
use command::{Command, Scope};
use expression::{Context, Expression, decode_field};
use screen::{Editor, Screen};

const NO_TABLE: &str = "No database in use";
const HELP: &[&str] = &[
    "USE [table[.dbf]]   GO TOP | BOTTOM | n   GOTO n   SKIP [n]",
    "SET DELETED | STATUS | HEADING ON | OFF",
    "LIST [OFF] [FOR expr]   DISPLAY [ALL | NEXT n | RECORD n] [OFF]",
    "DISPLAY STRUCTURE   LIST STRUCTURE   DISPLAY STATUS",
    "LOCATE FOR expr   CONTINUE   COUNT [FOR expr]   ? expr",
    "DIR   CLEAR   HELP   QUIT",
];

struct OpenTable {
    path: PathBuf,
    alias: String,
    area: WorkArea<'static, 'static>,
}

/// A session with one active work area and read-only DBF access.
pub struct Session {
    directory: PathBuf,
    table: Option<OpenTable>,
    locate: Option<Expression>,
    hide_deleted: bool,
    heading: bool,
    screen: Screen,
    editor: Editor,
    finished: bool,
}

impl Session {
    /// Starts at the dot prompt with the supplied working directory.
    pub fn new(directory: PathBuf) -> Self {
        let mut screen = Screen::new();
        screen.line("HeritageWare dBASE III 1.00");
        screen.line("Profile: dBASE III 1.00 (DOS)");
        screen.line(&format!("Directory: {}", directory.display()));
        let mut session = Self {
            directory,
            table: None,
            locate: None,
            hide_deleted: false,
            heading: true,
            screen,
            editor: Editor::default(),
            finished: false,
        };
        session.refresh_prompt();
        session
    }

    /// Uses the same session loop for real terminals and scripted input.
    pub fn run(&mut self, backend: &mut impl ConsoleBackend) -> io::Result<()> {
        backend.present(self.buffer())?;
        while !self.finished {
            let Some(key) = backend.read_key(None)? else {
                break;
            };
            self.handle_key(key);
            backend.present(self.buffer())?;
        }
        Ok(())
    }

    pub fn buffer(&self) -> &ScreenBuffer {
        &self.screen.buffer
    }

    fn handle_key(&mut self, key: KeyEvent) {
        match key {
            KeyEvent {
                code: KeyCode::Char('c' | 'C'),
                modifiers,
            } if modifiers.ctrl && !modifiers.alt => self.finish(),
            KeyEvent {
                code: KeyCode::Enter,
                modifiers,
            } if !modifiers.ctrl && !modifiers.alt => {
                let line = self.editor.submit();
                self.screen.echo(&line);
                if !line.trim().is_empty() {
                    let result = Command::parse(&line).and_then(|command| self.execute(command));
                    if let Err(error) = result {
                        self.screen.line(&error);
                    }
                }
            }
            _ => self.editor.edit(key),
        }
        self.refresh_prompt();
    }

    fn finish(&mut self) {
        self.finished = true;
        self.screen.buffer.set_cursor_visible(false);
    }

    fn refresh_prompt(&mut self) {
        if !self.finished {
            self.screen.prompt(&self.editor);
        }
        if self.screen.status_enabled() {
            let status = if let Some(OpenTable { alias, area, .. }) = &self.table {
                let cursor = area.cursor();
                let position = if cursor.eof {
                    "EOF".to_owned()
                } else {
                    cursor.recno.to_string()
                };
                let deleted = if cursor.deleted { "  Del" } else { "" };
                let alias: String = alias.chars().take(24).collect();
                format!(
                    "{alias}  Rec: {position}/{}{deleted}",
                    area.table().record_count()
                )
            } else {
                NO_TABLE.to_owned()
            };
            self.screen
                .write_status(&format!("{status}  DELETED {}", on_off(self.hide_deleted)));
        }
    }

    fn execute(&mut self, command: Command<'_>) -> Result<(), String> {
        match command {
            Command::Use(name) => self.use_table(name)?,
            Command::Navigate(Navigation::SetDeleted(enabled)) => {
                if let Some(table) = &mut self.table {
                    table
                        .area
                        .execute(Navigation::SetDeleted(enabled))
                        .map_err(|error| error.to_string())?;
                }
                self.hide_deleted = enabled;
            }
            Command::Navigate(movement) => {
                self.area_mut()?
                    .execute(movement)
                    .map_err(|error| error.to_string())?;
            }
            Command::SetStatus(enabled) => self.screen.set_status(enabled),
            Command::SetHeading(enabled) => self.heading = enabled,
            Command::List { scope, off, filter } => self.list(scope, off, filter)?,
            Command::Structure => self.structure()?,
            Command::Status => self.status(),
            Command::Locate(source) => {
                let area = self.area()?;
                let expression = Expression::parse(source, area.table().fields())?;
                let record = find(area, 0, &expression)?;
                self.place_locate(record)?;
                self.locate = Some(expression);
            }
            Command::Continue => {
                let area = self.area()?;
                let expression = self.locate.as_ref().ok_or("No LOCATE in effect")?;
                let record = find(area, area.cursor().recno, expression)?;
                self.place_locate(record)?;
            }
            Command::Count(filter) => self.count(filter)?,
            Command::Print(source) => self.print(source)?,
            Command::Dir => self.dir()?,
            Command::Clear => self.screen.clear(),
            Command::Help => {
                for line in HELP {
                    self.screen.line(line);
                }
            }
            Command::Quit => self.finish(),
        }
        Ok(())
    }

    fn area(&self) -> Result<&WorkArea<'static, 'static>, &'static str> {
        self.table.as_ref().map(|table| &table.area).ok_or(NO_TABLE)
    }

    fn area_mut(&mut self) -> Result<&mut WorkArea<'static, 'static>, &'static str> {
        self.table
            .as_mut()
            .map(|table| &mut table.area)
            .ok_or(NO_TABLE)
    }

    fn use_table(&mut self, name: Option<&str>) -> Result<(), String> {
        let table = if let Some(name) = name {
            let table_error = |error: &dyn std::error::Error| format!("Cannot USE {name}: {error}");
            let path =
                files::table_path(&self.directory, name).map_err(|error| table_error(&error))?;
            let bytes = read_input(&path, MAX_FILE_BYTES).map_err(|error| table_error(&error))?;
            let table = Table::parse_owned(bytes).map_err(|error| table_error(&error))?;
            let alias = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_uppercase();
            Some(OpenTable {
                path,
                alias,
                area: WorkArea::from_owned(table, self.hide_deleted),
            })
        } else {
            None
        };
        self.table = table;
        self.locate = None;
        Ok(())
    }

    fn list(&mut self, scope: Scope, off: bool, filter: Option<&str>) -> Result<(), &'static str> {
        let OpenTable { area, .. } = self.table.as_mut().ok_or(NO_TABLE)?;
        let table = area.table();
        let filter = filter
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let count = table.record_count();
        let cursor = area.cursor();
        let (start, limit, physical) = match scope {
            Scope::All => (1, usize::MAX, false),
            Scope::Next(limit) => (cursor.recno, limit, false),
            Scope::Current if cursor.eof => return Err("End of file encountered"),
            Scope::Current => (cursor.recno, 1, true),
            Scope::Record(number) if number == 0 || number > count => {
                return Err("Record is out of range");
            }
            Scope::Record(number) => (number, 1, true),
        };
        if self.heading {
            self.screen.line(&heading(table.fields(), off));
        }
        let mut last_displayed = None;
        let mut displayed = 0;
        let records = table
            .records()
            .skip(start - 1)
            .filter(|record| physical || area.is_visible(record))
            .take(limit);
        for record in records {
            if matches_filter(filter.as_ref(), &record, count)? {
                self.screen.line(&row(table.fields(), &record, off));
                displayed += 1;
                last_displayed = Some(record.number());
            }
        }

        match scope {
            Scope::All => area.move_to_eof(),
            Scope::Next(limit) if displayed < limit => area.move_to_eof(),
            Scope::Next(_) | Scope::Record(_) => {
                if let Some(number) = last_displayed {
                    area.execute(Navigation::Go(number))
                        .expect("displayed record exists");
                }
            }
            Scope::Current => {}
        }
        Ok(())
    }

    fn structure(&mut self) -> Result<(), &'static str> {
        let OpenTable { path, area, .. } = self.table.as_ref().ok_or(NO_TABLE)?;
        let table = area.table();
        self.screen
            .line(&format!("Structure for database: {}", file_name(path)));
        self.screen
            .line(&format!("Number of records: {}", table.record_count()));
        self.screen
            .line("Field  Field Name  Type        Width  Dec");
        for (index, field) in table.fields().iter().enumerate() {
            let kind = match field.kind() {
                FieldType::Character => "Character",
                FieldType::Numeric => "Numeric",
                FieldType::Logical => "Logical",
                FieldType::Date => "Date",
            };
            self.screen.line(&format!(
                "{:>5}  {:<10}  {kind:<9}  {:>5}  {:>3}",
                index + 1,
                field.name(),
                field.width(),
                field.decimals()
            ));
        }
        Ok(())
    }

    fn status(&mut self) {
        self.screen.line("Work area: 1");
        if let Some(OpenTable { path, area, .. }) = &self.table {
            let Cursor {
                recno, bof, eof, ..
            } = area.cursor();
            self.screen.line(&format!("Table: {}", file_name(path)));
            self.screen.line(&format!(
                "RECNO(): {recno}  BOF(): {}  EOF(): {}",
                logical(bof),
                logical(eof),
            ));
        } else {
            self.screen.line(NO_TABLE);
        }
        self.screen
            .line(&format!("SET DELETED: {}", on_off(self.hide_deleted)));
        self.screen.line(&format!(
            "SET STATUS: {}",
            on_off(self.screen.status_enabled())
        ));
    }

    fn place_locate(&mut self, record: Option<usize>) -> Result<(), String> {
        let area = self.area_mut()?;
        if let Some(number) = record {
            area.execute(Navigation::Go(number))
                .map_err(|error| error.to_string())?;
            self.screen.line(&format!("Record: {number}"));
        } else {
            area.move_to_eof();
            self.screen.line("No record found");
        }
        Ok(())
    }

    fn count(&mut self, filter: Option<&str>) -> Result<(), &'static str> {
        let area = self.area()?;
        let table = area.table();
        let count = table.record_count();
        let filter = filter
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let mut matches = 0;
        for record in table.records().filter(|record| area.is_visible(record)) {
            if matches_filter(filter.as_ref(), &record, count)? {
                matches += 1;
            }
        }
        self.screen.line(&format!("{matches} records"));
        Ok(())
    }

    fn print(&mut self, source: &str) -> Result<(), &'static str> {
        let area = self.area().ok();
        let record = area.and_then(WorkArea::current);
        let fields = area.map_or(&[][..], |area| area.table().fields());
        let value = Expression::parse(source, fields)?.evaluate(&Context {
            record: record.as_ref(),
            cursor: area.map(WorkArea::cursor),
            count: area.map_or(0, |area| area.table().record_count()),
        })?;
        self.screen.line(&value.to_string());
        Ok(())
    }

    fn dir(&mut self) -> Result<(), String> {
        let entries = files::tables(&self.directory)
            .map_err(|error| format!("Cannot read directory: {error}"))?;
        if entries.is_empty() {
            self.screen.line("No DBF files found");
            return Ok(());
        }
        self.screen
            .line("Table                       Records        Bytes");
        for entry in entries {
            let count = entry
                .records
                .map_or_else(|| "?".to_owned(), |count| count.to_string());
            self.screen.line(&format!(
                "{:<25}  {count:>7}  {:>11}",
                entry.name, entry.bytes
            ));
        }
        Ok(())
    }
}

fn find(
    area: &WorkArea<'_, '_>,
    skip: usize,
    expression: &Expression,
) -> Result<Option<usize>, &'static str> {
    let table = area.table();
    for record in table
        .records()
        .skip(skip)
        .filter(|record| area.is_visible(record))
    {
        if matches_filter(Some(expression), &record, table.record_count())? {
            return Ok(Some(record.number()));
        }
    }
    Ok(None)
}

fn matches_filter(
    filter: Option<&Expression>,
    record: &Record<'_>,
    count: usize,
) -> Result<bool, &'static str> {
    let Some(filter) = filter else {
        return Ok(true);
    };
    filter
        .evaluate(&Context {
            record: Some(record),
            cursor: Some(Cursor {
                recno: record.number(),
                bof: false,
                eof: false,
                deleted: record.deleted(),
            }),
            count,
        })?
        .logical()
}

fn heading(fields: &[Field], off: bool) -> String {
    let mut output = String::from(if off { "  " } else { "Record#  " });
    for field in fields {
        let width = column_width(field);
        write!(output, "{:<width$} ", field.name()).expect("write to string");
    }
    output
}

fn row(fields: &[Field], record: &Record<'_>, off: bool) -> String {
    let marker = if record.deleted() { '*' } else { ' ' };
    let mut output = if off {
        format!("{marker} ")
    } else {
        format!("{:>7}{marker} ", record.number())
    };
    for (field, bytes) in fields.iter().zip(record.values()) {
        let width = column_width(field);
        let value = decode_field(bytes);
        if field.kind() == FieldType::Numeric {
            write!(output, "{value:>width$} ").expect("write to string");
        } else {
            write!(output, "{value:<width$} ").expect("write to string");
        }
    }
    output
}

fn column_width(field: &Field) -> usize {
    field.name().len().max(field.width())
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn on_off(enabled: bool) -> &'static str {
    if enabled { "ON" } else { "OFF" }
}

fn logical(value: bool) -> &'static str {
    if value { ".T." } else { ".F." }
}

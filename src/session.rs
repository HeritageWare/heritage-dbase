//! DOS dBASE III 1.00 dot-prompt profile.

mod command;
mod expression;
mod files;
mod fullscreen;
mod index;
mod program;
mod screen;
mod write;

use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};

use heritage_dos_console::{ConsoleBackend, KeyCode, KeyEvent, ScreenBuffer};

use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Record, Table};
use crate::read_input;
use crate::runtime::dbase3::{Command as Navigation, Cursor, WorkArea};
use command::{Command, Scope};
use expression::{Context, Expression, Value, decode_field};
use fullscreen::{Action, FullScreen, RecordMode};
use program::Operation;
use screen::{Editor, Screen};
use write::ActiveIndex;

const NO_TABLE: &str = "No database in use";
const HELP: &[&str] = &[
    "USE [table[.dbf]]   GO TOP | BOTTOM | n   GOTO n   SKIP [n]",
    "SET DELETED | STATUS | HEADING ON | OFF",
    "LIST [OFF] [FOR expr]   DISPLAY [ALL | NEXT n | RECORD n] [OFF]",
    "DISPLAY STRUCTURE   LIST STRUCTURE   DISPLAY STATUS",
    "LOCATE FOR expr   CONTINUE   COUNT [FOR expr]   ? expr",
    "CREATE table   APPEND [BLANK]   EDIT [n]   BROWSE",
    "DELETE | RECALL [RECORD n | ALL | FOR expr]   PACK",
    "REPLACE field WITH expr [FOR expr]",
    "INDEX ON expr TO file   USE table INDEX file   SET INDEX TO [file]",
    "SEEK expr   ? FOUND()   MODIFY COMMAND file   DO file",
    "DIR   CLEAR   HELP   QUIT",
];

struct OpenTable {
    path: PathBuf,
    alias: String,
    area: WorkArea<'static, 'static>,
    index: Option<ActiveIndex>,
}

/// A session with one active work area and a DOS console.
pub struct Session {
    directory: PathBuf,
    table: Option<OpenTable>,
    locate: Option<Expression>,
    found: bool,
    fullscreen: Option<FullScreen>,
    programs: Vec<program::Program>,
    program_steps: usize,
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
            found: false,
            fullscreen: None,
            programs: Vec::new(),
            program_steps: 0,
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
        self.fullscreen
            .as_ref()
            .map_or(&self.screen.buffer, |screen| &screen.buffer)
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.ctrl && !key.modifiers.alt && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.fullscreen = None;
            self.finish();
        } else if let Some(mut screen) = self.fullscreen.take() {
            match screen.key(key, self.area().ok()) {
                Action::Stay => self.fullscreen = Some(screen),
                Action::Cancel => self.place_record_editor(&screen.editor),
                Action::Save => match self.save_fullscreen(&screen.editor) {
                    Ok(()) => self.place_record_editor(&screen.editor),
                    Err(error) => {
                        screen.error = Some(error);
                        self.fullscreen = Some(screen);
                    }
                },
            }
        } else if key.code == KeyCode::Enter && !key.modifiers.ctrl && !key.modifiers.alt {
            let line = self.editor.submit();
            self.screen.echo(&line);
            if !line.trim().is_empty()
                && let Err(error) = self.dispatch(&line)
            {
                self.screen.line(&error);
            }
        } else {
            self.editor.edit(key);
        }
        self.run_programs();
        self.refresh_prompt();
    }

    fn finish(&mut self) {
        self.finished = true;
        self.screen.buffer.set_cursor_visible(false);
    }

    fn refresh_prompt(&mut self) {
        if let Some(screen) = &mut self.fullscreen {
            screen.draw(self.table.as_ref().map(|table| &table.area));
            return;
        }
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

    fn dispatch(&mut self, line: &str) -> Result<(), String> {
        self.execute(Command::parse(line)?)
    }

    fn execute(&mut self, command: Command<'_>) -> Result<(), String> {
        match command {
            Command::Use(name) => self.use_table(name)?,
            Command::Create(name) => self.create(name)?,
            Command::Append { blank: true } => self.append_blank()?,
            Command::Append { blank: false } => self.open_records(RecordMode::Append, None)?,
            Command::Edit(number) => self.open_records(RecordMode::Edit, number)?,
            Command::Browse => self.open_records(RecordMode::Browse, None)?,
            Command::Mark {
                deleted,
                scope,
                filter,
            } => self.mark(deleted, scope, filter)?,
            Command::Replace {
                field,
                value,
                filter,
            } => self.replace(field, value, filter)?,
            Command::Pack => self.pack()?,
            Command::Index { expression, file } => self.create_index(expression, file)?,
            Command::SetIndex(name) => self.set_index(name)?,
            Command::Seek(value) => self.seek(value)?,
            Command::Modify(name) => self.modify(name)?,
            Command::Do(name) => self.open_program(name)?,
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
                let record = find(area, 0, &expression, self.found)?;
                self.place_locate(record)?;
                self.locate = Some(expression);
            }
            Command::Continue => {
                let area = self.area()?;
                let expression = self.locate.as_ref().ok_or("No LOCATE in effect")?;
                let record = find(
                    area,
                    area.rank(area.cursor().recno) + 1,
                    expression,
                    self.found,
                )?;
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

    fn use_table(&mut self, name: Option<(&str, Option<&str>)>) -> Result<(), String> {
        let table = if let Some((name, index)) = name {
            let table_error = |error: &dyn std::error::Error| format!("Cannot USE {name}: {error}");
            let path =
                files::table_path(&self.directory, name).map_err(|error| table_error(&error))?;
            let bytes = read_input(&path, MAX_FILE_BYTES).map_err(|error| table_error(&error))?;
            let table = Table::parse_owned(bytes).map_err(|error| table_error(&error))?;
            let index = index
                .map(|name| ActiveIndex::read(&self.directory, name, &table))
                .transpose()?;
            let mut open = OpenTable::new(path, table, self.hide_deleted);
            open.attach(index);
            Some(open)
        } else {
            None
        };
        self.table = table;
        self.reset_search();
        Ok(())
    }

    fn reset_search(&mut self) {
        self.locate = None;
        self.found = false;
    }

    fn open_program(&mut self, name: &str) -> Result<(), String> {
        if self.programs.len() >= program::MAX_DEPTH {
            return Err("PRG nesting limit exceeded".into());
        }
        let path = files::named_path(&self.directory, name, "prg")
            .and_then(|path| files::resolve(&path))
            .map_err(|error| format!("Cannot DO {name}: {error}"))?;
        let bytes = read_input(&path, fullscreen::MAX_PROGRAM_BYTES)
            .map_err(|error| format!("Cannot DO {name}: {error}"))?;
        let program = program::Program::compile(path, &fullscreen::program_text(&bytes))?;
        if self.programs.is_empty() {
            self.program_steps = 0;
        }
        self.programs.push(program);
        Ok(())
    }

    fn run_programs(&mut self) {
        while !self.finished && self.fullscreen.is_none() {
            let Some(frame) = self.programs.last_mut() else {
                break;
            };
            let Some((line, operation)) = frame.step() else {
                self.programs.pop();
                continue;
            };
            let depth = self.programs.len();
            self.program_steps += 1;
            let result = if self.program_steps > program::MAX_STEPS {
                Err("PRG instruction limit exceeded".into())
            } else {
                self.execute_operation(operation)
            };
            if let Err(error) = result {
                let path = &self.programs[depth - 1].path;
                let file = file_name(path);
                self.screen.line(&format!("{file}:{line}: {error}"));
                self.programs.clear();
            }
        }
    }

    fn execute_operation(&mut self, op: Operation) -> Result<(), String> {
        match op {
            Operation::Command(command) => self.dispatch(&command),
            Operation::Test {
                expression,
                otherwise,
            } => {
                if !self.evaluate(&expression)?.logical()? {
                    self.programs.last_mut().expect("active PRG").next = otherwise;
                }
                Ok(())
            }
            Operation::Jump(target) => {
                self.programs.last_mut().expect("active PRG").next = target;
                Ok(())
            }
        }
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
            Scope::All => (0, usize::MAX, false),
            Scope::Next(limit) => (area.rank(cursor.recno), limit, false),
            Scope::Current if cursor.eof => return Err("End of file encountered"),
            Scope::Current => (area.rank(cursor.recno), 1, true),
            Scope::Record(number) if number == 0 || number > count => {
                return Err("Record is out of range");
            }
            Scope::Record(number) => (area.rank(number), 1, true),
        };
        if self.heading {
            self.screen.line(&heading(table.fields(), off));
        }
        let mut last_displayed = None;
        let mut displayed = 0;
        let records = area
            .ordered_records()
            .skip(start)
            .filter(|record| physical || area.is_visible(record))
            .take(limit);
        for record in records {
            if matches_filter(filter.as_ref(), &record, count, self.found)? {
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
        self.found = record.is_some();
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
            if matches_filter(filter.as_ref(), &record, count, self.found)? {
                matches += 1;
            }
        }
        self.screen.line(&format!("{matches} records"));
        Ok(())
    }

    fn print(&mut self, source: &str) -> Result<(), &'static str> {
        let value = self.evaluate(source)?;
        self.screen.line(&value.to_string());
        Ok(())
    }

    fn evaluate(&self, source: &str) -> Result<Value, &'static str> {
        let area = self.area().ok();
        let record = area.and_then(WorkArea::current);
        let fields = area.map_or(&[][..], |area| area.table().fields());
        Expression::parse(source, fields)?.evaluate(&Context {
            record: record.as_ref(),
            cursor: area.map(WorkArea::cursor),
            count: area.map_or(0, |area| area.table().record_count()),
            found: self.found,
        })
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
    found: bool,
) -> Result<Option<usize>, &'static str> {
    let table = area.table();
    for record in area
        .ordered_records()
        .skip(skip)
        .filter(|record| area.is_visible(record))
    {
        if matches_filter(Some(expression), &record, table.record_count(), found)? {
            return Ok(Some(record.number()));
        }
    }
    Ok(None)
}

fn matches_filter(
    filter: Option<&Expression>,
    record: &Record<'_>,
    count: usize,
    found: bool,
) -> Result<bool, &'static str> {
    let Some(filter) = filter else {
        return Ok(true);
    };
    filter
        .evaluate(&record_context(record, count, found))?
        .logical()
}

fn record_context<'a, 'data>(
    record: &'a Record<'data>,
    count: usize,
    found: bool,
) -> Context<'a, 'data> {
    Context {
        record: Some(record),
        cursor: Some(Cursor {
            recno: record.number(),
            bof: false,
            eof: false,
            deleted: record.deleted(),
        }),
        count,
        found,
    }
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

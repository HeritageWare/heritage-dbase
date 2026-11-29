//! DOS dBASE II and dBASE III 1.00 dot-prompt sessions.

mod assist;
mod command;
mod data;
mod expression;
mod files;
mod fullscreen;
mod functions;
mod index;
mod input;
mod label;
mod program;
mod relation;
mod report;
mod screen;
mod transfer;
mod update;
mod write;

use std::collections::HashMap;
use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use heritage_dos_console::{ConsoleBackend, KeyCode, KeyEvent, ScreenBuffer};

use crate::dbf::dbase2;
use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Record, Table};
use crate::read_input;
use crate::runtime::dbase3::{Command as Navigation, Cursor, Position, WorkArea};
use assist::Assist;
use command::{Command, Scope};
use data::scope_bounds;
use expression::{Context, Expression, Value, decode_field, display_field, field_value};
use fullscreen::{Action, FullScreen, RecordMode};
use program::Operation;
use relation::Relation;
use screen::{Editor, Screen};
use write::ActiveIndex;

const NO_TABLE: &str = "No database in use";
const HELP: &[&str] = &[
    "USE [table[.dbf]]   GO TOP | BOTTOM | n   GOTO n   SKIP [n]",
    "SET DELETED | STATUS | HEADING | EXACT | SAFETY ON | OFF",
    "LIST [OFF] [FOR expr]   DISPLAY [ALL | NEXT n | RECORD n] [OFF]",
    "DISPLAY STRUCTURE   LIST STRUCTURE   DISPLAY STATUS",
    "LOCATE FOR expr   CONTINUE   COUNT [FOR expr]   ? expr",
    "CREATE table   APPEND [BLANK]   EDIT [n]   BROWSE",
    "DELETE | RECALL [RECORD n | ALL | FOR expr]   PACK",
    "REPLACE field WITH expr [FOR expr]",
    "UPDATE ON key FROM alias REPLACE field WITH expr [, ...]",
    "INDEX ON expr TO file   USE table INDEX file   SET INDEX TO [file]",
    "SEEK expr   FIND literal   ? FOUND()   MODIFY COMMAND file   DO file",
    "SET FILTER TO [expr]   SUM [exprs] [TO vars]   AVERAGE [exprs] [TO vars]",
    "COPY TO file   APPEND FROM file   SORT TO file ON field   ZAP",
    "COPY STRUCTURE TO file [FIELDS field, ...]",
    "STORE expr TO vars   WAIT [prompt] [TO var]   ACCEPT | INPUT [prompt] TO var",
    "SELECT n | A..J | alias   ? ALIAS()   ASSIST (F2)",
    "SET RELATION TO [expr INTO alias]   CREATE | MODIFY REPORT name",
    "REPORT FORM name [HEADING text] [FOR expr] [PLAIN] [NOEJECT] [TO FILE file]",
    "CREATE | MODIFY LABEL name   LABEL FORM name [scope] [FOR expr]",
    "  [WHILE expr] [SAMPLE] [TO FILE file]",
    "DIR   CLEAR   HELP   QUIT",
];

const DBASE2_HELP: &[&str] = &[
    "CREATE table   USE [table[.dbf]]   APPEND [BLANK]   EDIT [n]   BROWSE",
    "LIST   DISPLAY   DISPLAY STRUCTURE   GO TOP | BOTTOM | n   SKIP [n]",
    "DELETE   RECALL   PACK   ? expr   CLEAR   QUIT",
];

struct OpenTable {
    path: PathBuf,
    dbf_path: PathBuf,
    alias: String,
    area: WorkArea<'static, 'static>,
    index: Option<ActiveIndex>,
    memo_path: Option<PathBuf>,
}

const WORK_AREA_COUNT: usize = 10;

#[derive(Clone, Copy, Default)]
pub enum Profile {
    Dbase2,
    #[default]
    Dbase3,
}

#[derive(Default)]
struct AreaState {
    table: Option<OpenTable>,
    locate: Option<Expression>,
    found: bool,
    relation: Option<Relation>,
    filter: Option<Expression>,
}

/// A DOS session with a selected work area.
pub struct Session {
    directory: PathBuf,
    profile: Profile,
    areas: [AreaState; WORK_AREA_COUNT],
    selected: usize,
    variables: HashMap<String, Arc<Value>>,
    pending_input: Option<input::Pending>,
    assist: Option<Assist>,
    fullscreen: Option<FullScreen>,
    print_output: Option<report::Output>,
    label_sample: Option<label::Sample>,
    programs: Vec<program::Program>,
    program_steps: usize,
    hide_deleted: bool,
    heading: bool,
    exact: bool,
    safety: bool,
    screen: Screen,
    editor: Editor,
    finished: bool,
}

impl Session {
    /// Starts at the dot prompt with the supplied working directory.
    pub fn new(directory: PathBuf) -> Self {
        Self::with_profile(directory, Profile::Dbase3)
    }

    pub fn with_profile(directory: PathBuf, profile: Profile) -> Self {
        let mut screen = Screen::new();
        let name = match profile {
            Profile::Dbase2 => "dBASE II",
            Profile::Dbase3 => "dBASE III 1.00",
        };
        screen.line(&format!("HeritageWare {name}"));
        screen.line(&format!("Profile: {name} (DOS)"));
        screen.line(&format!("Directory: {}", directory.display()));
        let mut session = Self {
            directory,
            profile,
            areas: Default::default(),
            selected: 0,
            variables: HashMap::new(),
            pending_input: None,
            assist: None,
            fullscreen: None,
            print_output: None,
            label_sample: None,
            programs: Vec::new(),
            program_steps: 0,
            hide_deleted: false,
            heading: true,
            exact: matches!(profile, Profile::Dbase2),
            safety: true,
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
            .map(|screen| &screen.buffer)
            .or_else(|| {
                self.label_sample
                    .as_ref()
                    .map(|sample| &sample.preview.buffer)
            })
            .or_else(|| self.print_output.as_ref().map(|output| &output.buffer))
            .or_else(|| self.assist.as_ref().map(|menu| &menu.buffer))
            .unwrap_or(&self.screen.buffer)
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.ctrl && !key.modifiers.alt && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.fullscreen = None;
            self.finish();
        } else if let Some(pending) = self.pending_input.take() {
            self.input_key(pending, key);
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
        } else if let Some(sample) = self.label_sample.take() {
            if let Err(error) = self.label_sample_key(sample, key) {
                self.screen.line(&error);
            }
        } else if let Some(output) = &mut self.print_output {
            if output.key(key) {
                self.print_output = None;
            }
        } else if let Some(menu) = &mut self.assist {
            match menu.key(key) {
                assist::Action::Stay => {}
                assist::Action::Exit => self.assist = None,
                assist::Action::Dispatch(line) => self.submit_line(&line),
            }
        } else if key.code == KeyCode::F(2) && matches!(self.profile, Profile::Dbase3) {
            self.assist = Some(Assist::new());
        } else if key.code == KeyCode::Enter && !key.modifiers.ctrl && !key.modifiers.alt {
            let line = self.editor.submit();
            self.submit_line(&line);
        } else {
            self.editor.edit(key);
        }
        self.run_programs();
        self.refresh_prompt();
    }

    fn submit_line(&mut self, line: &str) {
        self.screen.echo(line);
        if !line.trim().is_empty()
            && let Err(error) = self.dispatch(line)
        {
            self.screen.line(&error);
        }
    }

    fn finish(&mut self) {
        self.assist = None;
        self.print_output = None;
        self.label_sample = None;
        self.pending_input = None;
        self.finished = true;
        self.screen.buffer.set_cursor_visible(false);
    }

    fn refresh_prompt(&mut self) {
        if self.print_output.is_some() || self.label_sample.is_some() {
            return;
        }
        if let Some(screen) = &mut self.fullscreen {
            screen.draw(
                self.areas[self.selected]
                    .table
                    .as_ref()
                    .map(|table| &table.area),
            );
            return;
        }
        if !self.finished {
            if let Some(pending) = &self.pending_input {
                self.screen.input(&pending.editor);
            } else {
                self.screen.prompt(&self.editor);
            }
        }
        if self.screen.status_enabled() {
            let status =
                if let Some(OpenTable { alias, area, .. }) = &self.areas[self.selected].table {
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
        if let Some(menu) = &mut self.assist {
            menu.draw(&self.screen.buffer);
        }
    }

    fn dispatch(&mut self, line: &str) -> Result<(), String> {
        self.execute(Command::parse(line)?)
    }

    fn execute(&mut self, command: Command<'_>) -> Result<(), String> {
        if matches!(self.profile, Profile::Dbase2) && command.requires_dbase3() {
            return Err("Command unavailable in the dBASE II profile".into());
        }
        match command {
            Command::Select(selector) => self.selected = area_number(&self.areas, selector)?,
            Command::Assist => self.assist = Some(Assist::new()),
            Command::Use(name) => self.use_table(name)?,
            Command::Create(name) => self.create(name)?,
            Command::EditReport { name, create } => self.edit_report(name, create)?,
            Command::Report(form) => self.run_report(form)?,
            Command::EditLabel { name, create } => self.edit_label(name, create)?,
            Command::Label(form) => self.run_label(form)?,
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
            Command::Update {
                key,
                alias,
                replacements,
            } => self.update(key, alias, replacements)?,
            Command::Pack => self.pack()?,
            Command::Zap => self.zap()?,
            Command::SetFilter(source) => self.set_filter(source)?,
            Command::Aggregate(request) => self.aggregate(request)?,
            Command::Copy {
                file,
                fields,
                scan,
                format,
            } => self.copy_to(file, fields, scan, format)?,
            Command::CopyStructure { file, fields } => self.copy_structure(file, fields)?,
            Command::AppendFrom {
                file,
                filter,
                format,
            } => self.append_from(file, filter, format)?,
            Command::Sort {
                file,
                field,
                descending,
                filter,
            } => self.sort_to(file, field, descending, filter)?,
            Command::Store(source, names) => {
                let value = Arc::new(self.evaluate(source)?);
                for name in names {
                    self.variables
                        .insert(name.to_ascii_uppercase(), Arc::clone(&value));
                }
            }
            Command::Input(kind, prompt, name) => self.start_input(kind, prompt, name)?,
            Command::Index { expression, file } => self.create_index(expression, file)?,
            Command::SetIndex(name) => self.set_index(name)?,
            Command::SetRelation(relation) => self.set_relation(relation)?,
            Command::Seek(value) => self.seek(value)?,
            Command::Find(value) => self.find_literal(value)?,
            Command::Modify(name) => self.modify(name)?,
            Command::Do(name) => self.open_program(name)?,
            Command::Navigate(Navigation::SetDeleted(enabled)) => {
                for table in self
                    .areas
                    .iter_mut()
                    .filter_map(|state| state.table.as_mut())
                {
                    table
                        .area
                        .execute(Navigation::SetDeleted(enabled))
                        .map_err(|error| error.to_string())?;
                }
                self.hide_deleted = enabled;
                self.sync_relation()?;
            }
            Command::Navigate(movement) => self.navigate(movement)?,
            Command::SetStatus(enabled) => self.screen.set_status(enabled),
            Command::SetHeading(enabled) => self.heading = enabled,
            Command::SetExact(enabled) => self.exact = enabled,
            Command::SetSafety(enabled) => self.safety = enabled,
            Command::List {
                scope,
                off,
                columns,
                filter,
            } => self.list(scope, off, columns, filter)?,
            Command::Structure => self.structure()?,
            Command::Status(selector) => {
                let selected =
                    selector.map_or(Ok(self.selected), |name| area_number(&self.areas, name))?;
                self.status(selected);
            }
            Command::Locate(source) => {
                let area = self.area()?;
                let expression = Expression::parse(source, area.table().fields())?;
                let record = find(area, 0, &expression, self.work())?;
                self.place_locate(record)?;
                self.areas[self.selected].locate = Some(expression);
            }
            Command::Continue => {
                let area = self.area()?;
                let expression = self.areas[self.selected]
                    .locate
                    .as_ref()
                    .ok_or("No LOCATE in effect")?;
                let record = find(
                    area,
                    area.rank(area.cursor().recno) + 1,
                    expression,
                    self.work(),
                )?;
                self.place_locate(record)?;
            }
            Command::Count(filter) => self.count(filter)?,
            Command::Print(source) => self.print(source)?,
            Command::Dir => self.dir()?,
            Command::Clear => self.screen.clear(),
            Command::Help => {
                let help = match self.profile {
                    Profile::Dbase2 => DBASE2_HELP,
                    Profile::Dbase3 => HELP,
                };
                for line in help {
                    self.screen.line(line);
                }
            }
            Command::Quit => self.finish(),
        }
        Ok(())
    }

    fn area(&self) -> Result<&WorkArea<'static, 'static>, &'static str> {
        self.areas[self.selected]
            .table
            .as_ref()
            .map(|table| &table.area)
            .ok_or(NO_TABLE)
    }

    fn area_mut(&mut self) -> Result<&mut WorkArea<'static, 'static>, &'static str> {
        self.areas[self.selected]
            .table
            .as_mut()
            .map(|table| &mut table.area)
            .ok_or(NO_TABLE)
    }

    fn use_table(&mut self, name: Option<(&str, Option<&str>)>) -> Result<(), String> {
        let table = if let Some((name, index)) = name {
            let table_error = |error: &dyn std::error::Error| format!("Cannot USE {name}: {error}");
            let path =
                files::table_path(&self.directory, name).map_err(|error| table_error(&error))?;
            let dbf_path = path.canonicalize().map_err(|error| table_error(&error))?;
            let bytes =
                read_input(&dbf_path, MAX_FILE_BYTES).map_err(|error| table_error(&error))?;
            let mut table = match self.profile {
                Profile::Dbase2 => dbase2::parse_owned(bytes),
                Profile::Dbase3 => Table::parse_owned(bytes),
            }
            .map_err(|error| table_error(&error))?;
            let memo_path = if table.marker() == 0x83 {
                let (path, with_memos) = write::read_memos(&dbf_path, table)
                    .map_err(|error| format!("Cannot USE {name}: {error}"))?;
                table = with_memos;
                Some(path)
            } else {
                None
            };
            let index = index
                .map(|name| ActiveIndex::read(&self.directory, name, &table))
                .transpose()?;
            let mut open = OpenTable::new(path, dbf_path, table, memo_path, self.hide_deleted);
            self.ensure_available(&open)?;
            open.attach(index);
            Some(open)
        } else {
            None
        };
        self.replace_area(table);
        Ok(())
    }

    fn replace_area(&mut self, table: Option<OpenTable>) {
        self.areas[self.selected] = AreaState {
            table,
            ..AreaState::default()
        };
        for area in &mut self.areas {
            if area
                .relation
                .as_ref()
                .is_some_and(|relation| relation.target == self.selected)
            {
                area.relation = None;
            }
        }
    }

    fn ensure_available(&self, open: &OpenTable) -> Result<(), &'static str> {
        if self.areas.iter().enumerate().any(|(number, state)| {
            number != self.selected
                && state.table.as_ref().is_some_and(|table| {
                    table.alias == open.alias || table.dbf_path == open.dbf_path
                })
        }) {
            return Err("Table or alias already in use in another work area");
        }
        Ok(())
    }

    fn reset_search(&mut self) {
        let state = &mut self.areas[self.selected];
        state.locate = None;
        state.found = false;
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
        while !self.finished
            && self.fullscreen.is_none()
            && self.pending_input.is_none()
            && self.print_output.is_none()
            && self.label_sample.is_none()
            && self.assist.is_none()
        {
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
            if let Some(pending) = &mut self.pending_input {
                pending.program_line = Some(line);
            }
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

    fn list(
        &mut self,
        scope: Scope,
        off: bool,
        columns: Option<&str>,
        filter: Option<&str>,
    ) -> Result<(), &'static str> {
        let work = WorkAreas::new(
            &self.areas,
            self.selected,
            &self.variables,
            &self.directory,
            self.exact,
        );
        let area = &work.open().ok_or(NO_TABLE)?.area;
        let table = area.table();
        let columns = columns
            .map(|source| Expression::columns(source, table.fields()))
            .transpose()?;
        let filter = filter
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let (start, limit, physical) = scope_bounds(area, scope)?;
        if self.heading {
            let heading = match &columns {
                Some(columns) => format!(
                    "{}{}",
                    if off { "  " } else { "Record#  " },
                    columns
                        .iter()
                        .map(|(name, _)| *name)
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                None => heading(table.fields(), off),
            };
            self.screen.line(&heading);
        }
        let mut last_displayed = None;
        let mut displayed = 0;
        let mut checked = 0;
        for record in area.ordered_records().skip(start) {
            if checked == limit {
                break;
            }
            let context = work.visible_context(&record, physical)?;
            if physical || context.is_some() {
                checked += 1;
            }
            if let Some(context) = context
                && matches_filter(filter.as_ref(), &context)?
            {
                let row = match &columns {
                    Some(columns) => projected_row(columns, &context, &record, off)?,
                    None => row(table.fields(), &record, off),
                };
                self.screen.line(&row);
                displayed += 1;
                last_displayed = Some(record.number());
            }
        }

        let area = self.area_mut()?;
        match scope {
            Scope::All | Scope::Rest => area.move_to_eof(),
            Scope::Next(limit) if displayed < limit => area.move_to_eof(),
            Scope::Next(_) | Scope::Record(_) => {
                if let Some(number) = last_displayed {
                    area.execute(Navigation::Go(number))
                        .expect("displayed record exists");
                }
            }
            Scope::Current => {}
        }
        self.sync_relation()
    }

    fn structure(&mut self) -> Result<(), &'static str> {
        let OpenTable { path, area, .. } =
            self.areas[self.selected].table.as_ref().ok_or(NO_TABLE)?;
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
                FieldType::Memo => "Memo",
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

    fn status(&mut self, selected: usize) {
        self.screen.line(&format!("Work area: {}", selected + 1));
        if let Some(OpenTable {
            path, alias, area, ..
        }) = &self.areas[selected].table
        {
            let Cursor {
                recno, bof, eof, ..
            } = area.cursor();
            self.screen.line(&format!("Table: {}", file_name(path)));
            if matches!(self.profile, Profile::Dbase3) {
                self.screen.line(&format!("Alias: {alias}"));
            }
            self.screen.line(&format!(
                "RECNO(): {recno}  BOF(): {}  EOF(): {}",
                logical(bof),
                logical(eof),
            ));
            if let Some(relation) = &self.areas[selected].relation {
                let target = self.areas[relation.target]
                    .table
                    .as_ref()
                    .expect("related table");
                self.screen.line(&format!(
                    "SET RELATION TO {} INTO {}",
                    relation.source, target.alias
                ));
            }
        } else {
            self.screen.line(NO_TABLE);
        }
        self.screen
            .line(&format!("SET DELETED: {}", on_off(self.hide_deleted)));
        self.screen.line(&format!(
            "SET STATUS: {}",
            on_off(self.screen.status_enabled())
        ));
        if matches!(self.profile, Profile::Dbase3) {
            self.screen
                .line(&format!("SET EXACT: {}", on_off(self.exact)));
            self.screen
                .line(&format!("SET SAFETY: {}", on_off(self.safety)));
        }
    }

    fn place_locate(&mut self, record: Option<usize>) -> Result<(), String> {
        self.areas[self.selected].found = record.is_some();
        let area = self.area_mut()?;
        if let Some(number) = record {
            area.execute(Navigation::Go(number))
                .map_err(|error| error.to_string())?;
            self.screen.line(&format!("Record: {number}"));
        } else {
            area.move_to_eof();
            self.screen.line("No record found");
        }
        self.sync_relation()?;
        Ok(())
    }

    fn count(&mut self, filter: Option<&str>) -> Result<(), &'static str> {
        let area = self.area()?;
        let table = area.table();
        let work = self.work();
        let filter = filter
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let mut matches = 0;
        for record in table.records() {
            if let Some(context) = work.visible_context(&record, false)?
                && matches_filter(filter.as_ref(), &context)?
            {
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
        let work = self.work();
        let area = work.open().map(|table| &table.area);
        let record = area.and_then(WorkArea::current);
        let fields = area.map_or(&[][..], |area| area.table().fields());
        Expression::parse(source, fields)?.evaluate(&Context {
            record: record.as_ref(),
            cursor: area.map(WorkArea::cursor),
            count: area.map_or(0, |area| area.table().record_count()),
            found: self.areas[self.selected].found,
            work: Some(work),
            type_depth: 0,
        })
    }

    fn work(&self) -> WorkAreas<'_> {
        self.work_in(self.selected)
    }

    fn work_in(&self, selected: usize) -> WorkAreas<'_> {
        WorkAreas::new(
            &self.areas,
            selected,
            &self.variables,
            &self.directory,
            self.exact,
        )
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
    work: WorkAreas<'_>,
) -> Result<Option<usize>, &'static str> {
    for record in area.ordered_records().skip(skip) {
        if let Some(context) = work.visible_context(&record, false)?
            && matches_filter(Some(expression), &context)?
        {
            return Ok(Some(record.number()));
        }
    }
    Ok(None)
}

fn matches_filter(
    filter: Option<&Expression>,
    context: &Context<'_, '_>,
) -> Result<bool, &'static str> {
    match filter {
        Some(filter) => filter.evaluate(context)?.logical(),
        None => Ok(true),
    }
}

#[derive(Clone, Copy)]
struct WorkAreas<'a> {
    areas: &'a [AreaState; WORK_AREA_COUNT],
    selected: usize,
    positions: [Option<Position>; WORK_AREA_COUNT],
    variables: &'a HashMap<String, Arc<Value>>,
    directory: &'a Path,
    exact: bool,
}

impl<'a> WorkAreas<'a> {
    fn new(
        areas: &'a [AreaState; WORK_AREA_COUNT],
        selected: usize,
        variables: &'a HashMap<String, Arc<Value>>,
        directory: &'a Path,
        exact: bool,
    ) -> Self {
        Self {
            areas,
            selected,
            positions: [None; WORK_AREA_COUNT],
            variables,
            directory,
            exact,
        }
    }

    fn open(self) -> Option<&'a OpenTable> {
        self.areas[self.selected].table.as_ref()
    }

    fn alias(self) -> &'a str {
        self.open().map_or("", |table| &table.alias)
    }

    fn qualified_field(
        self,
        alias: &str,
        name: &str,
    ) -> Result<(usize, usize, &'a Field), &'static str> {
        let selected = area_number(self.areas, alias)?;
        let table = self.areas[selected].table.as_ref().ok_or(NO_TABLE)?;
        let (index, field) = table
            .area
            .table()
            .fields()
            .iter()
            .enumerate()
            .find(|(_, field)| field.name().eq_ignore_ascii_case(name))
            .ok_or("Variable not found")?;
        Ok((selected, index, field))
    }

    fn qualified(
        self,
        alias: &str,
        name: &str,
        record: Option<&Record<'_>>,
    ) -> Result<Value, &'static str> {
        let (selected, index, field) = self.qualified_field(alias, name)?;
        if selected == self.selected {
            field_value(
                field.kind(),
                record.ok_or("End of file encountered")?,
                index,
            )
        } else {
            let table = self.areas[selected]
                .table
                .as_ref()
                .expect("qualified field has a table");
            let record = match self.positions[selected] {
                Some(Position::Record(number)) => table.area.table().record(number),
                Some(_) => None,
                None => table.area.current(),
            };
            match record {
                Some(record) => field_value(field.kind(), &record, index),
                None if self.related_areas().any(|target| target == selected) => {
                    Ok(match field.kind() {
                        FieldType::Numeric => Value::Number(0.0),
                        FieldType::Logical => Value::Logical(false),
                        FieldType::Date => Value::Date(Default::default()),
                        _ => Value::Text(String::new()),
                    })
                }
                None => Err("End of file encountered"),
            }
        }
    }

    fn record_context<'record, 'data>(
        self,
        record: &'record Record<'data>,
    ) -> Context<'record, 'data>
    where
        'a: 'record,
    {
        Context {
            record: Some(record),
            cursor: Some(Cursor {
                recno: record.number(),
                bof: false,
                eof: false,
                deleted: record.deleted(),
            }),
            count: self
                .open()
                .expect("record has a work area")
                .area
                .table()
                .record_count(),
            found: self.areas[self.selected].found,
            work: Some(self),
            type_depth: 0,
        }
    }
}

fn area_number(
    areas: &[AreaState; WORK_AREA_COUNT],
    selector: &str,
) -> Result<usize, &'static str> {
    if let Ok(number) = selector.parse::<usize>() {
        return (1..=WORK_AREA_COUNT)
            .contains(&number)
            .then(|| number - 1)
            .ok_or("Invalid work area");
    }
    if let [letter] = selector.as_bytes() {
        let letter = letter.to_ascii_uppercase();
        if (b'A'..=b'J').contains(&letter) {
            return Ok(usize::from(letter - b'A'));
        }
    }
    areas
        .iter()
        .position(|state| {
            state
                .table
                .as_ref()
                .is_some_and(|table| table.alias.eq_ignore_ascii_case(selector))
        })
        .ok_or("Alias not found")
}

fn heading(fields: &[Field], off: bool) -> String {
    let mut output = String::from(if off { "  " } else { "Record#  " });
    for field in fields {
        let width = column_width(field);
        write!(output, "{:<width$} ", field.name()).expect("write to string");
    }
    output
}

fn row_prefix(record: &Record<'_>, off: bool) -> String {
    let marker = if record.deleted() { '*' } else { ' ' };
    if off {
        format!("{marker} ")
    } else {
        format!("{:>7}{marker} ", record.number())
    }
}

fn projected_row(
    columns: &[(&str, Expression)],
    context: &Context<'_, '_>,
    record: &Record<'_>,
    off: bool,
) -> Result<String, &'static str> {
    let mut output = row_prefix(record, off);
    for (name, expression) in columns {
        let value = expression.evaluate(context)?;
        let width = name.chars().count();
        write!(output, "{:<width$} ", value.to_string()).expect("write to string");
    }
    Ok(output)
}

fn row(fields: &[Field], record: &Record<'_>, off: bool) -> String {
    let mut output = row_prefix(record, off);
    for (index, (field, bytes)) in fields.iter().zip(record.values()).enumerate() {
        let width = column_width(field);
        let value = if field.kind() == FieldType::Memo {
            display_field(record, index, field.kind())
        } else {
            decode_field(bytes)
        };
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

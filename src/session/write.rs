//! Dot-prompt writes and coordinated DBF and active NDX updates.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Table, writer};
use crate::read_input;
use crate::runtime::dbase3::{Command as Navigation, WorkArea};

use super::command::Scope;
use super::expression::{Expression, Value};
use super::files::{self, StagedFile};
use super::fullscreen::{self, FullScreen, RecordMode, Records};
use super::index::Index;
use super::{NO_TABLE, OpenTable, Session, matches_filter, record_context};

pub(super) struct ActiveIndex {
    path: PathBuf,
    index: Index,
}

impl ActiveIndex {
    pub fn read(directory: &Path, name: &str, table: &Table<'_>) -> Result<Self, String> {
        let path = files::named_path(directory, name, "ndx")
            .and_then(|path| files::resolve(&path))
            .and_then(fs::canonicalize)
            .map_err(|error| format!("Cannot open {name}: {error}"))?;
        let bytes = read_input(&path, MAX_FILE_BYTES).map_err(|error| error.to_string())?;
        let index = Index::read(table, bytes)?;
        Ok(Self { path, index })
    }
}

impl OpenTable {
    pub(super) fn new(path: PathBuf, table: Table<'static>, hide_deleted: bool) -> Self {
        let alias = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_uppercase();
        Self {
            path,
            alias,
            area: WorkArea::from_owned(table, hide_deleted),
            index: None,
        }
    }

    pub(super) fn attach(&mut self, index: Option<ActiveIndex>) {
        self.area
            .set_order(index.as_ref().map(|active| active.index.order()));
        if index.is_some() {
            self.area
                .execute(Navigation::Top)
                .expect("GO TOP cannot fail");
        }
        self.index = index;
    }
}

impl Session {
    pub(super) fn create(&mut self, name: &str) -> Result<(), String> {
        let path = files::named_path(&self.directory, name, "dbf").map_err(io_error)?;
        ensure_new(&path).map_err(io_error)?;
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Create(
            fullscreen::Structure::new(path),
        )));
        Ok(())
    }

    pub(super) fn save_fullscreen(&mut self, editor: &fullscreen::Editor) -> Result<(), String> {
        match editor {
            fullscreen::Editor::Create(structure) => {
                let table = writer::create(&structure.fields()?)?;
                ensure_new(&structure.path).map_err(io_error)?;
                StagedFile::new(&structure.path, table.bytes())
                    .and_then(|file| file.create())
                    .map_err(io_error)?;
                self.table = Some(OpenTable::new(
                    structure.path.clone(),
                    table,
                    self.hide_deleted,
                ));
                self.locate = None;
                self.found = false;
                Ok(())
            }
            fullscreen::Editor::Records(records) => self.save_records(records),
            fullscreen::Editor::Program(program) => {
                let bytes = program.bytes()?;
                let staged = StagedFile::new(&program.path, &bytes).map_err(io_error)?;
                if let Some(original) = &program.original {
                    let _lock =
                        lock_snapshot(&program.path, original, fullscreen::MAX_PROGRAM_BYTES)
                            .map_err(io_error)?;
                    staged.replace().map_err(io_error)
                } else {
                    ensure_new(&program.path).map_err(io_error)?;
                    staged.create().map_err(io_error)
                }
            }
        }
    }

    pub(super) fn open_records(
        &mut self,
        mode: RecordMode,
        number: Option<usize>,
    ) -> Result<(), String> {
        let area = self.area()?;
        let table = area.table();
        let cursor = area.cursor();
        let position = match mode {
            RecordMode::Append => Some(table.record_count() + 1),
            RecordMode::Edit => Some(current_record(area, number)?),
            RecordMode::Browse => {
                if cursor.eof {
                    area.ordered_records()
                        .find(|record| area.is_visible(record))
                        .map(|record| record.number())
                } else {
                    Some(cursor.recno)
                }
            }
        };
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Records(Records::new(
            mode, position,
        ))));
        Ok(())
    }

    pub(super) fn place_record_editor(&mut self, editor: &fullscreen::Editor) {
        if let fullscreen::Editor::Records(records) = editor
            && records.mode != RecordMode::Append
            && let Some(number) = records.position
            && let Ok(area) = self.area_mut()
        {
            area.execute(Navigation::Go(number))
                .expect("selected record exists");
        }
    }

    pub(super) fn append_blank(&mut self) -> Result<(), String> {
        let mut edit = writer::Edit::new(self.area()?.table());
        let number = edit.append()?;
        self.commit(edit, Some(number))
    }

    fn save_records(&mut self, records: &Records) -> Result<(), String> {
        if records.mode != RecordMode::Append
            && !records.drafts.values().any(fullscreen::Draft::is_dirty)
        {
            return Ok(());
        }
        let table = self.area()?.table();
        let mut edit = writer::Edit::new(table);
        if records.mode == RecordMode::Append {
            edit.append()?;
        }
        for (&number, draft) in &records.drafts {
            for (index, text) in draft.fields() {
                let field = &table.fields()[index];
                let bytes = writer::format_field(field, &text)
                    .map_err(|error| format!("Record {number}, {}: {error}", field.name()))?;
                edit.field(number, field, &bytes);
            }
            if let Some(deleted) = draft.deleted {
                edit.mark(number, deleted);
            }
        }
        self.commit(edit, records.position)
    }

    pub(super) fn mark(
        &mut self,
        deleted: bool,
        scope: Scope,
        source: Option<&str>,
    ) -> Result<(), String> {
        let area = self.area()?;
        let table = area.table();
        let filter = source
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let mut edit = None;
        match scope {
            Scope::Current | Scope::Record(_) => {
                let number = match scope {
                    Scope::Record(number) => Some(number),
                    _ => None,
                };
                let number = current_record(area, number)?;
                if table.record(number).expect("validated record").deleted() != deleted {
                    edit.get_or_insert_with(|| writer::Edit::new(table))
                        .mark(number, deleted);
                }
            }
            Scope::All => {
                for record in area
                    .ordered_records()
                    .filter(|record| record.deleted() != deleted)
                {
                    if matches_filter(filter.as_ref(), &record, table.record_count(), self.found)? {
                        edit.get_or_insert_with(|| writer::Edit::new(table))
                            .mark(record.number(), deleted);
                    }
                }
            }
            Scope::Next(_) => unreachable!("mark command scope"),
        }
        let recno = area.cursor().recno;
        if let Some(edit) = edit {
            self.commit(edit, Some(recno))?;
        }
        Ok(())
    }

    pub(super) fn replace(
        &mut self,
        name: &str,
        source: &str,
        filter: Option<&str>,
    ) -> Result<(), String> {
        let area = self.area()?;
        let table = area.table();
        let field = table
            .fields()
            .iter()
            .find(|field| field.name().eq_ignore_ascii_case(name))
            .ok_or("Variable not found")?;
        let value = Expression::parse(source, table.fields())?;
        let filter = filter
            .map(|source| Expression::parse(source, table.fields()))
            .transpose()?;
        let mut edit = None;
        let cursor = area.cursor();
        if let Some(filter) = &filter {
            for record in area
                .ordered_records()
                .filter(|record| area.is_visible(record))
            {
                if matches_filter(Some(filter), &record, table.record_count(), self.found)? {
                    let context = record_context(&record, table.record_count(), self.found);
                    let bytes = replacement(field, value.evaluate(&context)?)?;
                    edit.get_or_insert_with(|| writer::Edit::new(table)).field(
                        record.number(),
                        field,
                        &bytes,
                    );
                }
            }
        } else {
            let record = area.current().ok_or("End of file encountered")?;
            let bytes = replacement(
                field,
                value.evaluate(&record_context(&record, table.record_count(), self.found))?,
            )?;
            edit.get_or_insert_with(|| writer::Edit::new(table)).field(
                record.number(),
                field,
                &bytes,
            );
        }
        if let Some(edit) = edit {
            self.commit(edit, Some(cursor.recno))?;
        }
        Ok(())
    }

    pub(super) fn pack(&mut self) -> Result<(), String> {
        let mut edit = writer::Edit::new(self.area()?.table());
        edit.pack();
        self.commit(edit, None)
    }

    fn commit(&mut self, edit: writer::Edit, position: Option<usize>) -> Result<(), String> {
        let open = self.table.as_mut().ok_or(NO_TABLE)?;
        let new_table = edit.finish()?;
        let dbf_path = fs::canonicalize(&open.path).map_err(io_error)?;
        let _dbf_lock = lock_snapshot(&dbf_path, open.area.table().bytes(), MAX_FILE_BYTES)
            .map_err(io_error)?;
        let dbf = StagedFile::new(&dbf_path, new_table.bytes()).map_err(io_error)?;
        let new_index = if let Some(active) = &open.index {
            let _index_lock = lock_snapshot(&active.path, &active.index.bytes, MAX_FILE_BYTES)
                .map_err(|error| format!("Cannot update NDX: {error}"))?;
            let rebuilt = active.index.rebuild(&new_table)?;
            let ndx = StagedFile::new(&active.path, &rebuilt.bytes).map_err(io_error)?;
            let backup = StagedFile::new(&active.path, &active.index.bytes).map_err(io_error)?;
            ndx.replace().map_err(io_error)?;
            if let Err(error) = dbf.replace() {
                backup
                    .replace()
                    .map_err(|rollback| format!("{error}. Cannot restore NDX: {rollback}"))?;
                return Err(io_error(error));
            }
            Some(ActiveIndex {
                path: active.path.clone(),
                index: rebuilt,
            })
        } else {
            dbf.replace().map_err(io_error)?;
            None
        };
        let packed = position.is_none();
        open.area = WorkArea::from_owned(new_table, self.hide_deleted);
        open.attach(new_index);
        if let Some(number) = position {
            if number <= open.area.table().record_count() {
                open.area
                    .execute(Navigation::Go(number))
                    .expect("preserved physical record");
            } else {
                open.area.move_to_eof();
            }
        }
        if packed {
            self.locate = None;
            self.found = false;
        }
        Ok(())
    }

    pub(super) fn create_index(&mut self, expression: &str, name: &str) -> Result<(), String> {
        let open = self.table.as_mut().ok_or(NO_TABLE)?;
        let dbf_path = fs::canonicalize(&open.path).map_err(io_error)?;
        let _lock = lock_snapshot(&dbf_path, open.area.table().bytes(), MAX_FILE_BYTES)
            .map_err(io_error)?;
        let target = files::named_path(&self.directory, name, "ndx").map_err(io_error)?;
        let (path, exists) = output_path(&target, "ndx").map_err(io_error)?;
        if path == dbf_path {
            return Err("Index file must differ from the table".into());
        }
        let index = Index::build(open.area.table(), expression)?;
        let staged = StagedFile::new(&path, &index.bytes).map_err(io_error)?;
        if exists {
            let _index_lock = lock_file(&path).map_err(io_error)?;
            staged.replace().map_err(io_error)?;
        } else {
            staged.create().map_err(io_error)?;
        }
        open.attach(Some(ActiveIndex { path, index }));
        self.reset_search();
        Ok(())
    }

    pub(super) fn set_index(&mut self, name: Option<&str>) -> Result<(), String> {
        let open = self.table.as_mut().ok_or(NO_TABLE)?;
        let index = name
            .map(|name| ActiveIndex::read(&self.directory, name, open.area.table()))
            .transpose()?;
        open.attach(index);
        self.reset_search();
        Ok(())
    }

    pub(super) fn seek(&mut self, source: &str) -> Result<(), String> {
        let open = self.table.as_ref().ok_or(NO_TABLE)?;
        let active = open.index.as_ref().ok_or("No index in use")?;
        let value = self.evaluate(source)?;
        let found = active.index.seek(value, |number| {
            open.area
                .table()
                .record(number)
                .is_some_and(|record| open.area.is_visible(&record))
        })?;
        self.place_locate(found)
    }

    pub(super) fn modify(&mut self, name: &str) -> Result<(), String> {
        let target = files::named_path(&self.directory, name, "prg").map_err(io_error)?;
        let (path, exists) = output_path(&target, "prg").map_err(io_error)?;
        if !path.starts_with(self.directory.canonicalize().map_err(io_error)?) {
            return Err("Program file must be inside the working directory".into());
        }
        let original = exists
            .then(|| read_input(&path, fullscreen::MAX_PROGRAM_BYTES))
            .transpose()
            .map_err(io_error)?;
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Program(
            fullscreen::Program::new(path, original),
        )));
        Ok(())
    }
}

fn replacement(field: &Field, value: Value) -> Result<Vec<u8>, &'static str> {
    match (field.kind(), value) {
        (FieldType::Character | FieldType::Date, Value::Text(text)) => {
            writer::format_field(field, &text)
        }
        (FieldType::Numeric, Value::Number(value)) => {
            writer::format_field(field, &value.to_string())
        }
        (FieldType::Logical, Value::Logical(value)) => {
            writer::format_field(field, if value { "T" } else { "F" })
        }
        _ => Err("Data type mismatch"),
    }
}

fn current_record(area: &WorkArea<'_, '_>, number: Option<usize>) -> Result<usize, &'static str> {
    if let Some(number) = number {
        if area.table().record(number).is_none() {
            return Err("Record is out of range");
        }
        Ok(number)
    } else {
        area.current()
            .map(|record| record.number())
            .ok_or("End of file encountered")
    }
}

fn output_path(path: &Path, extension: &str) -> io::Result<(PathBuf, bool)> {
    match files::resolve(path) {
        Ok(path) => {
            let path = path.canonicalize()?;
            if !files::has_extension(&path, extension) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("Destination must resolve to a .{extension} file"),
                ));
            }
            Ok((path, true))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .ok_or_else(|| io::Error::other("Missing parent directory"))?;
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::other("Missing file name"))?;
            Ok((parent.canonicalize()?.join(name), false))
        }
        Err(error) => Err(error),
    }
}

fn ensure_new(path: &Path) -> io::Result<()> {
    match files::resolve(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "File already exists",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn lock_file(path: &Path) -> io::Result<File> {
    if !path.metadata()?.is_file() {
        return Err(io::Error::other("Destination must be a regular file"));
    }
    let file = File::open(path)?;
    file.try_lock()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let locked = file.metadata()?;
        let current = path.metadata()?;
        if (locked.dev(), locked.ino()) != (current.dev(), current.ino()) {
            return Err(io::Error::other("File changed since it was opened"));
        }
    }
    Ok(file)
}

fn lock_snapshot(path: &Path, original: &[u8], max_bytes: usize) -> io::Result<File> {
    let file = lock_file(path)?;
    if read_input(path, max_bytes)? != original {
        return Err(io::Error::other("File changed since it was opened"));
    }
    Ok(file)
}

fn io_error(error: io::Error) -> String {
    error.to_string()
}

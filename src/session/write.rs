//! Dot-prompt writes and coordinated DBF and active NDX updates.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use crate::dbf::dbase2;
use crate::dbf::dbase3::{FieldType, MAX_FILE_BYTES, Record, Table, writer};
use crate::read_input;
use crate::runtime::dbase3::{Command as Navigation, WorkArea};

use super::command::{Browse, Scan, Scope};
use super::expression::{Expression, Value};
use super::files::{self, StagedFile};
use super::fullscreen::{self, FullScreen, RecordMode, Records};
use super::index::Index;
use super::transfer::field_indexes;
use super::{NO_TABLE, OpenTable, Profile, Session, area_number, matches_filter};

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
    pub(super) fn new(
        path: PathBuf,
        dbf_path: PathBuf,
        table: Table<'static>,
        memo_path: Option<PathBuf>,
        hide_deleted: bool,
    ) -> Self {
        let alias = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_uppercase();
        Self {
            path,
            dbf_path,
            alias,
            area: WorkArea::from_owned(table, hide_deleted),
            index: None,
            memo_path,
        }
    }

    fn current_path(&self) -> io::Result<&Path> {
        if self.path.canonicalize()? != self.dbf_path {
            return Err(io::Error::other("File changed since it was opened"));
        }
        Ok(&self.dbf_path)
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

    pub(super) fn seek_key(&self, value: Value) -> Result<Option<usize>, &'static str> {
        let active = self.index.as_ref().ok_or("No index in use")?;
        active.index.seek(value, |number| {
            self.area
                .table()
                .record(number)
                .is_some_and(|record| self.area.is_visible(&record))
        })
    }
}

impl Session {
    pub(super) fn publish_database(&self, target: &Path, table: &Table<'_>) -> Result<(), String> {
        let (path, exists) = output_path(target, "dbf").map_err(io_error)?;
        if !exists {
            ensure_new(&path).map_err(io_error)?;
            create_table(&path, table)?;
            return Ok(());
        }
        if self.safety {
            return Err("File already exists".into());
        }
        if self
            .areas
            .iter()
            .filter_map(|state| state.table.as_ref())
            .any(|open| open.dbf_path == path)
        {
            return Err("Destination table is in use".into());
        }
        let _dbf_lock = lock_file(&path, File::try_lock).map_err(io_error)?;
        let dbf = StagedFile::new(&path, table.bytes()).map_err(io_error)?;
        let Some(memo) = table.memo_bytes() else {
            return dbf.replace().map_err(io_error);
        };
        let target = path.with_extension("dbt");
        let (path, exists) = output_path(&target, "dbt").map_err(io_error)?;
        if self
            .areas
            .iter()
            .filter_map(|state| state.table.as_ref())
            .any(|open| open.memo_path.as_ref() == Some(&path))
        {
            return Err("Destination memo file is in use".into());
        }
        if exists {
            let _lock = lock_file(&path, File::try_lock).map_err(io_error)?;
            let original = read_input(&path, MAX_FILE_BYTES).map_err(io_error)?;
            let update = SidecarUpdate::stage(&path, &original, memo).map_err(io_error)?;
            publish_update(&dbf, &[update])
        } else {
            ensure_new(&path).map_err(io_error)?;
            let dbt = StagedFile::new(&path, memo).map_err(io_error)?;
            publish_with_new_memo(&dbt, &path, || dbf.replace())
        }
    }

    pub(super) fn create(&mut self, name: &str) -> Result<(), String> {
        let path = files::named_path(&self.directory, name, "dbf").map_err(io_error)?;
        ensure_new(&path).map_err(io_error)?;
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Create(
            fullscreen::Structure::new(path, self.profile),
        )));
        Ok(())
    }

    pub(super) fn save_fullscreen(&mut self, editor: &fullscreen::Editor) -> Result<(), String> {
        match editor {
            fullscreen::Editor::Create(structure) => {
                let fields = structure.fields()?;
                let table = match self.profile {
                    Profile::Dbase2 => dbase2::create(&fields),
                    Profile::Dbase3 => writer::create(&fields),
                }?;
                let (path, exists) = output_path(&structure.path, "dbf").map_err(io_error)?;
                if exists {
                    return Err("File already exists".into());
                }
                let mut open =
                    OpenTable::new(structure.path.clone(), path, table, None, self.hide_deleted);
                self.ensure_available(&open)?;
                open.memo_path = create_table(&open.dbf_path, open.area.table())?;
                self.replace_area(Some(open));
                Ok(())
            }
            fullscreen::Editor::Report(editor) => self.save_report(editor),
            fullscreen::Editor::Label(editor) => self.save_label(editor),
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

    pub(super) fn open_append(&mut self) -> Result<(), String> {
        let table = self.area()?.table();
        let fields = field_indexes(table, None)?;
        let number = table.record_count() + 1;
        let mode = RecordMode::Append {
            multiple: matches!(self.profile, Profile::Dbase3),
        };
        self.show_records(Records::new(mode, Vec::new(), 0, Some(number), fields));
        Ok(())
    }

    pub(super) fn open_browse(&mut self, options: Browse<'_>) -> Result<(), String> {
        let area = self.area()?;
        let fields = field_indexes(area.table(), options.fields)?;
        let rows = self.visible_editor_rows(area)?;
        let cursor = area.cursor();
        let row = if cursor.eof {
            0
        } else {
            let rank = area.rank(cursor.recno);
            rows.partition_point(|&number| area.rank(number) < rank)
                .min(rows.len().saturating_sub(1))
        };
        let new_record = (!options.noappend && matches!(self.profile, Profile::Dbase3))
            .then(|| area.table().record_count() + 1);
        let mode = RecordMode::Browse {
            nofollow: options.nofollow,
        };
        self.show_records(Records::new(mode, rows, row, new_record, fields));
        Ok(())
    }

    pub(super) fn open_edit(&mut self, number: Option<usize>) -> Result<(), String> {
        let area = self.area()?;
        let current = current_record(area, number)?;
        let fields = field_indexes(area.table(), None)?;
        let mut rows = self.visible_editor_rows(area)?;
        let rank = area.rank(current);
        let row = rows.partition_point(|&number| area.rank(number) < rank);
        if rows.get(row) != Some(&current) {
            rows.insert(row, current);
        }
        self.show_records(Records::new(RecordMode::Edit, rows, row, None, fields));
        Ok(())
    }

    pub(super) fn open_scoped_editor(
        &mut self,
        mode: RecordMode,
        names: Option<Vec<&str>>,
        mut scan: Scan<'_>,
    ) -> Result<(), String> {
        let area = self.area()?;
        let fields = field_indexes(area.table(), names)?;
        let mut rows = Vec::new();
        if let (RecordMode::Edit, Some(Scope::Record(number))) = (mode, scan.scope) {
            rows.push(current_record(area, Some(number))?);
        } else {
            if scan.scope.is_none() && scan.filter.is_none() {
                scan.scope = Some(Scope::Current);
            }
            self.work().scan(&scan, |record, _| {
                rows.push(record.number());
                Ok(())
            })?;
        }
        self.show_records(Records::new(mode, rows, 0, None, fields));
        Ok(())
    }

    fn visible_editor_rows(&self, area: &WorkArea<'_, '_>) -> Result<Vec<usize>, &'static str> {
        if self.areas[self.selected].filter.is_none() {
            return Ok(area
                .ordered_records()
                .filter(|record| area.is_visible(record))
                .map(|record| record.number())
                .collect());
        }
        let mut rows = Vec::new();
        self.work().scan(&Scan::default(), |record, _| {
            rows.push(record.number());
            Ok(())
        })?;
        Ok(rows)
    }

    fn show_records(&mut self, records: Records) {
        self.fullscreen = Some(FullScreen::new(fullscreen::Editor::Records(records)));
    }

    pub(super) fn place_record_editor(&mut self, editor: &fullscreen::Editor) {
        let fullscreen::Editor::Records(records) = editor else {
            return;
        };
        if let Ok(area) = self.area_mut() {
            let position = records
                .position()
                .filter(|&number| number <= area.table().record_count());
            if let Some(number) = position.or_else(|| records.existing_position()) {
                area.execute(Navigation::Go(number))
                    .expect("selected record exists");
            }
        }
        if !matches!(records.mode, RecordMode::Browse { nofollow: true })
            && let Err(error) = self.sync_relation()
        {
            self.screen.line(error);
        }
    }

    pub(super) fn append_blank(&mut self) -> Result<(), String> {
        let mut edit = writer::Edit::new(self.area()?.table());
        let number = edit.append()?;
        self.commit(self.selected, edit, Some(number))
    }

    fn save_records(&mut self, records: &Records) -> Result<(), String> {
        let appended = records.append_number();
        let drafts = records.drafts.iter().filter(|&(number, draft)| {
            draft.is_dirty() && (Some(*number) != records.new_record() || appended.is_some())
        });
        if appended.is_none() && drafts.clone().next().is_none() {
            return Ok(());
        }
        let table = self.area()?.table();
        let mut edit = writer::Edit::new(table);
        if appended.is_some() {
            edit.append()?;
        }
        for (&number, draft) in drafts {
            for (index, text) in draft.fields() {
                let field = &table.fields()[index];
                edit.write_field(number, field, &text)
                    .map_err(|error| format!("Record {number}, {}: {error}", field.name()))?;
            }
            if let Some(deleted) = draft.deleted {
                edit.mark(number, deleted);
            }
        }
        let position = if appended.is_some() {
            records.position()
        } else {
            records.existing_position()
        };
        self.commit(self.selected, edit, position)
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
                    if matches_filter(filter.as_ref(), &self.work().record_context(&record))? {
                        edit.get_or_insert_with(|| writer::Edit::new(table))
                            .mark(record.number(), deleted);
                    }
                }
            }
            Scope::Next(_) | Scope::Rest => unreachable!("mark command scope"),
        }
        let recno = area.cursor().recno;
        if let Some(edit) = edit {
            self.commit(self.selected, edit, Some(recno))?;
        }
        Ok(())
    }

    pub(super) fn replace(
        &mut self,
        name: &str,
        source: &str,
        filter: Option<&str>,
    ) -> Result<(), String> {
        let (selected, name) = if let Some((alias, name)) = name.split_once("->") {
            (area_number(&self.areas, alias)?, name)
        } else {
            (self.selected, name)
        };
        let work = self.work_in(selected);
        let area = &work.open().ok_or(NO_TABLE)?.area;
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
        let mut replace = |record: &Record<'_>| -> Result<(), &'static str> {
            let context = work.record_context(record);
            if matches_filter(filter.as_ref(), &context)? {
                let text = replacement(field.kind(), value.evaluate(&context)?)?;
                edit.get_or_insert_with(|| writer::Edit::new(table))
                    .write_field(record.number(), field, &text)?;
            }
            Ok(())
        };
        if filter.is_some() {
            for record in area
                .ordered_records()
                .filter(|record| area.is_visible(record))
            {
                replace(&record)?;
            }
        } else {
            replace(&area.current().ok_or("End of file encountered")?)?;
        }
        if let Some(edit) = edit {
            self.commit(selected, edit, Some(cursor.recno))?;
        }
        Ok(())
    }

    pub(super) fn pack(&mut self) -> Result<(), String> {
        let table = self.area()?.table();
        let mut edit = writer::Edit::new(table);
        edit.pack(table.fields())?;
        self.commit(self.selected, edit, None)?;
        self.sync_relation()?;
        Ok(())
    }

    pub(super) fn commit(
        &mut self,
        selected: usize,
        edit: writer::Edit,
        position: Option<usize>,
    ) -> Result<(), String> {
        let state = &mut self.areas[selected];
        let open = state.table.as_mut().ok_or(NO_TABLE)?;
        let new_table = edit.finish()?;
        let dbf_path = open.current_path().map_err(io_error)?;
        let _dbf_lock =
            lock_snapshot(dbf_path, open.area.table().bytes(), MAX_FILE_BYTES).map_err(io_error)?;
        let dbf = StagedFile::new(dbf_path, new_table.bytes()).map_err(io_error)?;

        let mut sidecars = Vec::new();
        let _memo_lock = if let Some(path) = &open.memo_path {
            if memo_path(dbf_path).map_err(io_error)? != *path {
                return Err("Cannot update DBT: File changed since it was opened".into());
            }
            let original = open.area.table().memo_bytes().expect("open DBT snapshot");
            let updated = new_table.memo_bytes().expect("updated DBT snapshot");
            let lock = lock_snapshot(path, original, MAX_FILE_BYTES)
                .map_err(|error| format!("Cannot update DBT: {error}"))?;
            if original != updated {
                sidecars.push(SidecarUpdate::stage(path, original, updated).map_err(io_error)?);
            }
            Some(lock)
        } else {
            None
        };
        let (new_index, _index_lock) = if let Some(active) = &open.index {
            let lock = lock_snapshot(&active.path, &active.index.bytes, MAX_FILE_BYTES)
                .map_err(|error| format!("Cannot update NDX: {error}"))?;
            let rebuilt = active.index.rebuild(&new_table)?;
            sidecars.push(
                SidecarUpdate::stage(&active.path, &active.index.bytes, &rebuilt.bytes)
                    .map_err(io_error)?,
            );
            (
                Some(ActiveIndex {
                    path: active.path.clone(),
                    index: rebuilt,
                }),
                Some(lock),
            )
        } else {
            (None, None)
        };
        publish_update(&dbf, &sidecars)?;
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
            state.locate = None;
            state.found = false;
        }
        Ok(())
    }

    pub(super) fn zap(&mut self) -> Result<(), String> {
        let edit = writer::Edit::empty(self.area()?.table());
        self.commit(self.selected, edit, None)?;
        self.sync_relation()?;
        Ok(())
    }

    pub(super) fn create_index(&mut self, expression: &str, name: &str) -> Result<(), String> {
        let open = self.areas[self.selected].table.as_mut().ok_or(NO_TABLE)?;
        let dbf_path = open.current_path().map_err(io_error)?;
        let _lock =
            lock_snapshot(dbf_path, open.area.table().bytes(), MAX_FILE_BYTES).map_err(io_error)?;
        let target = files::named_path(&self.directory, name, "ndx").map_err(io_error)?;
        let (path, exists) = output_path(&target, "ndx").map_err(io_error)?;
        if path == dbf_path {
            return Err("Index file must differ from the table".into());
        }
        let index = Index::build(open.area.table(), expression)?;
        let staged = StagedFile::new(&path, &index.bytes).map_err(io_error)?;
        if exists {
            let _index_lock = lock_file(&path, File::try_lock).map_err(io_error)?;
            staged.replace().map_err(io_error)?;
        } else {
            staged.create().map_err(io_error)?;
        }
        open.attach(Some(ActiveIndex { path, index }));
        self.reset_search();
        self.sync_relation()?;
        Ok(())
    }

    pub(super) fn set_index(&mut self, name: Option<&str>) -> Result<(), String> {
        let open = self.areas[self.selected].table.as_mut().ok_or(NO_TABLE)?;
        let index = name
            .map(|name| ActiveIndex::read(&self.directory, name, open.area.table()))
            .transpose()?;
        open.attach(index);
        self.reset_search();
        self.sync_relation()?;
        Ok(())
    }

    pub(super) fn seek(&mut self, source: &str) -> Result<(), String> {
        let open = self.areas[self.selected].table.as_ref().ok_or(NO_TABLE)?;
        if open.index.is_none() {
            return Err("No index in use".into());
        }
        let found = open.seek_key(self.evaluate(source)?)?;
        self.place_locate(found)
    }

    pub(super) fn find_literal(&mut self, literal: String) -> Result<(), String> {
        let open = self.areas[self.selected].table.as_ref().ok_or(NO_TABLE)?;
        let active = open.index.as_ref().ok_or("No index in use")?;
        let value = if active.index.is_numeric() {
            let number = literal
                .parse::<f64>()
                .map_err(|_| "Invalid numeric search key")?;
            Value::Number(super::expression::finite(number)?)
        } else {
            Value::Text(literal)
        };
        let found = open.seek_key(value)?;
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

pub(super) fn replacement(kind: FieldType, value: Value) -> Result<String, &'static str> {
    match (kind, value) {
        (FieldType::Character | FieldType::Date | FieldType::Memo, Value::Text(text)) => Ok(text),
        (FieldType::Date, Value::Date(value)) => Ok(value.disk()),
        (FieldType::Numeric, Value::Number(value)) => Ok(value.to_string()),
        (FieldType::Logical, Value::Logical(value)) => Ok(if value { "T" } else { "F" }.to_owned()),
        _ => Err("Data type mismatch"),
    }
}

pub(super) fn read_memos(
    path: &Path,
    table: Table<'static>,
) -> Result<(PathBuf, Table<'static>), String> {
    let _lock = lock_file(path, File::try_lock_shared).map_err(io_error)?;
    check_snapshot(path, table.bytes(), MAX_FILE_BYTES).map_err(io_error)?;
    let memo_path = memo_path(path).map_err(|error| format!("Cannot open DBT: {error}"))?;
    let bytes = read_input(&memo_path, MAX_FILE_BYTES).map_err(io_error)?;
    let table = table.with_memos(bytes).map_err(|error| error.to_string())?;
    Ok((memo_path, table))
}

fn memo_path(dbf: &Path) -> io::Result<PathBuf> {
    let memo = files::resolve(&dbf.with_extension("dbt"))?.canonicalize()?;
    if memo == dbf {
        return Err(io::Error::other("DBT memo file must differ from the DBF"));
    }
    Ok(memo)
}

pub(super) fn create_table(path: &Path, table: &Table<'_>) -> Result<Option<PathBuf>, String> {
    let dbf = StagedFile::new(path, table.bytes()).map_err(io_error)?;
    let Some(bytes) = table.memo_bytes() else {
        dbf.create().map_err(io_error)?;
        return Ok(None);
    };
    let memo_path = path.with_extension("dbt");
    ensure_new(&memo_path).map_err(io_error)?;
    let dbt = StagedFile::new(&memo_path, bytes).map_err(io_error)?;
    publish_with_new_memo(&dbt, &memo_path, || dbf.create())?;
    Ok(Some(memo_path))
}

fn publish_with_new_memo(
    dbt: &StagedFile,
    memo_path: &Path,
    publish_dbf: impl FnOnce() -> io::Result<()>,
) -> Result<(), String> {
    dbt.create().map_err(io_error)?;
    if let Err(error) = publish_dbf() {
        fs::remove_file(memo_path)
            .map_err(|rollback| format!("{error}. Cannot remove staged DBT: {rollback}"))?;
        return Err(io_error(error));
    }
    Ok(())
}

struct SidecarUpdate {
    pending: StagedFile,
    backup: StagedFile,
}

impl SidecarUpdate {
    fn stage(path: &Path, original: &[u8], updated: &[u8]) -> io::Result<Self> {
        Ok(Self {
            pending: StagedFile::new(path, updated)?,
            backup: StagedFile::new(path, original)?,
        })
    }
}

fn publish_update(dbf: &StagedFile, sidecars: &[SidecarUpdate]) -> Result<(), String> {
    let mut installed = 0;
    let result = sidecars
        .iter()
        .try_for_each(|update| {
            update.pending.replace()?;
            installed += 1;
            Ok(())
        })
        .and_then(|()| dbf.replace());
    if let Err(error) = result {
        let mut message = error.to_string();
        for update in sidecars[..installed].iter().rev() {
            if let Err(rollback) = update.backup.replace() {
                message.push_str(&format!(". Cannot restore sidecar: {rollback}"));
            }
        }
        return Err(message);
    }
    Ok(())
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

pub(super) fn output_path(path: &Path, extension: &str) -> io::Result<(PathBuf, bool)> {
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

pub(super) fn ensure_new(path: &Path) -> io::Result<()> {
    match files::resolve(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "File already exists",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub(super) fn lock_file(
    path: &Path,
    lock: impl FnOnce(&File) -> Result<(), std::fs::TryLockError>,
) -> io::Result<File> {
    if !path.metadata()?.is_file() {
        return Err(io::Error::other("Destination must be a regular file"));
    }
    let file = File::open(path)?;
    lock(&file)?;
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

pub(super) fn lock_snapshot(path: &Path, original: &[u8], max_bytes: usize) -> io::Result<File> {
    let file = lock_file(path, File::try_lock)?;
    check_snapshot(path, original, max_bytes)?;
    Ok(file)
}

fn check_snapshot(path: &Path, original: &[u8], max_bytes: usize) -> io::Result<()> {
    if read_input(path, max_bytes)? != original {
        return Err(io::Error::other("File changed since it was opened"));
    }
    Ok(())
}

pub(super) fn io_error(error: io::Error) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_both_sidecars_when_the_dbf_replacement_fails() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("sidecar-rollback-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let dbf_path = directory.join("table.dbf");
        let memo_path = directory.join("table.dbt");
        let index_path = directory.join("index.ndx");
        fs::write(&memo_path, b"old memo").unwrap();
        fs::write(&index_path, b"old index").unwrap();

        let dbf = StagedFile::new(&dbf_path, b"new table").unwrap();
        let sidecars = [
            SidecarUpdate::stage(&memo_path, b"old memo", b"new memo").unwrap(),
            SidecarUpdate::stage(&index_path, b"old index", b"new index").unwrap(),
        ];
        fs::create_dir(&dbf_path).unwrap();
        assert!(publish_update(&dbf, &sidecars).is_err());
        assert_eq!(fs::read(&memo_path).unwrap(), b"old memo");
        assert_eq!(fs::read(&index_path).unwrap(), b"old index");

        drop((dbf, sidecars));
        fs::remove_dir_all(directory).unwrap();
    }
}

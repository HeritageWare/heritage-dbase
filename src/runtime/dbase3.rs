//! Initial read-only navigation model for the DOS dBASE III profile.

use std::fmt;
use std::str::FromStr;

use crate::dbf::dbase3::{Record, Table};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Top,
    Bottom,
    Go(usize),
    GoNegative(i64),
    Skip(i32),
    SetDeleted(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Syntax,
    VariableNotFound,
    RecordOutOfRange(usize),
    NegativeRecordOutOfRange(i64),
    BeginningOfFile,
    EndOfFile,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax => f.write_str("unsupported or malformed navigation command"),
            Self::VariableNotFound => f.write_str("Variable not found"),
            Self::RecordOutOfRange(_) | Self::NegativeRecordOutOfRange(_) => {
                f.write_str("Record is out of range")
            }
            Self::BeginningOfFile => f.write_str("Beginning of file encountered"),
            Self::EndOfFile => f.write_str("End of file encountered"),
        }
    }
}

impl std::error::Error for Error {}

impl FromStr for Command {
    type Err = Error;

    fn from_str(line: &str) -> Result<Self, Error> {
        let line = line.to_ascii_uppercase();
        let mut words = line.split_ascii_whitespace();
        let command = match (words.next(), words.next(), words.next()) {
            (Some("GO" | "GOTO"), Some("TOP"), None) => Self::Top,
            (Some("GO" | "GOTO"), Some("BOTTOM"), None) => Self::Bottom,
            (Some("GO"), Some("TO"), Some(_)) if words.next().is_none() => {
                return Err(Error::VariableNotFound);
            }
            (Some("GO" | "GOTO"), Some(number), None) if number.starts_with('-') => {
                let number = number.parse().map_err(|_| Error::Syntax)?;
                if number == 0 {
                    Self::Go(0)
                } else {
                    Self::GoNegative(number)
                }
            }
            (Some("GO" | "GOTO"), Some(number), None) => {
                Self::Go(number.parse().map_err(|_| Error::Syntax)?)
            }
            (Some("SKIP"), None, None) => Self::Skip(1),
            (Some("SKIP"), Some(offset), None) => {
                Self::Skip(offset.parse().map_err(|_| Error::Syntax)?)
            }
            (Some("SET"), Some("DELETED"), Some("ON")) => Self::SetDeleted(true),
            (Some("SET"), Some("DELETED"), Some("OFF")) => Self::SetDeleted(false),
            _ => return Err(Error::Syntax),
        };
        if words.next().is_some() {
            return Err(Error::Syntax);
        }
        Ok(command)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Record(usize),
    /// A first record remains current at the lower edge.
    Bof(usize),
    AfterLast,
    Empty,
}

impl Position {
    fn bof(self) -> bool {
        matches!(self, Self::Bof(_) | Self::Empty)
    }

    fn eof(self) -> bool {
        matches!(self, Self::AfterLast | Self::Empty)
    }
}

/// Observable cursor values for the open table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// The physical record number or the virtual record number at EOF.
    pub recno: usize,
    pub bof: bool,
    pub eof: bool,
    pub deleted: bool,
}

pub struct WorkArea<'table, 'data> {
    source: TableSource<'table, 'data>,
    position: Position,
    hide_deleted: bool,
    order: Option<RecordOrder>,
}

struct RecordOrder {
    numbers: Vec<usize>,
    ranks: Vec<usize>,
}

enum TableSource<'table, 'data> {
    Borrowed(&'table Table<'data>),
    Owned(Table<'data>),
}

impl<'table, 'data> WorkArea<'table, 'data> {
    pub fn new(table: &'table Table<'data>) -> Self {
        Self::open(TableSource::Borrowed(table), false)
    }

    fn open(source: TableSource<'table, 'data>, hide_deleted: bool) -> Self {
        let mut area = Self {
            source,
            position: Position::Empty,
            hide_deleted,
            order: None,
        };
        area.move_to_edge(false);
        area
    }

    pub(crate) fn table(&self) -> &Table<'data> {
        match &self.source {
            TableSource::Borrowed(table) => table,
            TableSource::Owned(table) => table,
        }
    }

    pub(crate) fn is_visible(&self, record: &Record<'_>) -> bool {
        !self.hide_deleted || !record.deleted()
    }

    pub fn position(&self) -> Position {
        self.position
    }

    pub(crate) fn set_position(&mut self, position: Position) {
        self.position = position;
    }

    pub fn current(&self) -> Option<Record<'_>> {
        match self.position {
            Position::Record(number) | Position::Bof(number) => self.table().record(number),
            Position::AfterLast | Position::Empty => None,
        }
    }

    pub fn cursor(&self) -> Cursor {
        let current = self.current();
        Cursor {
            recno: current
                .as_ref()
                .map_or(self.table().record_count() + 1, Record::number),
            bof: self.position.bof(),
            eof: self.position.eof(),
            deleted: current.is_some_and(|record| record.deleted()),
        }
    }

    pub fn execute(&mut self, command: Command) -> Result<(), Error> {
        match command {
            Command::Top => self.move_to_edge(false),
            Command::Bottom => self.move_to_edge(true),
            Command::Go(number) => {
                let count = self.table().record_count();
                if number == 0 || number > count {
                    self.move_outside(number == 0);
                    return Err(Error::RecordOutOfRange(number));
                }
                self.position = Position::Record(number);
            }
            Command::GoNegative(number) => {
                self.move_outside(true);
                return Err(Error::NegativeRecordOutOfRange(number));
            }
            Command::Skip(offset) if offset < 0 && self.position.bof() => {
                return Err(Error::BeginningOfFile);
            }
            Command::Skip(offset) if offset > 0 && self.position.eof() => {
                return Err(Error::EndOfFile);
            }
            Command::Skip(offset) if offset != 0 => self.skip(offset),
            Command::Skip(_) => {}
            Command::SetDeleted(enabled) => self.hide_deleted = enabled,
        }
        Ok(())
    }

    fn move_outside(&mut self, before_first: bool) {
        self.position = if self.table().record_count() == 0 {
            Position::Empty
        } else if before_first {
            Position::Bof(1)
        } else {
            Position::AfterLast
        };
    }

    pub(crate) fn move_to_eof(&mut self) {
        self.move_outside(false);
    }

    pub(crate) fn ordered_records(
        &self,
    ) -> impl DoubleEndedIterator<Item = Record<'_>> + ExactSizeIterator + '_ {
        (0..self.table().record_count()).map(|rank| {
            let number = self
                .order
                .as_ref()
                .map_or(rank + 1, |order| order.numbers[rank]);
            self.table()
                .record(number)
                .expect("ordered physical record")
        })
    }

    pub(crate) fn rank(&self, number: usize) -> usize {
        let count = self.table().record_count();
        self.order.as_ref().map_or(number - 1, |order| {
            order.ranks.get(number - 1).copied().unwrap_or(count)
        })
    }

    pub(crate) fn set_order(&mut self, numbers: Option<Vec<usize>>) {
        self.order = numbers.map(|numbers| {
            let mut ranks = vec![0; numbers.len()];
            for (rank, &number) in numbers.iter().enumerate() {
                ranks[number - 1] = rank;
            }
            RecordOrder { numbers, ranks }
        });
    }

    fn move_to_edge(&mut self, bottom: bool) {
        let number = {
            let mut records = self
                .ordered_records()
                .filter(|record| self.is_visible(record));
            let record = if bottom {
                records.next_back()
            } else {
                records.next()
            };
            record.map(|record| record.number())
        };
        self.position = match number {
            Some(number) => Position::Record(number),
            None if !bottom && self.table().record_count() != 0 => Position::AfterLast,
            None => Position::Empty,
        };
    }

    fn skip(&mut self, offset: i32) {
        let size = self.table().record_count();
        let origin = match self.position {
            Position::Record(number) | Position::Bof(number) => self.rank(number),
            Position::AfterLast => size,
            Position::Empty => return,
        };
        let steps = offset.unsigned_abs() as usize;
        let records = self.ordered_records();
        let visible = |record: &Record<'_>| self.is_visible(record);
        self.position = if offset > 0 {
            records
                .skip(origin + 1)
                .filter(visible)
                .nth(steps - 1)
                .map_or(Position::AfterLast, |record| {
                    Position::Record(record.number())
                })
        } else if let Some(record) = records
            .rev()
            .skip(size - origin)
            .filter(visible)
            .nth(steps - 1)
        {
            Position::Record(record.number())
        } else {
            self.ordered_records()
                .find(visible)
                .map_or(Position::Empty, |record| Position::Bof(record.number()))
        };
    }
}

impl WorkArea<'static, 'static> {
    pub(crate) fn from_owned(table: Table<'static>, hide_deleted: bool) -> Self {
        Self::open(TableSource::Owned(table), hide_deleted)
    }
}

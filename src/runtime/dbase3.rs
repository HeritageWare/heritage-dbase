//! Initial read-only navigation model for the DOS dBASE III profile.

use std::fmt;
use std::str::FromStr;

use crate::dbf::dbase3::{Record, Table};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Top,
    Bottom,
    Go(usize),
    Skip(i32),
    SetDeleted(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Syntax,
    RecordOutOfRange(usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax => f.write_str("unsupported or malformed navigation command"),
            Self::RecordOutOfRange(number) => write!(f, "physical record {number} is out of range"),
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
            (Some("GO"), Some("TOP"), None) => Self::Top,
            (Some("GO"), Some("BOTTOM"), None) => Self::Bottom,
            (Some("GO"), Some("TO"), Some("TOP")) => Self::Top,
            (Some("GO"), Some("TO"), Some("BOTTOM")) => Self::Bottom,
            (Some("GO"), Some("TO"), Some(number)) | (Some("GO"), Some(number), None) => {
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
    /// The first visible record remains current after crossing the lower edge.
    Bof(usize),
    AfterLast,
    Empty,
}

pub struct WorkArea<'table, 'data> {
    table: &'table Table<'data>,
    position: Position,
    hide_deleted: bool,
}

impl<'table, 'data> WorkArea<'table, 'data> {
    pub fn new(table: &'table Table<'data>) -> Self {
        let mut area = Self {
            table,
            position: Position::Empty,
            hide_deleted: false,
        };
        area.move_to_edge(false);
        area
    }

    pub fn position(&self) -> Position {
        self.position
    }

    pub fn current(&self) -> Option<Record<'_>> {
        match self.position {
            Position::Record(number) | Position::Bof(number) => self.table.record(number),
            Position::AfterLast | Position::Empty => None,
        }
    }

    pub fn execute(&mut self, command: Command) -> Result<(), Error> {
        match command {
            Command::Top => self.move_to_edge(false),
            Command::Bottom => self.move_to_edge(true),
            Command::Go(number) => {
                if self.table.record(number).is_none() {
                    return Err(Error::RecordOutOfRange(number));
                }
                self.position = Position::Record(number);
            }
            Command::Skip(offset) if offset != 0 => self.skip(offset),
            Command::Skip(_) => {}
            Command::SetDeleted(enabled) => self.hide_deleted = enabled,
        }
        Ok(())
    }

    fn move_to_edge(&mut self, bottom: bool) {
        let mut records = self
            .table
            .records()
            .filter(|record| !self.hide_deleted || !record.deleted());
        let record = if bottom {
            records.next_back()
        } else {
            records.next()
        };
        self.position = record.map_or(Position::Empty, |record| Position::Record(record.number()));
    }

    fn skip(&mut self, offset: i32) {
        let size = self.table.record_count();
        let origin = match self.position {
            Position::Record(number) | Position::Bof(number) => number,
            Position::AfterLast => size + 1,
            Position::Empty => return,
        };
        let steps = offset.unsigned_abs() as usize;
        let records = self.table.records();
        let visible = |record: &Record<'_>| !self.hide_deleted || !record.deleted();
        self.position = if offset > 0 {
            records
                .skip(origin)
                .filter(visible)
                .nth(steps - 1)
                .map_or(Position::AfterLast, |record| {
                    Position::Record(record.number())
                })
        } else if let Some(record) = records
            .rev()
            .skip(size + 1 - origin)
            .filter(visible)
            .nth(steps - 1)
        {
            Position::Record(record.number())
        } else {
            self.table
                .records()
                .find(visible)
                .map_or(Position::Empty, |record| Position::Bof(record.number()))
        };
    }
}

//! Record scopes, persistent filters and aggregate commands.

use std::sync::Arc;

use crate::dbf::dbase3::{FieldType, Record};
use crate::runtime::dbase3::{Command as Navigation, Error as NavigationError, Position, WorkArea};

use super::command::{Aggregate, Scan, Scope};
use super::expression::{Context, Expression, Value, finite};
use super::{NO_TABLE, Session, WorkAreas, matches_filter};

impl Session {
    pub(super) fn set_filter(&mut self, source: Option<&str>) -> Result<(), &'static str> {
        let expression = source
            .map(|source| Expression::parse(source, self.area()?.table().fields()))
            .transpose()?;
        self.areas[self.selected].filter = expression;
        Ok(())
    }

    pub(super) fn navigate(&mut self, command: Navigation) -> Result<(), String> {
        let position = self.filtered_position(command)?;
        let result = if let Some(position) = position {
            self.area_mut()?.set_position(position);
            Ok(())
        } else {
            self.area_mut()?.execute(command)
        };
        let related = self.sync_relation();
        result.map_err(|error| error.to_string())?;
        related?;
        Ok(())
    }

    fn filtered_position(&self, command: Navigation) -> Result<Option<Position>, String> {
        if self.areas[self.selected].filter.is_none() {
            return Ok(None);
        }
        let work = self.work();
        let area = self.area()?;
        let first_match = |records: &mut dyn Iterator<Item = Record<'_>>, mut steps: usize| {
            for record in records {
                if work.visible_context(&record, false)?.is_some() {
                    steps -= 1;
                    if steps == 0 {
                        return Ok::<_, &'static str>(Some(record.number()));
                    }
                }
            }
            Ok(None)
        };
        let cursor = area.cursor();
        let position = match command {
            Navigation::Top => first_match(&mut area.ordered_records(), 1)?
                .map_or(Position::Empty, Position::Record),
            Navigation::Bottom => first_match(&mut area.ordered_records().rev(), 1)?
                .map_or(Position::Empty, Position::Record),
            Navigation::Skip(offset) if offset > 0 => {
                if cursor.eof {
                    return Err(NavigationError::EndOfFile.to_string());
                }
                first_match(
                    &mut area.ordered_records().skip(area.rank(cursor.recno) + 1),
                    offset as usize,
                )?
                .map_or(Position::AfterLast, Position::Record)
            }
            Navigation::Skip(offset) if offset < 0 => {
                if cursor.bof {
                    return Err(NavigationError::BeginningOfFile.to_string());
                }
                let skip = area.table().record_count() - area.rank(cursor.recno);
                match first_match(
                    &mut area.ordered_records().rev().skip(skip),
                    offset.unsigned_abs() as usize,
                )? {
                    Some(number) => Position::Record(number),
                    None => first_match(&mut area.ordered_records(), 1)?
                        .map_or(Position::Empty, Position::Bof),
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(position))
    }

    pub(super) fn aggregate(&mut self, request: Aggregate<'_>) -> Result<(), &'static str> {
        let work = self.work();
        let fields = self.area()?.table().fields();
        let columns = match request.columns {
            Some(source) => Expression::columns(source, fields)?,
            None => fields
                .iter()
                .enumerate()
                .filter(|(_, field)| field.kind() == FieldType::Numeric)
                .map(|(index, field)| (field.name(), Expression::Field(index, field.kind())))
                .collect(),
        };
        if columns.is_empty() {
            return Err("No numeric fields");
        }
        if request
            .variables
            .as_ref()
            .is_some_and(|names| names.len() != columns.len())
        {
            return Err("Expression and variable counts do not match");
        }

        let mut sums = vec![0.0; columns.len()];
        let mut count = 0usize;
        let end = work.scan(&request.scan, |_, context| {
            for (sum, (_, expression)) in sums.iter_mut().zip(&columns) {
                *sum = finite(*sum + expression.evaluate(context)?.number()?)?;
            }
            count += 1;
            Ok(())
        })?;
        if request.average && count != 0 {
            for sum in &mut sums {
                *sum /= count as f64;
            }
        }
        let output = request.variables.is_none().then(|| {
            columns
                .iter()
                .zip(&sums)
                .map(|((name, _), value)| format!("{name}: {value}"))
                .collect::<Vec<_>>()
        });
        self.area_mut()?.set_position(end);
        self.sync_relation()?;
        if let Some(names) = request.variables {
            for (name, value) in names.into_iter().zip(sums) {
                self.variables
                    .insert(name.to_ascii_uppercase(), Arc::new(Value::Number(value)));
            }
        }
        if let Some(output) = output {
            for line in output {
                self.screen.line(&line);
            }
        }
        Ok(())
    }
}

impl<'a> WorkAreas<'a> {
    pub(super) fn visible_context<'record, 'data>(
        self,
        record: &'record Record<'data>,
        physical: bool,
    ) -> Result<Option<Context<'record, 'data>>, &'static str>
    where
        'a: 'record,
    {
        let open = self.open().ok_or(NO_TABLE)?;
        if !physical && !open.area.is_visible(record) {
            return Ok(None);
        }
        let context = self.scan_context(record)?;
        Ok(matches_filter(self.areas[self.selected].filter.as_ref(), &context)?.then_some(context))
    }

    pub(super) fn scan(
        self,
        scan: &Scan<'_>,
        mut process: impl FnMut(&Record<'_>, &Context<'_, '_>) -> Result<(), &'static str>,
    ) -> Result<Position, &'static str> {
        let area = &self.open().ok_or(NO_TABLE)?.area;
        let fields = area.table().fields();
        let filter = scan
            .filter
            .map(|source| Expression::parse(source, fields))
            .transpose()?;
        let while_true = scan
            .while_true
            .map(|source| Expression::parse(source, fields))
            .transpose()?;
        let scope = scan.scope.unwrap_or(if while_true.is_some() {
            Scope::Rest
        } else {
            Scope::All
        });
        let (start, limit, physical) = scope_bounds(area, scope)?;
        let mut checked = 0;
        let mut end = area.position();
        for record in area.ordered_records().skip(start) {
            if checked == limit {
                return Ok(end);
            }
            let context = self.visible_context(&record, physical)?;
            if physical || context.is_some() {
                checked += 1;
                end = Position::Record(record.number());
            }
            let Some(context) = context else { continue };
            if !matches_filter(while_true.as_ref(), &context)? {
                return Ok(end);
            }
            if matches_filter(filter.as_ref(), &context)? {
                process(&record, &context)?;
            }
        }
        if checked == limit || physical {
            return Ok(end);
        }
        Ok(if area.table().record_count() == 0 {
            Position::Empty
        } else {
            Position::AfterLast
        })
    }
}

pub(super) fn scope_bounds(
    area: &WorkArea<'_, '_>,
    scope: Scope,
) -> Result<(usize, usize, bool), &'static str> {
    let cursor = area.cursor();
    Ok(match scope {
        Scope::All => (0, usize::MAX, false),
        Scope::Rest => (area.rank(cursor.recno), usize::MAX, false),
        Scope::Next(limit) => (area.rank(cursor.recno), limit, false),
        Scope::Current if cursor.eof => return Err("End of file encountered"),
        Scope::Current => (area.rank(cursor.recno), 1, true),
        Scope::Record(number) if number == 0 || number > area.table().record_count() => {
            return Err("Record is out of range");
        }
        Scope::Record(number) => (area.rank(number), 1, true),
    })
}

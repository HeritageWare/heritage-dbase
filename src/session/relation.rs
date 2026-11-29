//! Related work-area cursors for navigation and record scans.

use crate::dbf::dbase3::Record;
use crate::runtime::dbase3::{Command as Navigation, Position};

use super::expression::{Context, Expression, Value};
use super::{NO_TABLE, OpenTable, Session, WorkAreas, area_number};

pub(super) struct Relation {
    pub source: String,
    expression: Expression,
    pub target: usize,
}

impl Session {
    pub(super) fn set_relation(
        &mut self,
        operands: Option<(&str, &str)>,
    ) -> Result<(), &'static str> {
        let Some((source, alias)) = operands else {
            self.areas[self.selected].relation = None;
            return Ok(());
        };
        let expression = Expression::parse(source, self.area()?.table().fields())?;
        let target = area_number(&self.areas, alias)?;
        let child = WorkAreas::new(&self.areas, target);
        child.open().ok_or(NO_TABLE)?;
        if target == self.selected || child.related_areas().any(|area| area == self.selected) {
            return Err("Circular work area relation");
        }
        let previous = self.areas[self.selected].relation.replace(Relation {
            source: source.to_owned(),
            expression,
            target,
        });
        if let Err(error) = self.sync_relation() {
            self.areas[self.selected].relation = previous;
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn sync_relation(&mut self) -> Result<(), &'static str> {
        if self.areas[self.selected].relation.is_none() {
            return Ok(());
        }
        let work = self.work();
        let area = &work.open().expect("relation has an open table").area;
        let positions = work
            .with_related(area.current().as_ref(), area.cursor().bof)?
            .positions;
        for (state, position) in self.areas.iter_mut().zip(positions) {
            let Some(position) = position else { continue };
            let area = &mut state.table.as_mut().expect("related table").area;
            if let Position::Record(number) = position {
                area.execute(Navigation::Go(number))
                    .expect("related record exists");
            } else {
                area.move_to_eof();
            }
        }
        Ok(())
    }
}

impl<'a> WorkAreas<'a> {
    pub(super) fn related_areas(self) -> impl Iterator<Item = usize> + 'a {
        let first = self.areas[self.selected].relation.as_ref();
        std::iter::successors(first, move |relation| {
            self.areas[relation.target].relation.as_ref()
        })
        .map(|relation| relation.target)
    }

    pub(super) fn scan_context<'record, 'data>(
        self,
        record: &'record Record<'data>,
    ) -> Result<Context<'record, 'data>, &'static str>
    where
        'a: 'record,
    {
        Ok(self
            .with_related(Some(record), false)?
            .record_context(record))
    }

    // Evaluate each row with its related cursors without changing the session until
    // the scan has determined its final position.
    fn with_related(
        mut self,
        mut record: Option<&Record<'_>>,
        mut bof: bool,
    ) -> Result<Self, &'static str> {
        let root = self.selected;
        let mut related = None;
        while let Some(relation) = &self.areas[self.selected].relation {
            let child = self.areas[relation.target]
                .table
                .as_ref()
                .expect("related table");
            let number = if let Some(record) = record.or(related.as_ref()) {
                let mut context = self.record_context(record);
                context.cursor.as_mut().expect("scan cursor").bof = bof;
                related_record(child, relation.expression.evaluate(&context)?)?
            } else {
                None
            };
            self.positions[relation.target] =
                Some(number.map_or(Position::AfterLast, Position::Record));
            self.selected = relation.target;
            record = None;
            related = number.and_then(|number| child.area.table().record(number));
            bof = false;
        }
        self.selected = root;
        Ok(self)
    }
}

fn related_record(child: &OpenTable, value: Value) -> Result<Option<usize>, &'static str> {
    if child.index.is_some() {
        return child.seek_key(value);
    }
    let count = child.area.table().record_count();
    match value {
        Value::Number(number)
            if number >= 1.0 && number <= count as f64 && number.fract() == 0.0 =>
        {
            Ok(Some(number as usize))
        }
        _ => Ok(None),
    }
}

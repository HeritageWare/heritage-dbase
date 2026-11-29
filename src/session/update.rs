//! Batch replacement from a second dBASE III work area.

use std::collections::HashMap;

use crate::dbf::dbase3::{FieldType, writer};
use crate::runtime::dbase3::Position;

use super::expression::{Expression, Value, field_value};
use super::functions::Date;
use super::transfer::field_index;
use super::write::replacement;
use super::{NO_TABLE, Session, area_number};

#[derive(PartialEq, Eq, Hash)]
enum Key {
    Text(String),
    Number(u64),
    Logical(bool),
    Date(Date),
}

impl From<Value> for Key {
    fn from(value: Value) -> Self {
        match value {
            Value::Text(mut text) => {
                text.truncate(text.trim_end_matches(' ').len());
                Self::Text(text)
            }
            Value::Number(number) => Self::Number(if number == 0.0 { 0 } else { number.to_bits() }),
            Value::Logical(value) => Self::Logical(value),
            Value::Date(value) => Self::Date(value),
        }
    }
}

impl Session {
    pub(super) fn update(
        &mut self,
        key: &str,
        alias: &str,
        replacements: Vec<(&str, &str)>,
    ) -> Result<(), String> {
        let target = self.area()?;
        let source_index = area_number(&self.areas, alias)?;
        if source_index == self.selected {
            return Err("UPDATE source must be in a different work area".into());
        }
        let source_work = self.work_in(source_index);
        let source = &source_work.open().ok_or(NO_TABLE)?.area;
        let source_table = source.table();
        let table = target.table();
        let target_key = field_index(table, key)?;
        let source_key = field_index(source_table, key)?;
        let kind = table.fields()[target_key].kind();
        if kind == FieldType::Memo || kind != source_table.fields()[source_key].kind() {
            return Err("Incompatible UPDATE key fields".into());
        }

        let replacements = replacements
            .into_iter()
            .map(|(name, source)| {
                let field = &table.fields()[field_index(table, name)?];
                Ok((field, Expression::parse(source, table.fields())?))
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        let mut keys = HashMap::new();
        for record in source.ordered_records() {
            if source_work.visible_context(&record, false)?.is_some() {
                let key = Key::from(field_value(kind, &record, source_key)?);
                keys.entry(key).or_insert(record.number());
            }
        }

        let work = self.work();
        let cursor = target.cursor();
        let mut edit = None;
        for record in target.ordered_records() {
            let Some(mut context) = work.visible_context(&record, false)? else {
                continue;
            };
            let key = Key::from(field_value(kind, &record, target_key)?);
            let Some(&source_number) = keys.get(&key) else {
                continue;
            };
            let positioned = context.work.as_mut().expect("UPDATE work areas");
            positioned.positions[source_index] = Some(Position::Record(source_number));
            let edit = edit.get_or_insert_with(|| writer::Edit::new(table));
            for (field, expression) in &replacements {
                let text = replacement(field.kind(), expression.evaluate(&context)?)?;
                edit.write_field(record.number(), field, &text)?;
            }
        }
        if let Some(edit) = edit {
            self.commit(self.selected, edit, Some(cursor.recno))?;
            self.sync_relation()?;
        }
        Ok(())
    }
}

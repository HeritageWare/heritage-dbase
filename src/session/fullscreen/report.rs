//! Keyboard-driven report definition editor.

use std::path::PathBuf;

use heritage_dos_console::{COLS, KeyCode, ROWS, ScreenBuffer};

use super::{Input, TITLE, title, write};
use crate::session::report::{Column, Definition, MAX_COLUMNS, MAX_EXPRESSION_CHARS};

const LABELS: [&str; 4] = ["Column heading", "Column expression", "Width", "Total?"];
const CELLS: [(usize, usize, usize); 4] = [
    (2, 19, COLS),
    (23, 39, MAX_EXPRESSION_CHARS),
    (64, 5, 2),
    (71, 7, 1),
];
const FIRST_ROW: usize = 6;
const VISIBLE_ROWS: usize = ROWS - FIRST_ROW - 3;

pub(in crate::session) struct ReportEditor {
    pub path: PathBuf,
    pub original: Option<Vec<u8>>,
    title: Input,
    columns: Vec<[Input; 4]>,
    focus: usize,
}

impl ReportEditor {
    pub fn new(path: PathBuf, original: Option<Vec<u8>>, definition: Definition) -> Self {
        let mut columns: Vec<_> = definition
            .columns
            .into_iter()
            .map(|column| {
                [
                    Input::new(&column.heading),
                    Input::new(&column.source),
                    Input::new(&column.width.to_string()),
                    Input::new(if column.total { "Y" } else { "N" }),
                ]
            })
            .collect();
        if columns.len() < MAX_COLUMNS {
            columns.push(Default::default());
        }
        Self {
            path,
            original,
            title: Input::new(&definition.title),
            columns,
            focus: 0,
        }
    }

    pub fn definition(&self) -> Result<Definition, &'static str> {
        let mut columns = Vec::new();
        for inputs in &self.columns {
            let [heading, source, width, flag] = inputs.each_ref().map(Input::text);
            if [&heading, &source, &width, &flag]
                .iter()
                .all(|text| text.trim().is_empty())
            {
                continue;
            }
            let width = width
                .trim()
                .parse()
                .map_err(|_| "Enter a width between 1 and 80")?;
            let total = match flag.to_ascii_uppercase().as_str() {
                "Y" => true,
                "" | "N" => false,
                _ => return Err("Enter Y or N in the Total column"),
            };
            columns.push(Column {
                heading,
                source,
                width,
                total,
            });
        }
        Ok(Definition {
            title: self.title.text(),
            columns,
        })
    }

    pub(super) fn key(&mut self, key: KeyCode) {
        let next = match key {
            KeyCode::Tab | KeyCode::Enter => self.focus + 1,
            KeyCode::BackTab => self.focus.saturating_sub(1),
            KeyCode::Down if self.focus == 0 => 1,
            KeyCode::Down => self.focus + CELLS.len(),
            KeyCode::Up => self.focus.saturating_sub(CELLS.len()),
            _ => {
                if let Some((row, field)) = self.cell() {
                    self.columns[row][field].edit(key, CELLS[field].2);
                } else {
                    self.title.edit(key, COLS);
                }
                return;
            }
        };
        self.focus = next.min(MAX_COLUMNS * CELLS.len());
        if let Some((row, _)) = self.cell() {
            self.columns
                .resize_with(self.columns.len().max(row + 1), Default::default);
        }
    }

    fn cell(&self) -> Option<(usize, usize)> {
        self.focus
            .checked_sub(1)
            .map(|cell| (cell / CELLS.len(), cell % CELLS.len()))
    }

    pub(super) fn draw(&self, frame: &mut ScreenBuffer) {
        title(
            frame,
            if self.original.is_none() {
                "Create Report"
            } else {
                "Modify Report"
            },
            &self.path,
        );
        write(frame, 2, 2, 15, "Page title", TITLE);
        self.title.draw(frame, 2, 16, COLS - 18, self.focus == 0);
        for (label, (col, width, _)) in LABELS.into_iter().zip(CELLS) {
            write(frame, FIRST_ROW - 1, col, width, label, TITLE);
        }
        let current = self.cell();
        let start = current.map_or(0, |(row, _)| (row + 1).saturating_sub(VISIBLE_ROWS));
        for (row, inputs) in self
            .columns
            .iter()
            .enumerate()
            .skip(start)
            .take(VISIBLE_ROWS)
        {
            for (field, (col, width, _)) in CELLS.into_iter().enumerate() {
                inputs[field].draw(
                    frame,
                    FIRST_ROW + row - start,
                    col,
                    width,
                    current == Some((row, field)),
                );
            }
        }
    }
}

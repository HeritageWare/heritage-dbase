//! Keyboard-driven label definition editor.

use std::path::PathBuf;

use heritage_dos_console::{COLS, KeyCode, ROWS, ScreenBuffer};

use super::{Input, TITLE, title, write};
use crate::session::label::{Definition, MAX_LINES, TEXT_WIDTH};

const DIMENSIONS: [&str; 6] = [
    "Label width",
    "Label height",
    "Left margin",
    "Lines between labels",
    "Spaces between labels",
    "Labels across",
];
const FIRST_LINE: usize = 10;
const VISIBLE_LINES: usize = ROWS - FIRST_LINE - 3;

pub(in crate::session) struct LabelEditor {
    pub path: PathBuf,
    pub original: Option<Vec<u8>>,
    create: bool,
    dimensions: [Input; DIMENSIONS.len()],
    remarks: Input,
    lines: [Input; MAX_LINES],
    focus: usize,
}

impl LabelEditor {
    pub fn new(
        path: PathBuf,
        original: Option<Vec<u8>>,
        definition: Definition,
        create: bool,
    ) -> Self {
        Self {
            path,
            original,
            create,
            dimensions: definition
                .dimensions
                .map(|value| Input::new(&value.to_string())),
            remarks: Input::new(&definition.remarks),
            lines: definition.lines.map(|line| Input::new(&line)),
            focus: 0,
        }
    }

    pub fn definition(&self) -> Result<Definition, &'static str> {
        let mut dimensions = [0; DIMENSIONS.len()];
        for (value, input) in dimensions.iter_mut().zip(&self.dimensions) {
            *value = input
                .text()
                .trim()
                .parse()
                .map_err(|_| "Invalid label dimension")?;
        }
        Ok(Definition {
            dimensions,
            remarks: self.remarks.text(),
            lines: self.lines.each_ref().map(Input::text),
        })
    }

    pub(super) fn key(&mut self, key: KeyCode) {
        let fields = DIMENSIONS.len();
        match key {
            KeyCode::Tab | KeyCode::Enter | KeyCode::Down => {
                self.focus = (self.focus + 1).min(fields + MAX_LINES);
            }
            KeyCode::BackTab | KeyCode::Up => self.focus = self.focus.saturating_sub(1),
            _ if self.focus < fields => self.dimensions[self.focus].edit(key, 5),
            _ if self.focus == fields => self.remarks.edit(key, TEXT_WIDTH),
            _ => self.lines[self.focus - fields - 1].edit(key, TEXT_WIDTH),
        }
    }

    pub(super) fn draw(&self, frame: &mut ScreenBuffer) {
        title(
            frame,
            if self.create {
                "Create Label"
            } else {
                "Modify Label"
            },
            &self.path,
        );
        for (index, (label, input)) in DIMENSIONS.iter().zip(&self.dimensions).enumerate() {
            write(frame, 2 + index, 2, 23, label, TITLE);
            input.draw(frame, 2 + index, 26, 6, self.focus == index);
        }
        let fields = DIMENSIONS.len();
        write(frame, 2, 35, 7, "Remarks", TITLE);
        self.remarks
            .draw(frame, 2, 43, COLS - 45, self.focus == fields);
        write(
            frame,
            FIRST_LINE - 1,
            2,
            24,
            "Label line expressions",
            TITLE,
        );
        let current = self.focus.checked_sub(fields + 1);
        let start = current.map_or(0, |index| (index + 1).saturating_sub(VISIBLE_LINES));
        for (index, input) in self
            .lines
            .iter()
            .enumerate()
            .skip(start)
            .take(VISIBLE_LINES)
        {
            let row = FIRST_LINE + index - start;
            write(frame, row, 2, 3, &format!("{:>2}", index + 1), TITLE);
            input.draw(frame, row, 6, TEXT_WIDTH + 1, current == Some(index));
        }
    }
}

//! Screen transcript and input editing for the dot prompt.

use std::collections::VecDeque;

use heritage_dos_console::{
    Attr, COLS, CodePage, Color, KeyCode, KeyEvent, ROWS, ScreenBuffer, encode_lossy,
};

const TEXT: Attr = Attr::new(Color::LightGray, Color::Black);
const STATUS: Attr = Attr::new(Color::Black, Color::LightGray);
const ACTIVE_GET: Attr = Attr::new(Color::Black, Color::LightGray);
const PROMPT: &str = ". ";
const MAX_INPUT_CHARS: usize = 1024;
const HISTORY_SIZE: usize = 64;

pub(super) struct Screen {
    pub buffer: ScreenBuffer,
    row: usize,
    status: bool,
    positioned_bottom: bool,
}

impl Screen {
    pub fn new() -> Self {
        Self {
            buffer: ScreenBuffer::new(CodePage::Cp437),
            row: 0,
            status: false,
            positioned_bottom: false,
        }
    }

    pub fn status_enabled(&self) -> bool {
        self.status
    }

    pub fn set_status(&mut self, enabled: bool) {
        if self.status == enabled {
            return;
        }
        if enabled && self.row == ROWS - 1 {
            self.buffer
                .scroll_region_up(0, 0, ROWS - 1, COLS - 1, 1, TEXT);
            self.row -= 1;
        }
        self.buffer
            .clear_region(ROWS - 1, 0, ROWS - 1, COLS - 1, TEXT);
        self.status = enabled;
        self.positioned_bottom = false;
    }

    pub fn write_status(&mut self, text: &str) {
        self.buffer
            .clear_region(ROWS - 1, 0, ROWS - 1, COLS - 1, STATUS);
        self.buffer.write_str(ROWS - 1, 0, text, STATUS);
    }

    pub fn clear(&mut self) {
        self.buffer.clear(TEXT);
        self.row = 0;
        self.positioned_bottom = false;
    }

    pub fn line(&mut self, text: &str) {
        self.prepare_line();
        for text in text.split('\n') {
            let text = text.strip_suffix('\r').unwrap_or(text);
            let mut bytes = encode_lossy(self.buffer.code_page(), text);
            for byte in &mut bytes {
                if *byte == b'\t' {
                    *byte = b' ';
                }
            }
            self.clear_line();
            if bytes.is_empty() {
                self.advance();
            }
            for line in bytes.chunks(COLS) {
                self.buffer.write_bytes(self.row, 0, line, TEXT);
                self.advance();
            }
        }
    }

    pub fn echo(&mut self, command: &str) {
        self.line(&format!("{PROMPT}{command}"));
        self.buffer.set_cursor(self.row, 0);
    }

    pub fn prompt(&mut self, editor: &Editor) {
        self.prepare_line();
        editor.draw(&mut self.buffer, self.row, PROMPT, TEXT);
    }

    pub fn input(&mut self, editor: &Editor) {
        self.prepare_line();
        editor.draw(&mut self.buffer, self.row, "", TEXT);
    }

    pub fn position(&mut self, row: usize) {
        let bottom = self.bottom();
        self.row = self.row.max((row + 1).min(bottom));
        self.positioned_bottom |= row == bottom;
    }

    pub fn bottom(&self) -> usize {
        ROWS - 1 - usize::from(self.status)
    }

    pub fn form_text(&mut self, row: usize, column: usize, text: &str, active: bool) {
        let attr = if active { ACTIVE_GET } else { TEXT };
        self.buffer.write_str(row, column, text, attr);
    }

    pub fn form_message(&mut self, message: &str) {
        if !self.positioned_bottom {
            self.clear_line();
            self.buffer.write_str(self.row, 0, message, TEXT);
        }
    }

    fn prepare_line(&mut self) {
        if std::mem::take(&mut self.positioned_bottom) {
            self.advance();
        }
    }

    fn clear_line(&mut self) {
        self.buffer
            .clear_region(self.row, 0, self.row, COLS - 1, TEXT);
    }

    fn advance(&mut self) {
        let bottom = self.bottom();
        if self.row == bottom {
            self.buffer
                .scroll_region_up(0, 0, bottom, COLS - 1, 1, TEXT);
        } else {
            self.row += 1;
        }
    }
}

#[derive(Default)]
pub(super) struct Editor {
    text: Vec<char>,
    cursor: usize,
    history: VecDeque<String>,
    recalled: Option<usize>,
    draft: Vec<char>,
}

impl Editor {
    pub fn draw(&self, buffer: &mut ScreenBuffer, row: usize, prefix: &str, attr: Attr) {
        let width = COLS - prefix.len();
        let start = (self.cursor + 1).saturating_sub(width);
        let text: String = self.text.iter().skip(start).take(width).collect();
        buffer.clear_region(row, 0, row, COLS - 1, attr);
        buffer.write_str(row, 0, prefix, attr);
        buffer.write_str(row, prefix.len(), &text, attr);
        buffer.set_cursor(row, prefix.len() + self.cursor - start);
    }

    pub fn submit(&mut self) -> String {
        let command: String = self.text.drain(..).collect();
        self.cursor = 0;
        self.recalled = None;
        self.draft.clear();
        if !command.trim().is_empty() && self.history.back() != Some(&command) {
            if self.history.len() == HISTORY_SIZE {
                self.history.pop_front();
            }
            self.history.push_back(command.clone());
        }
        command
    }

    pub fn edit(&mut self, key: KeyEvent) {
        if key.modifiers.ctrl || key.modifiers.alt {
            return;
        }
        match key.code {
            KeyCode::Char(ch) if !ch.is_control() && self.text.len() < MAX_INPUT_CHARS => {
                self.text.insert(self.cursor, ch);
                self.cursor += 1;
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.text.len() => {
                self.text.remove(self.cursor);
            }
            KeyCode::Up => self.older(),
            KeyCode::Down => self.newer(),
            _ => {}
        }
    }

    fn older(&mut self) {
        let Some(last) = self.history.len().checked_sub(1) else {
            return;
        };
        let index = if let Some(index) = self.recalled {
            index.saturating_sub(1)
        } else {
            self.draft.clone_from(&self.text);
            last
        };
        self.recall(index);
    }

    fn newer(&mut self) {
        let Some(index) = self.recalled else {
            return;
        };
        if index + 1 < self.history.len() {
            self.recall(index + 1);
        } else {
            self.text = std::mem::take(&mut self.draft);
            self.cursor = self.text.len();
            self.recalled = None;
        }
    }

    fn recall(&mut self, index: usize) {
        self.text = self.history[index].chars().collect();
        self.cursor = self.text.len();
        self.recalled = Some(index);
    }
}

//! Interactive input using the same key events as the dot prompt and PRGs.

use std::sync::Arc;

use heritage_dos_console::{KeyCode, KeyEvent};

use super::Session;
use super::command::InputKind;
use super::expression::Value;
use super::screen::Editor;

pub(super) struct Pending {
    kind: InputKind,
    variable: Option<String>,
    pub editor: Editor,
    pub program_line: Option<usize>,
}

impl Session {
    pub(super) fn start_input(
        &mut self,
        kind: InputKind,
        prompt: Option<&str>,
        variable: Option<&str>,
    ) -> Result<(), &'static str> {
        let prompt = if let Some(source) = prompt {
            self.evaluate(source)?.text()?
        } else if kind == InputKind::Wait {
            "Press any key to continue...".to_owned()
        } else {
            String::new()
        };
        if !prompt.is_empty() {
            self.screen.line(&prompt);
        }
        self.pending_input = Some(Pending {
            kind,
            variable: variable.map(str::to_ascii_uppercase),
            editor: Editor::default(),
            program_line: None,
        });
        Ok(())
    }

    pub(super) fn input_key(&mut self, mut pending: Pending, key: KeyEvent) {
        if key.code == KeyCode::Esc && pending.kind != InputKind::Wait {
            if pending.program_line.is_some() {
                self.input_error("Input cancelled", pending.program_line);
            }
            return;
        }
        let result = if pending.kind == InputKind::Wait {
            let text = match key.code {
                KeyCode::Char(ch) => ch.to_string(),
                KeyCode::Enter => "\r".to_owned(),
                KeyCode::Esc => "\x1b".to_owned(),
                KeyCode::Tab => "\t".to_owned(),
                KeyCode::Backspace => "\x08".to_owned(),
                _ => String::new(),
            };
            Ok(Value::Text(text))
        } else if key.code == KeyCode::Enter && !key.modifiers.ctrl && !key.modifiers.alt {
            let text = pending.editor.submit();
            self.screen.line(&text);
            if pending.kind == InputKind::Accept {
                Ok(Value::Text(text))
            } else {
                self.evaluate(&text)
            }
        } else {
            pending.editor.edit(key);
            self.pending_input = Some(pending);
            return;
        };
        match result {
            Ok(value) => {
                if let Some(name) = pending.variable {
                    self.variables.insert(name, Arc::new(value));
                }
            }
            Err(error) => self.input_error(error, pending.program_line),
        }
    }

    fn input_error(&mut self, error: &str, program_line: Option<usize>) {
        if let Some(line) = program_line {
            let program = self
                .programs
                .last()
                .expect("pending input has an active program");
            let file = super::file_name(&program.path);
            self.screen.line(&format!("{file}:{line}: {error}"));
            self.programs.clear();
        } else {
            self.screen.line(error);
        }
    }
}

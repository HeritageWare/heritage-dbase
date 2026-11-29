//! Keyboard-driven ASSIST menus over the dot-prompt console.

use heritage_dos_console::{
    Attr, BoxStyle, COLS, CodePage, Color, KeyCode, KeyEvent, ROWS, ScreenBuffer,
};

use super::screen::Editor;

const BAR: Attr = Attr::new(Color::Black, Color::LightGray);
const MENU: Attr = Attr::new(Color::White, Color::Blue);
const ACTIVE: Attr = Attr::new(Color::Black, Color::Cyan);

struct Menu {
    title: &'static str,
    items: &'static [Item],
}

enum Item {
    Run(&'static str, &'static str),
    Prompt(&'static str, &'static str),
    Exit,
}

impl Item {
    fn label(&self) -> &'static str {
        match self {
            Self::Run(label, _) | Self::Prompt(label, _) => label,
            Self::Exit => "Quit ASSIST",
        }
    }
}

use Item::{Exit, Prompt, Run};

const MENUS: &[Menu] = &[
    Menu {
        title: "Set Up",
        items: &[Prompt("Database file", "USE ")],
    },
    Menu {
        title: "Create",
        items: &[
            Prompt("Database file (Create)", "CREATE "),
            Prompt("Report", "CREATE REPORT "),
        ],
    },
    Menu {
        title: "Update",
        items: &[
            Run("Append", "APPEND"),
            Run("Edit", "EDIT"),
            Run("Browse", "BROWSE"),
        ],
    },
    Menu {
        title: "Position",
        items: &[
            Prompt("Locate", "LOCATE FOR "),
            Run("Go top", "GO TOP"),
            Run("Go bottom", "GO BOTTOM"),
        ],
    },
    Menu {
        title: "Retrieve",
        items: &[
            Run("List", "LIST"),
            Run("Display", "DISPLAY"),
            Prompt("Report", "REPORT FORM "),
        ],
    },
    Menu {
        title: "Organize",
        items: &[Prompt("Index", "INDEX ON "), Run("Pack", "PACK")],
    },
    Menu {
        title: "Modify",
        items: &[Prompt("Command file", "MODIFY COMMAND ")],
    },
    Menu {
        title: "Tools",
        items: &[Run("Directory", "DIR"), Exit],
    },
];

pub(super) enum Action {
    Stay,
    Dispatch(String),
    Exit,
}

pub(super) struct Assist {
    pub buffer: ScreenBuffer,
    menu: usize,
    item: Option<usize>,
    input: Option<(&'static str, Editor)>,
}

impl Assist {
    pub fn new() -> Self {
        Self {
            buffer: ScreenBuffer::new(CodePage::Cp437),
            menu: 0,
            item: Some(0),
            input: None,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.alt || key.modifiers.ctrl {
            return Action::Stay;
        }
        if matches!(key.code, KeyCode::Esc | KeyCode::F(2)) {
            return Action::Exit;
        }

        if let Some((prefix, editor)) = &mut self.input {
            if key.code == KeyCode::Enter {
                let command = format!("{prefix}{}", editor.submit());
                self.input = None;
                return Action::Dispatch(command);
            }
            editor.edit(key);
            return Action::Stay;
        }

        let items = MENUS[self.menu].items;
        match key.code {
            KeyCode::Left | KeyCode::Right => {
                let step = if key.code == KeyCode::Left {
                    MENUS.len() - 1
                } else {
                    1
                };
                self.menu = (self.menu + step) % MENUS.len();
                self.item = Some(0);
            }
            KeyCode::Up => {
                self.item = Some(
                    self.item
                        .map_or(items.len() - 1, |i| (i + items.len() - 1) % items.len()),
                )
            }
            KeyCode::Down => self.item = Some(self.item.map_or(0, |i| (i + 1) % items.len())),
            KeyCode::Enter => {
                let Some(index) = self.item.take() else {
                    self.item = Some(0);
                    return Action::Stay;
                };
                match items[index] {
                    Run(_, command) => return Action::Dispatch(command.to_owned()),
                    Prompt(_, prefix) => self.input = Some((prefix, Editor::default())),
                    Exit => return Action::Exit,
                }
            }
            _ => {}
        }
        Action::Stay
    }

    pub fn draw(&mut self, transcript: &ScreenBuffer) {
        let frame = &mut self.buffer;
        frame.clone_from(transcript);
        frame.clear_region(0, 0, 0, COLS - 1, BAR);
        frame.set_cursor_visible(false);

        let mut column = 0;
        let mut active_column = 0;
        for (index, menu) in MENUS.iter().enumerate() {
            let title = format!(" {} ", menu.title);
            let attr = if index == self.menu {
                active_column = column;
                ACTIVE
            } else {
                BAR
            };
            frame.write_str(0, column, &title, attr);
            column += title.len();
        }

        if let Some(item) = self.item {
            let items = MENUS[self.menu].items;
            let width = items
                .iter()
                .map(|item| item.label().len())
                .max()
                .unwrap_or(0);
            let left = active_column.min(COLS - width - 4);
            let right = left + width + 3;
            frame.clear_region(1, left, items.len() + 2, right, MENU);
            frame.draw_box(1, left, items.len() + 2, right, BoxStyle::Single, MENU);
            for (index, entry) in items.iter().enumerate() {
                let attr = if index == item { ACTIVE } else { MENU };
                frame.write_str(
                    index + 2,
                    left + 1,
                    &format!(" {:<width$} ", entry.label()),
                    attr,
                );
            }
        }
        if let Some((prefix, editor)) = &self.input {
            editor.draw(frame, ROWS - 1, prefix, BAR);
            frame.set_cursor_visible(true);
        }
    }
}

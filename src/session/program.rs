//! Compile PRG control flow and dispatch commands against the current session.

use std::path::PathBuf;

use super::command::word;

pub(super) const MAX_DEPTH: usize = 16;
pub(super) const MAX_STEPS: usize = 100_000;

#[derive(Clone)]
pub(super) enum Operation {
    Command(String),
    Test {
        expression: String,
        otherwise: usize,
    },
    Jump(usize),
}

pub(super) struct Program {
    pub path: PathBuf,
    pub next: usize,
    lines: Vec<(usize, Operation)>,
}

enum Block {
    If(usize),
    Else(usize),
    While(usize),
}

impl Program {
    pub fn compile(path: PathBuf, text: &str) -> Result<Self, String> {
        let mut lines = Vec::new();
        let mut blocks = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let number = index + 1;
            let line = line.trim();
            let (keyword, rest) = word(line);
            let error = |reason| format!("{}:{number}: {reason}", super::file_name(&path));
            let address = lines.len();
            let op = match keyword.to_ascii_uppercase().as_str() {
                "" | "*" | "NOTE" => continue,
                _ if line.starts_with('*') || line.starts_with("&&") => continue,
                "IF" if !rest.is_empty() => {
                    blocks.push(Block::If(address));
                    Operation::Test {
                        expression: rest.to_owned(),
                        otherwise: 0,
                    }
                }
                "ELSE" if rest.is_empty() => match blocks.pop() {
                    Some(Block::If(test)) => {
                        set_target(&mut lines, test, address + 1);
                        blocks.push(Block::Else(address));
                        Operation::Jump(0)
                    }
                    _ => return Err(error("ELSE without matching IF")),
                },
                "ENDIF" if rest.is_empty() => match blocks.pop() {
                    Some(Block::If(test) | Block::Else(test)) => {
                        set_target(&mut lines, test, address);
                        continue;
                    }
                    _ => return Err(error("ENDIF without matching IF")),
                },
                "DO" if word(rest).0.eq_ignore_ascii_case("WHILE") => {
                    let expression = word(rest).1;
                    if expression.is_empty() {
                        return Err(error("DO WHILE needs a condition"));
                    }
                    blocks.push(Block::While(address));
                    Operation::Test {
                        expression: expression.to_owned(),
                        otherwise: 0,
                    }
                }
                "ENDDO" if rest.is_empty() => match blocks.pop() {
                    Some(Block::While(test)) => {
                        set_target(&mut lines, test, address + 1);
                        Operation::Jump(test)
                    }
                    _ => return Err(error("ENDDO without matching DO WHILE")),
                },
                "IF" | "ELSE" | "ENDIF" | "ENDDO" => {
                    return Err(error("Invalid control statement"));
                }
                _ => Operation::Command(line.to_owned()),
            };
            lines.push((number, op));
        }
        if let Some(Block::If(start) | Block::Else(start) | Block::While(start)) = blocks.pop() {
            let number = lines[start].0;
            return Err(format!(
                "{}:{number}: Unclosed control block",
                super::file_name(&path)
            ));
        }
        Ok(Self {
            path,
            next: 0,
            lines,
        })
    }

    pub fn step(&mut self) -> Option<(usize, Operation)> {
        let line = self.lines.get(self.next)?.clone();
        self.next += 1;
        Some(line)
    }
}

fn set_target(lines: &mut [(usize, Operation)], address: usize, target: usize) {
    match &mut lines[address].1 {
        Operation::Test { otherwise, .. } | Operation::Jump(otherwise) => *otherwise = target,
        Operation::Command(_) => unreachable!("control block address"),
    }
}

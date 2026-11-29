//! Compile PRG control flow and dispatch commands against the current session.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use super::command::{self, Command, identifier, word};
use super::expression::{Expression, Value};
use super::variables::Binding;
use super::{Session, file_name, files, fullscreen};
use crate::read_input;

const MAX_DEPTH: usize = 16;
const MAX_STEPS: usize = 100_000;
const MAX_BLOCK_DEPTH: usize = 256;

#[derive(Clone)]
enum Operation {
    Command(String),
    Test {
        expression: String,
        otherwise: usize,
    },
    Jump(usize),
}

#[derive(Default)]
struct Routine {
    lines: Vec<(usize, Operation)>,
}

pub(super) struct Program {
    path: PathBuf,
    routines: Vec<Routine>,
    procedures: HashMap<String, usize>,
}

pub(super) struct Frame {
    program: Arc<Program>,
    routine: usize,
    next: usize,
    arguments: Option<Vec<Binding>>,
}

enum Block {
    If(usize),
    Else(usize),
    While {
        test: usize,
        exits: Vec<usize>,
    },
    Case {
        line: usize,
        test: Option<usize>,
        ends: Vec<usize>,
        otherwise: bool,
    },
}

impl Program {
    fn compile(path: PathBuf, text: &str) -> Result<Self, String> {
        let mut routines = vec![Routine::default()];
        let mut procedures = HashMap::new();
        let mut blocks = Vec::new();
        for (index, source) in text.lines().enumerate() {
            let number = index + 1;
            let line = without_comment(source).trim();
            let (keyword, rest) = word(line);
            let keyword = keyword.to_ascii_uppercase();
            if line.starts_with('*') || matches!(keyword.as_str(), "" | "NOTE") {
                continue;
            }
            let error = |reason| format!("{}:{number}: {reason}", file_name(&path));
            if matches!(keyword.as_str(), "PROCEDURE" | "PROC") {
                if !blocks.is_empty() || !identifier(rest) {
                    return Err(error("Invalid PROCEDURE declaration"));
                }
                if procedures
                    .insert(rest.to_ascii_uppercase(), routines.len())
                    .is_some()
                {
                    return Err(error("Duplicate PROCEDURE name"));
                }
                routines.push(Routine::default());
                continue;
            }
            let lines = &mut routines.last_mut().expect("main routine").lines;
            compile_line(lines, &mut blocks, number, line, &keyword, rest).map_err(error)?;
        }
        if let Some(block) = blocks.last() {
            let lines = &routines.last().expect("main routine").lines;
            let number = match *block {
                Block::If(start) | Block::Else(start) | Block::While { test: start, .. } => {
                    lines[start].0
                }
                Block::Case { line, .. } => line,
            };
            return Err(format!(
                "{}:{number}: Unclosed control block",
                file_name(&path)
            ));
        }
        Ok(Self {
            path,
            routines,
            procedures,
        })
    }

    fn procedure(&self, uppercase_name: &str) -> Option<usize> {
        self.procedures.get(uppercase_name).copied()
    }
}

fn without_comment(line: &str) -> &str {
    let mut quote = None;
    for (index, ch) in line.char_indices() {
        match (quote, ch) {
            (Some(active), ch) if active == ch => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None, '&') if line[index..].starts_with("&&") => return &line[..index],
            _ => {}
        }
    }
    line
}

fn compile_line(
    lines: &mut Vec<(usize, Operation)>,
    blocks: &mut Vec<Block>,
    number: usize,
    line: &str,
    keyword: &str,
    rest: &str,
) -> Result<(), &'static str> {
    let address = lines.len();
    if matches!(
        blocks.last(),
        Some(Block::Case {
            test: None,
            otherwise: false,
            ..
        })
    ) && keyword != "CASE"
    {
        return Err("DO CASE must begin with CASE");
    }
    let (kind, condition) = if keyword == "DO" {
        word(rest)
    } else {
        ("", "")
    };
    let operation = match keyword {
        "IF" if !rest.is_empty() => {
            blocks.push(Block::If(address));
            test(rest)?
        }
        "ELSE" if rest.is_empty() => match blocks.pop() {
            Some(Block::If(test)) => {
                set_target(lines, test, address + 1);
                blocks.push(Block::Else(address));
                Operation::Jump(0)
            }
            _ => return Err("ELSE without matching IF"),
        },
        "ENDIF" if rest.is_empty() => match blocks.pop() {
            Some(Block::If(test) | Block::Else(test)) => {
                set_target(lines, test, address);
                return Ok(());
            }
            _ => return Err("ENDIF without matching IF"),
        },
        "DO" if kind.eq_ignore_ascii_case("WHILE") || kind.eq_ignore_ascii_case("WHIL") => {
            blocks.push(Block::While {
                test: address,
                exits: Vec::new(),
            });
            test(condition)?
        }
        "ENDDO" if rest.is_empty() => match blocks.pop() {
            Some(Block::While { test, exits }) => {
                set_target(lines, test, address + 1);
                for exit in exits {
                    set_target(lines, exit, address + 1);
                }
                Operation::Jump(test)
            }
            _ => return Err("ENDDO without matching DO WHILE"),
        },
        "LOOP" | "EXIT" if rest.is_empty() => {
            let Some(Block::While { test, exits }) = blocks
                .iter_mut()
                .rev()
                .find(|block| matches!(block, Block::While { .. }))
            else {
                return Err("LOOP or EXIT without matching DO WHILE");
            };
            if keyword == "LOOP" {
                Operation::Jump(*test)
            } else {
                exits.push(address);
                Operation::Jump(0)
            }
        }
        "DO" if kind.eq_ignore_ascii_case("CASE") => {
            if !condition.is_empty() {
                return Err("Invalid DO CASE statement");
            }
            blocks.push(Block::Case {
                line: number,
                test: None,
                ends: Vec::new(),
                otherwise: false,
            });
            check_block_depth(blocks)?;
            return Ok(());
        }
        "CASE" | "OTHERWISE" | "OTHE" => {
            let Some(Block::Case {
                test: previous,
                ends,
                otherwise,
                ..
            }) = blocks.last_mut()
            else {
                return Err("CASE or OTHERWISE without matching DO CASE");
            };
            if *otherwise {
                return Err("CASE or OTHERWISE after OTHERWISE");
            }
            if let Some(previous) = *previous {
                set_target(lines, previous, address + 1);
                ends.push(address);
                lines.push((number, Operation::Jump(0)));
            }
            if keyword != "CASE" {
                if !rest.is_empty() {
                    return Err("Invalid OTHERWISE statement");
                }
                *otherwise = true;
                *previous = None;
                return Ok(());
            }
            *previous = Some(lines.len());
            test(rest)?
        }
        "ENDCASE" | "ENDC" if rest.is_empty() => match blocks.pop() {
            Some(Block::Case { test, ends, .. }) => {
                for jump in test.into_iter().chain(ends) {
                    set_target(lines, jump, address);
                }
                return Ok(());
            }
            _ => return Err("ENDCASE without matching DO CASE"),
        },
        "IF" | "ELSE" | "ENDIF" | "ENDDO" | "LOOP" | "EXIT" | "ENDCASE" | "ENDC" => {
            return Err("Invalid control statement");
        }
        _ => Operation::Command(line.to_owned()),
    };
    check_block_depth(blocks)?;
    lines.push((number, operation));
    Ok(())
}

fn test(expression: &str) -> Result<Operation, &'static str> {
    Expression::validate_syntax(expression)?;
    Ok(Operation::Test {
        expression: expression.to_owned(),
        otherwise: 0,
    })
}

fn check_block_depth(blocks: &[Block]) -> Result<(), &'static str> {
    if blocks.len() > MAX_BLOCK_DEPTH {
        return Err("PRG control block limit exceeded");
    }
    Ok(())
}

fn set_target(lines: &mut [(usize, Operation)], address: usize, target: usize) {
    match &mut lines[address].1 {
        Operation::Test { otherwise, .. } | Operation::Jump(otherwise) => *otherwise = target,
        Operation::Command(_) => unreachable!("control block address"),
    }
}

fn workspace_program_path(directory: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.replace('\\', "/");
    let outside = "Program file must be inside the working directory";
    if Path::new(&name).components().any(|part| match part {
        Component::Normal(part) => part.to_string_lossy().contains(':'),
        Component::CurDir => false,
        _ => true,
    }) {
        return Err(outside.into());
    }
    let root = directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let relative =
        files::named_path(Path::new(""), &name, "prg").map_err(|error| error.to_string())?;
    let mut path = root.clone();
    for component in relative.components() {
        if let Component::Normal(component) = component {
            path = files::resolve(&path.join(component))
                .and_then(|found| found.canonicalize())
                .map_err(|error| error.to_string())?;
            if !path.starts_with(&root) {
                return Err(outside.into());
            }
        }
    }
    Ok(path)
}

impl Session {
    /// Starts a command file in the current session. WITH arguments use dot-prompt expressions.
    pub fn start_program(&mut self, name: &str, with: Option<&str>) -> Result<(), String> {
        if !self.program_ready() || !self.programs.is_empty() {
            return Err("Session must be at the dot prompt".into());
        }
        let arguments = with
            .map(command::arguments)
            .transpose()?
            .unwrap_or_default();
        self.execute(Command::Do(name, arguments))?;
        self.run_programs();
        self.refresh_prompt();
        Ok(())
    }

    fn load_program(&self, name: &str, command: &str) -> Result<Arc<Program>, String> {
        let path = workspace_program_path(&self.directory, name)
            .map_err(|error| format!("Cannot {command} {name}: {error}"))?;
        let bytes = read_input(&path, fullscreen::MAX_PROGRAM_BYTES)
            .map_err(|error| format!("Cannot {command} {name}: {error}"))?;
        Program::compile(path, &fullscreen::program_text(&bytes)).map(Arc::new)
    }

    pub(super) fn set_procedure(&mut self, name: Option<&str>) -> Result<(), String> {
        self.procedure_file = name
            .map(|name| self.load_program(name, "SET PROCEDURE TO"))
            .transpose()?;
        Ok(())
    }

    pub(super) fn open_program(&mut self, name: &str, sources: &[&str]) -> Result<(), String> {
        if self.programs.len() >= MAX_DEPTH {
            return Err("PRG nesting limit exceeded".into());
        }
        let arguments = sources
            .iter()
            .map(|source| self.program_argument(source))
            .collect::<Result<_, _>>()?;
        let uppercase = name.to_ascii_uppercase();
        let local = self.programs.last().map(|frame| &frame.program);
        let library = self.procedure_file.as_ref();
        let procedure = local.into_iter().chain(library).find_map(|program| {
            program
                .procedure(&uppercase)
                .map(|routine| (Arc::clone(program), routine))
        });
        let (program, routine) = match procedure {
            Some(procedure) => procedure,
            None => (self.load_program(name, "DO")?, 0),
        };
        if self.programs.is_empty() {
            self.program_steps = 0;
        }
        self.variables.push();
        self.programs.push(Frame {
            program,
            routine,
            next: 0,
            arguments: Some(arguments),
        });
        Ok(())
    }

    fn program_argument(&self, source: &str) -> Result<Binding, &'static str> {
        let direct = match source.trim().split_once("->") {
            Some((alias, name)) if alias.trim().eq_ignore_ascii_case("M") => Some(name.trim()),
            None if !self.area().ok().is_some_and(|area| {
                area.table()
                    .fields()
                    .iter()
                    .any(|field| field.name().eq_ignore_ascii_case(source.trim()))
            }) =>
            {
                Some(source.trim())
            }
            _ => None,
        };
        if let Some(name) = direct.filter(|name| identifier(name))
            && let Some(binding) = self.variables.reference(&name.to_ascii_uppercase())
        {
            return Ok(binding);
        }
        Ok(Binding::from_value(self.evaluate(source)?))
    }

    pub(super) fn parameters(&mut self, names: Vec<&str>) -> Result<(), &'static str> {
        let frame = self
            .programs
            .last_mut()
            .ok_or("PARAMETERS requires an active PRG")?;
        let arguments = frame
            .arguments
            .take()
            .ok_or("PARAMETERS already executed")?;
        if arguments.len() > names.len() {
            return Err("Too many parameters");
        }
        let mut arguments = arguments.into_iter();
        for name in names {
            self.variables.bind(
                name,
                arguments
                    .next()
                    .unwrap_or_else(|| Binding::from_value(Value::Logical(false))),
            );
        }
        Ok(())
    }

    pub(super) fn return_from_program(&mut self, master: bool) -> Result<(), &'static str> {
        if self.programs.is_empty() {
            return Err("RETURN requires an active PRG");
        }
        self.pop_program();
        while master && self.programs.len() > 1 {
            self.pop_program();
        }
        Ok(())
    }

    fn pop_program(&mut self) {
        self.programs.pop();
        self.variables.pop();
    }

    pub(super) fn abort_programs(&mut self) {
        while !self.programs.is_empty() {
            self.pop_program();
        }
        self.gets.clear();
    }

    pub(super) fn program_error(&mut self, line: usize, error: &str) {
        let frame = self.programs.last().expect("active PRG");
        let file = file_name(&frame.program.path);
        self.screen.line(&format!("{file}:{line}: {error}"));
        self.abort_programs();
    }

    fn program_ready(&self) -> bool {
        !self.finished
            && self.fullscreen.is_none()
            && self.pending_input.is_none()
            && self.pending_read.is_none()
            && self.print_output.is_none()
            && self.label_sample.is_none()
            && self.assist.is_none()
    }

    pub(super) fn run_programs(&mut self) {
        while self.program_ready() {
            let Some(frame) = self.programs.last_mut() else {
                break;
            };
            let Some((line, operation)) = frame.program.routines[frame.routine]
                .lines
                .get(frame.next)
                .cloned()
            else {
                self.pop_program();
                continue;
            };
            frame.next += 1;
            self.program_steps += 1;
            let result = if self.program_steps > MAX_STEPS {
                Err("PRG instruction limit exceeded".into())
            } else {
                self.execute_operation(operation)
            };
            if let Some(pending) = &mut self.pending_input {
                pending.program_line = Some(line);
            }
            if let Some(pending) = &mut self.pending_read {
                pending.program_line = Some(line);
            }
            if let Err(error) = result {
                self.program_error(line, &error);
            }
        }
    }

    fn execute_operation(&mut self, operation: Operation) -> Result<(), String> {
        let target = match operation {
            Operation::Command(command) => return self.dispatch(&command),
            Operation::Test {
                expression,
                otherwise,
            } => {
                if self.evaluate(&expression)?.logical()? {
                    return Ok(());
                }
                otherwise
            }
            Operation::Jump(target) => target,
        };
        self.programs.last_mut().expect("active PRG").next = target;
        Ok(())
    }
}

//! Command grammar for the read-only dot prompt.

use crate::runtime::dbase3::{Command as Navigation, Error as NavigationError};

pub(super) const SYNTAX: &str = "Syntax error";

pub(super) enum Command<'a> {
    Use(Option<&'a str>),
    Navigate(Navigation),
    SetStatus(bool),
    SetHeading(bool),
    List {
        scope: Scope,
        off: bool,
        filter: Option<&'a str>,
    },
    Structure,
    Status,
    Locate(&'a str),
    Continue,
    Count(Option<&'a str>),
    Print(&'a str),
    Dir,
    Clear,
    Help,
    Quit,
}

#[derive(Clone, Copy)]
pub(super) enum Scope {
    Current,
    All,
    Next(usize),
    Record(usize),
}

impl<'a> Command<'a> {
    pub(super) fn parse(line: &'a str) -> Result<Self, String> {
        let line = line.trim();
        if let Some(expression) = line.strip_prefix('?') {
            return Ok(Self::Print(expression));
        }

        let (command, rest) = word(line);
        match command.to_ascii_uppercase().as_str() {
            "USE" => Ok(Self::Use(filename(rest)?)),
            "GO" | "GOTO" if rest.eq_ignore_ascii_case("BOTT") => navigation("GO BOTTOM"),
            "GO" | "GOTO" | "SKIP" => navigation(line),
            "SET" => setting(rest),
            "LIST" => list(rest).map_err(str::to_owned),
            "DISPLAY" | "DISP" => display(rest).map_err(str::to_owned),
            "LOCATE" | "LOCA" => filter(rest)?
                .map(Self::Locate)
                .ok_or_else(|| SYNTAX.to_owned()),
            "COUNT" | "COUN" => Ok(Self::Count(filter(rest)?)),
            "CONTINUE" | "CONT" => no_operands(rest, Self::Continue),
            "DIR" => no_operands(rest, Self::Dir),
            "CLEAR" | "CLEA" => no_operands(rest, Self::Clear),
            "HELP" => no_operands(rest, Self::Help),
            "QUIT" => no_operands(rest, Self::Quit),
            _ => Err("Unrecognized command".to_owned()),
        }
    }
}

fn word(input: &str) -> (&str, &str) {
    let length = input.find(char::is_whitespace).unwrap_or(input.len());
    (&input[..length], input[length..].trim_start())
}

fn no_operands<'a>(rest: &str, command: Command<'a>) -> Result<Command<'a>, String> {
    if rest.is_empty() {
        Ok(command)
    } else {
        Err(SYNTAX.to_owned())
    }
}

fn filename(input: &str) -> Result<Option<&str>, &'static str> {
    let Some(first) = input.chars().next() else {
        return Ok(None);
    };
    let name = match first {
        '"' | '\'' => input[1..].strip_suffix(first).ok_or(SYNTAX)?,
        _ if word(input).1.is_empty() => input,
        _ => return Err(SYNTAX),
    };
    if name.is_empty() || (matches!(first, '"' | '\'') && name.contains(first)) {
        return Err(SYNTAX);
    }
    Ok(Some(name))
}

fn navigation<'a>(line: &str) -> Result<Command<'a>, String> {
    line.parse::<Navigation>()
        .map(Command::Navigate)
        .map_err(|error| match error {
            NavigationError::Syntax => SYNTAX.to_owned(),
            _ => error.to_string(),
        })
}

fn setting(input: &str) -> Result<Command<'_>, String> {
    let (setting, value) = word(input);
    let enabled = match value.to_ascii_uppercase().as_str() {
        "ON" => true,
        "OFF" => false,
        _ => return Err(SYNTAX.to_owned()),
    };
    match setting.to_ascii_uppercase().as_str() {
        "DELETED" | "DELE" => Ok(Command::Navigate(Navigation::SetDeleted(enabled))),
        "STATUS" | "STAT" => Ok(Command::SetStatus(enabled)),
        "HEADING" | "HEAD" => Ok(Command::SetHeading(enabled)),
        _ => Err(SYNTAX.to_owned()),
    }
}

fn list(input: &str) -> Result<Command<'_>, &'static str> {
    let (first, rest) = word(input);
    if matches!(first.to_ascii_uppercase().as_str(), "STRUCTURE" | "STRU") && rest.is_empty() {
        return Ok(Command::Structure);
    }
    let off = first.eq_ignore_ascii_case("OFF");
    Ok(Command::List {
        scope: Scope::All,
        off,
        filter: filter(if off { rest } else { input })?,
    })
}

fn display(input: &str) -> Result<Command<'_>, &'static str> {
    let (first, rest) = word(input);
    let (scope, off) = match first.to_ascii_uppercase().as_str() {
        "STRUCTURE" | "STRU" if rest.is_empty() => return Ok(Command::Structure),
        "STATUS" | "STAT" if rest.is_empty() => return Ok(Command::Status),
        "" | "OFF" => (Scope::Current, input),
        "ALL" => (Scope::All, rest),
        "NEXT" | "RECORD" | "RECO" => {
            let (number, off) = word(rest);
            let number = number.parse().map_err(|_| SYNTAX)?;
            let scope = if first.eq_ignore_ascii_case("NEXT") {
                Scope::Next(number)
            } else {
                Scope::Record(number)
            };
            (scope, off)
        }
        _ => return Err(SYNTAX),
    };

    if !off.is_empty() && !off.eq_ignore_ascii_case("OFF") {
        return Err(SYNTAX);
    }
    Ok(Command::List {
        scope,
        off: !off.is_empty(),
        filter: None,
    })
}

fn filter(input: &str) -> Result<Option<&str>, &'static str> {
    let (keyword, rest) = word(input);
    if input.is_empty() {
        Ok(None)
    } else if keyword.eq_ignore_ascii_case("FOR") && !rest.is_empty() {
        Ok(Some(rest))
    } else {
        Err(SYNTAX)
    }
}

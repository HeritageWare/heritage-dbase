//! Command grammar for the dot prompt.

use crate::runtime::dbase3::{Command as Navigation, Error as NavigationError};

pub(super) const SYNTAX: &str = "Syntax error";

pub(super) enum Command<'a> {
    Select(&'a str),
    Assist,
    Use(Option<(&'a str, Option<&'a str>)>),
    Create(&'a str),
    Append {
        blank: bool,
    },
    Edit(Option<usize>),
    Browse,
    Mark {
        deleted: bool,
        scope: Scope,
        filter: Option<&'a str>,
    },
    Replace {
        field: &'a str,
        value: &'a str,
        filter: Option<&'a str>,
    },
    Pack,
    Index {
        expression: &'a str,
        file: &'a str,
    },
    SetIndex(Option<&'a str>),
    Seek(&'a str),
    Modify(&'a str),
    Do(&'a str),
    Navigate(Navigation),
    SetStatus(bool),
    SetHeading(bool),
    List {
        scope: Scope,
        off: bool,
        columns: Option<&'a str>,
        filter: Option<&'a str>,
    },
    Structure,
    Status(Option<&'a str>),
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
            "SELECT" | "SELE" => Ok(Self::Select(required_filename(rest)?)),
            "ASSIST" | "ASSI" => no_operands(rest, Self::Assist),
            "USE" => Ok(Self::Use(use_operands(rest)?)),
            "CREATE" | "CREA" => Ok(Self::Create(required_filename(rest)?)),
            "APPEND" | "APPE" if rest.eq_ignore_ascii_case("BLANK") => {
                Ok(Self::Append { blank: true })
            }
            "APPEND" | "APPE" => no_operands(rest, Self::Append { blank: false }),
            "EDIT" => Ok(Self::Edit(if rest.is_empty() {
                None
            } else {
                Some(rest.parse().map_err(|_| SYNTAX)?)
            })),
            "BROWSE" | "BROW" => no_operands(rest, Self::Browse),
            "DELETE" | "DELE" => mark(rest, true),
            "RECALL" | "RECA" => mark(rest, false),
            "REPLACE" | "REPL" => replace(rest),
            "PACK" => no_operands(rest, Self::Pack),
            "INDEX" | "INDE" => index(rest),
            "SEEK" if !rest.is_empty() => Ok(Self::Seek(rest)),
            "SEEK" => Err(SYNTAX.into()),
            "MODIFY" | "MODI" => {
                let (kind, name) = word(rest);
                if !kind.eq_ignore_ascii_case("COMMAND") && !kind.eq_ignore_ascii_case("COMM") {
                    return Err(SYNTAX.into());
                }
                Ok(Self::Modify(required_filename(name)?))
            }
            "DO" => Ok(Self::Do(required_filename(rest)?)),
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
    pub(super) fn requires_dbase3(&self) -> bool {
        matches!(
            self,
            Self::Assist
                | Self::Select(_)
                | Self::Status(Some(_))
                | Self::Use(Some((_, Some(_))))
                | Self::Index { .. }
                | Self::SetIndex(_)
                | Self::Seek(_)
                | Self::Modify(_)
                | Self::Do(_)
        )
    }
}

pub(super) fn word(input: &str) -> (&str, &str) {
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

fn filename_prefix(input: &str) -> Result<(&str, &str), &'static str> {
    let first = input.chars().next().ok_or(SYNTAX)?;
    let (name, rest) = match first {
        '"' | '\'' => {
            let after_quote = &input[1..];
            let end = after_quote.find(first).ok_or(SYNTAX)?;
            let (name, tail) = after_quote.split_at(end);
            let tail = &tail[1..];
            if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
                return Err(SYNTAX);
            }
            (name, tail.trim_start())
        }
        _ => word(input),
    };
    if name.is_empty() {
        Err(SYNTAX)
    } else {
        Ok((name, rest))
    }
}

fn filename(input: &str) -> Result<Option<&str>, &'static str> {
    if input.is_empty() {
        return Ok(None);
    }
    let (name, rest) = filename_prefix(input)?;
    if !rest.is_empty() {
        return Err(SYNTAX);
    }
    Ok(Some(name))
}

fn required_filename(input: &str) -> Result<&str, &'static str> {
    filename(input)?.ok_or(SYNTAX)
}

fn use_operands(input: &str) -> Result<Option<(&str, Option<&str>)>, &'static str> {
    if input.is_empty() {
        return Ok(None);
    }
    let (table, rest) = filename_prefix(input)?;
    if rest.is_empty() {
        return Ok(Some((table, None)));
    }
    let (keyword, name) = word(rest);
    if !keyword.eq_ignore_ascii_case("INDEX") {
        return Err(SYNTAX);
    }
    Ok(Some((table, Some(required_filename(name)?))))
}

fn mark(input: &str, deleted: bool) -> Result<Command<'_>, String> {
    let (keyword, rest) = word(input);
    let (scope, filter) = match keyword.to_ascii_uppercase().as_str() {
        "" => (Scope::Current, None),
        "ALL" if rest.is_empty() => (Scope::All, None),
        "RECORD" | "RECO" => (Scope::Record(rest.parse().map_err(|_| SYNTAX)?), None),
        "FOR" if !rest.is_empty() => (Scope::All, Some(rest)),
        _ => return Err(SYNTAX.into()),
    };
    Ok(Command::Mark {
        deleted,
        scope,
        filter,
    })
}

fn replace(input: &str) -> Result<Command<'_>, String> {
    let (field, rest) = word(input);
    let (keyword, source) = word(rest);
    if !keyword.eq_ignore_ascii_case("WITH") || source.is_empty() {
        return Err(SYNTAX.into());
    }
    let (value, filter) = match split_keyword(source, "FOR") {
        Some((value, expression)) if !value.is_empty() && !expression.is_empty() => {
            (value, Some(expression))
        }
        Some(_) => return Err(SYNTAX.into()),
        None => (source, None),
    };
    Ok(Command::Replace {
        field,
        value,
        filter,
    })
}

fn index(input: &str) -> Result<Command<'_>, String> {
    let (keyword, rest) = word(input);
    let (expression, file) = split_keyword(rest, "TO").ok_or(SYNTAX)?;
    if !keyword.eq_ignore_ascii_case("ON") || expression.is_empty() {
        return Err(SYNTAX.into());
    }
    Ok(Command::Index {
        expression,
        file: required_filename(file)?,
    })
}

fn split_keyword<'a>(source: &'a str, keyword: &str) -> Option<(&'a str, &'a str)> {
    let mut quote = None;
    let mut depth = 0usize;
    let mut boundary = true;
    for (index, ch) in source.char_indices() {
        match (quote, ch) {
            (Some(current), ch) if current == ch => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(ch),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, _) if index > 0 && depth == 0 && boundary => {
                let (candidate, remainder) = word(&source[index..]);
                if candidate.eq_ignore_ascii_case(keyword) {
                    return Some((source[..index].trim_end(), remainder));
                }
            }
            _ => {}
        }
        boundary = ch.is_whitespace();
    }
    None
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
    if matches!(setting.to_ascii_uppercase().as_str(), "INDEX" | "INDE") {
        let (keyword, name) = word(value);
        if !keyword.eq_ignore_ascii_case("TO") {
            return Err(SYNTAX.into());
        }
        return Ok(Command::SetIndex(filename(name)?));
    }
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
    listing(Scope::All, input)
}

fn display(input: &str) -> Result<Command<'_>, &'static str> {
    let (first, rest) = word(input);
    let (scope, tail) = match first.to_ascii_uppercase().as_str() {
        "STRUCTURE" | "STRU" if rest.is_empty() => return Ok(Command::Structure),
        "STATUS" | "STAT" => return Ok(Command::Status(filename(rest)?)),
        "ALL" => (Scope::All, rest),
        "NEXT" | "RECORD" | "RECO" => {
            let (number, tail) = word(rest);
            let number = number.parse().map_err(|_| SYNTAX)?;
            let scope = if first.eq_ignore_ascii_case("NEXT") {
                Scope::Next(number)
            } else {
                Scope::Record(number)
            };
            (scope, tail)
        }
        _ => (Scope::Current, input),
    };
    listing(scope, tail)
}

fn listing(scope: Scope, input: &str) -> Result<Command<'_>, &'static str> {
    let (first, tail) = word(input);
    let (columns, filter) = if first.eq_ignore_ascii_case("FOR") {
        ("", Some(tail))
    } else {
        split_keyword(input, "FOR").map_or((input, None), |(columns, predicate)| {
            (columns, Some(predicate))
        })
    };
    if filter == Some("") {
        return Err(SYNTAX);
    }
    let (first, tail) = word(columns);
    let (off, columns) = if first.eq_ignore_ascii_case("OFF") {
        (true, tail)
    } else if let Some((columns, "")) = split_keyword(columns, "OFF") {
        (true, columns)
    } else {
        (false, columns)
    };
    Ok(Command::List {
        scope,
        off,
        columns: (!columns.is_empty()).then_some(columns),
        filter,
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

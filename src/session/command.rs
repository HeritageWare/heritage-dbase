//! Command grammar for the dot prompt.

use crate::runtime::dbase3::{Command as Navigation, Error as NavigationError};

use super::expression::{Expression, quoted_text};

pub(super) const SYNTAX: &str = "Syntax error";

pub(super) enum Command<'a> {
    Select(&'a str),
    Assist,
    Use(Option<(&'a str, Option<&'a str>)>),
    Create(&'a str),
    EditReport {
        name: &'a str,
        create: bool,
    },
    Report(ReportForm<'a>),
    EditLabel {
        name: &'a str,
        create: bool,
    },
    Label(LabelForm<'a>),
    Append {
        blank: bool,
    },
    Edit(Option<usize>),
    EditScope(Scope),
    Change {
        fields: Option<Vec<&'a str>>,
        scan: Scan<'a>,
    },
    Browse(Browse<'a>),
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
    Update {
        key: &'a str,
        alias: &'a str,
        replacements: Vec<(&'a str, &'a str)>,
    },
    Pack,
    Zap,
    SetFilter(Option<&'a str>),
    Aggregate(Aggregate<'a>),
    Copy {
        file: &'a str,
        fields: Option<Vec<&'a str>>,
        scan: Scan<'a>,
        format: TransferFormat,
    },
    CopyStructure {
        file: &'a str,
        fields: Option<Vec<&'a str>>,
    },
    AppendFrom {
        file: &'a str,
        filter: Option<&'a str>,
        format: TransferFormat,
    },
    Sort {
        file: &'a str,
        field: &'a str,
        descending: bool,
        filter: Option<&'a str>,
    },
    Store(&'a str, Vec<&'a str>),
    Input(InputKind, Option<&'a str>, Option<&'a str>),
    Index {
        expression: &'a str,
        file: &'a str,
    },
    SetIndex(Option<&'a str>),
    SetRelation(Option<(&'a str, &'a str)>),
    Seek(&'a str),
    Find(String),
    Modify(&'a str),
    Do(&'a str, Vec<&'a str>),
    SetProcedure(Option<&'a str>),
    Parameters(Vec<&'a str>),
    Return {
        master: bool,
    },
    Private(VariableList<'a>),
    Public(Vec<&'a str>),
    Release(VariableList<'a>),
    At(Positioned<'a>),
    Read,
    Navigate(Navigation),
    SetStatus(bool),
    SetHeading(bool),
    SetExact(bool),
    SetSafety(bool),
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

pub(super) enum VariableList<'a> {
    Names(Vec<&'a str>),
    All,
    Like(&'a str),
    Except(&'a str),
}

pub(super) struct Positioned<'a> {
    pub row: &'a str,
    pub column: &'a str,
    pub say: Option<&'a str>,
    pub get: Option<(&'a str, Option<&'a str>)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ReportForm<'a> {
    pub name: &'a str,
    pub heading: Option<String>,
    pub filter: Option<&'a str>,
    pub plain: bool,
    pub noeject: bool,
    pub output: Option<&'a str>,
}

pub(super) struct LabelForm<'a> {
    pub name: &'a str,
    pub scan: Scan<'a>,
    pub sample: bool,
    pub output: Option<&'a str>,
}

pub(super) struct Aggregate<'a> {
    pub average: bool,
    pub columns: Option<&'a str>,
    pub scan: Scan<'a>,
    pub variables: Option<Vec<&'a str>>,
}

#[derive(Debug, Default)]
pub(super) struct Scan<'a> {
    pub scope: Option<Scope>,
    pub filter: Option<&'a str>,
    pub while_true: Option<&'a str>,
}

#[derive(Debug, Default)]
pub(super) struct Browse<'a> {
    pub fields: Option<Vec<&'a str>>,
    pub noappend: bool,
    pub nofollow: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransferFormat {
    #[default]
    Dbf,
    Sdf,
    Delimited {
        separator: u8,
        quote: Option<u8>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InputKind {
    Wait,
    Accept,
    Input,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Scope {
    Current,
    All,
    Rest,
    Next(usize),
    Record(usize),
}

impl<'a> Command<'a> {
    pub(super) fn parse(line: &'a str) -> Result<Self, String> {
        let line = line.trim();
        if let Some(expression) = line.strip_prefix('?') {
            return Ok(Self::Print(expression));
        }
        if let Some(operands) = line.strip_prefix('@') {
            return Ok(Self::At(positioned(operands.trim_start())?));
        }

        let (command, rest) = word(line);
        match command.to_ascii_uppercase().as_str() {
            "SELECT" | "SELE" => Ok(Self::Select(required_filename(rest)?)),
            "ASSIST" | "ASSI" => no_operands(rest, Self::Assist),
            "USE" => Ok(Self::Use(use_operands(rest)?)),
            "CREATE" | "CREA" => {
                let (kind, name) = word(rest);
                if kind.eq_ignore_ascii_case("REPORT") && !name.is_empty() {
                    Ok(Self::EditReport {
                        name: required_filename(name)?,
                        create: true,
                    })
                } else if kind.eq_ignore_ascii_case("LABEL") && !name.is_empty() {
                    Ok(Self::EditLabel {
                        name: required_filename(name)?,
                        create: true,
                    })
                } else {
                    Ok(Self::Create(required_filename(rest)?))
                }
            }
            "REPORT" | "REPO" => Ok(Self::Report(report_form(rest)?)),
            "LABEL" | "LABE" => Ok(Self::Label(label_form(rest)?)),
            "APPEND" | "APPE" if rest.eq_ignore_ascii_case("BLANK") => {
                Ok(Self::Append { blank: true })
            }
            "APPEND" | "APPE" if word(rest).0.eq_ignore_ascii_case("FROM") => {
                transfer(word(rest).1, false).map_err(str::to_owned)
            }
            "APPEND" | "APPE" => no_operands(rest, Self::Append { blank: false }),
            "EDIT" if starts_with_keyword(rest, SCOPES) => {
                let (keyword, operands) = word(rest);
                let (scope, tail) = scope(&keyword.to_ascii_uppercase(), operands)?;
                no_operands(tail, Self::EditScope(scope))
            }
            "EDIT" => Ok(Self::Edit(if rest.is_empty() {
                None
            } else {
                Some(rest.parse().map_err(|_| SYNTAX)?)
            })),
            "CHANGE" | "CHAN" => change(rest).map_err(str::to_owned),
            "BROWSE" | "BROW" => Ok(Self::Browse(browse(rest)?)),
            "DELETE" | "DELE" => mark(rest, true),
            "RECALL" | "RECA" => mark(rest, false),
            "REPLACE" | "REPL" => replace(rest),
            "UPDATE" | "UPDA" => update(rest).map_err(str::to_owned),
            "PACK" => no_operands(rest, Self::Pack),
            "ZAP" => no_operands(rest, Self::Zap),
            "SUM" => Ok(Self::Aggregate(aggregate(rest, false)?)),
            "AVERAGE" | "AVER" => Ok(Self::Aggregate(aggregate(rest, true)?)),
            "COPY" => {
                let (keyword, source) = word(rest);
                if keyword.eq_ignore_ascii_case("STRUCTURE") || keyword.eq_ignore_ascii_case("STRU")
                {
                    return copy_structure(source).map_err(str::to_owned);
                }
                if !keyword.eq_ignore_ascii_case("TO") {
                    return Err(SYNTAX.into());
                }
                transfer(source, true).map_err(str::to_owned)
            }
            "SORT" => sort(rest).map_err(str::to_owned),
            "STORE" | "STOR" => {
                let (source, names) = split_keyword(rest, "TO").ok_or(SYNTAX)?;
                Ok(Self::Store(source, identifiers(names)?))
            }
            "WAIT" => input(rest, InputKind::Wait).map_err(str::to_owned),
            "ACCEPT" | "ACCE" => input(rest, InputKind::Accept).map_err(str::to_owned),
            "INPUT" | "INPU" => input(rest, InputKind::Input).map_err(str::to_owned),
            "FIND" => {
                if rest.is_empty() {
                    return Err(SYNTAX.into());
                }
                let literal = if rest.starts_with(['\'', '"']) {
                    let (value, tail) = quoted_text(rest)?;
                    if !tail.is_empty() {
                        return Err(SYNTAX.into());
                    }
                    value
                } else {
                    rest.to_owned()
                };
                Ok(Self::Find(literal))
            }
            "INDEX" | "INDE" => index(rest),
            "SEEK" if !rest.is_empty() => Ok(Self::Seek(rest)),
            "SEEK" => Err(SYNTAX.into()),
            "MODIFY" | "MODI" => {
                let (kind, name) = word(rest);
                if kind.eq_ignore_ascii_case("REPORT") {
                    return Ok(Self::EditReport {
                        name: required_filename(name)?,
                        create: false,
                    });
                }
                if kind.eq_ignore_ascii_case("LABEL") {
                    return Ok(Self::EditLabel {
                        name: required_filename(name)?,
                        create: false,
                    });
                }
                if !kind.eq_ignore_ascii_case("COMMAND") && !kind.eq_ignore_ascii_case("COMM") {
                    return Err(SYNTAX.into());
                }
                Ok(Self::Modify(required_filename(name)?))
            }
            "DO" => {
                let (name, tail) = filename_prefix(rest)?;
                let (keyword, source) = word(tail);
                let args = if tail.is_empty() {
                    Vec::new()
                } else if keyword.eq_ignore_ascii_case("WITH") {
                    arguments(source)?
                } else {
                    return Err(SYNTAX.into());
                };
                Ok(Self::Do(name, args))
            }
            "PARAMETERS" | "PARA" => Ok(Self::Parameters(identifiers(rest)?)),
            "RETURN" | "RETU" if rest.is_empty() => Ok(Self::Return { master: false }),
            "RETURN" | "RETU"
                if word(rest).0.eq_ignore_ascii_case("TO")
                    && word(rest).1.eq_ignore_ascii_case("MASTER") =>
            {
                Ok(Self::Return { master: true })
            }
            "RETURN" | "RETU" => Err(SYNTAX.into()),
            "PRIVATE" | "PRIV" => Ok(Self::Private(variable_list(rest)?)),
            "PUBLIC" | "PUBL" => Ok(Self::Public(identifiers(rest)?)),
            "RELEASE" | "RELE" => Ok(Self::Release(variable_list(rest)?)),
            "READ" => no_operands(rest, Self::Read),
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
                | Self::SetRelation(_)
                | Self::SetFilter(_)
                | Self::Aggregate(_)
                | Self::Copy { .. }
                | Self::CopyStructure { .. }
                | Self::Update { .. }
                | Self::SetExact(_)
                | Self::SetSafety(_)
                | Self::AppendFrom { .. }
                | Self::Zap
                | Self::Sort { .. }
                | Self::Store(..)
                | Self::Input(..)
                | Self::Find(_)
                | Self::Seek(_)
                | Self::Modify(_)
                | Self::EditReport { .. }
                | Self::Report(_)
                | Self::EditLabel { .. }
                | Self::EditScope(_)
                | Self::Change { .. }
                | Self::Browse(Browse {
                    fields: Some(_),
                    ..
                })
                | Self::Browse(Browse { noappend: true, .. })
                | Self::Browse(Browse { nofollow: true, .. })
                | Self::Label(_)
                | Self::Do(..)
                | Self::SetProcedure(_)
                | Self::Parameters(_)
                | Self::Return { .. }
                | Self::Private(_)
                | Self::Public(_)
                | Self::Release(_)
                | Self::At(_)
                | Self::Read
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

fn update(input: &str) -> Result<Command<'_>, &'static str> {
    let (on, rest) = word(input);
    let (key, rest) = word(rest);
    let (from, rest) = word(rest);
    let (alias, rest) = word(rest);
    let (replace, mut rest) = word(rest);
    if !on.eq_ignore_ascii_case("ON")
        || !from.eq_ignore_ascii_case("FROM")
        || !matches!(replace.to_ascii_uppercase().as_str(), "REPLACE" | "REPL")
        || !identifier(key)
    {
        return Err(SYNTAX);
    }
    let mut replacements = Vec::new();
    loop {
        let (field, tail) = word(rest);
        let (with, source) = word(tail);
        if !identifier(field) || !with.eq_ignore_ascii_case("WITH") {
            return Err(SYNTAX);
        }
        let (expression, tail) = Expression::comma_prefix(source)?;
        replacements.push((field, expression));
        let Some(tail) = tail else { break };
        rest = tail;
    }
    Ok(Command::Update {
        key,
        alias,
        replacements,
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
    split_keywords(source, &[keyword], |_| true)
        .map(|(expression, tail)| (expression, word(tail).1))
}

fn split_keywords<'a>(
    source: &'a str,
    keywords: &[&str],
    valid_prefix: impl Fn(&str) -> bool,
) -> Option<(&'a str, &'a str)> {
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
                let (candidate, _) = word(&source[index..]);
                let prefix = source[..index].trim_end();
                if keywords
                    .iter()
                    .any(|keyword| candidate.eq_ignore_ascii_case(keyword))
                    && valid_prefix(prefix)
                {
                    return Some((prefix, &source[index..]));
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
    let setting = setting.to_ascii_uppercase();
    if matches!(
        setting.as_str(),
        "INDEX" | "INDE" | "RELATION" | "RELA" | "FILTER" | "FILT" | "PROCEDURE" | "PROC"
    ) {
        let (keyword, source) = word(value);
        if !keyword.eq_ignore_ascii_case("TO") {
            return Err(SYNTAX.into());
        }
        if matches!(setting.as_str(), "INDEX" | "INDE") {
            return Ok(Command::SetIndex(filename(source)?));
        }
        if matches!(setting.as_str(), "PROCEDURE" | "PROC") {
            return Ok(Command::SetProcedure(filename(source)?));
        }
        if matches!(setting.as_str(), "FILTER" | "FILT") {
            return Ok(Command::SetFilter((!source.is_empty()).then_some(source)));
        }
        if source.is_empty() {
            return Ok(Command::SetRelation(None));
        }
        let (expression, alias) = split_keyword(source, "INTO").ok_or(SYNTAX)?;
        return Ok(Command::SetRelation(Some((
            expression,
            required_filename(alias)?,
        ))));
    }
    let enabled = match value.to_ascii_uppercase().as_str() {
        "ON" => true,
        "OFF" => false,
        _ => return Err(SYNTAX.to_owned()),
    };
    match setting.as_str() {
        "DELETED" | "DELE" => Ok(Command::Navigate(Navigation::SetDeleted(enabled))),
        "STATUS" | "STAT" => Ok(Command::SetStatus(enabled)),
        "HEADING" | "HEAD" => Ok(Command::SetHeading(enabled)),
        "EXACT" | "EXAC" => Ok(Command::SetExact(enabled)),
        "SAFETY" | "SAFE" => Ok(Command::SetSafety(enabled)),
        _ => Err(SYNTAX.to_owned()),
    }
}

fn identifiers(input: &str) -> Result<Vec<&str>, &'static str> {
    input
        .split(',')
        .map(|name| {
            let name = name.trim();
            identifier(name).then_some(name).ok_or(SYNTAX)
        })
        .collect()
}

pub(super) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
        && bytes.all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
}

fn variable_list(source: &str) -> Result<VariableList<'_>, &'static str> {
    let (keyword, tail) = word(source);
    if !keyword.eq_ignore_ascii_case("ALL") {
        return Ok(VariableList::Names(identifiers(source)?));
    }
    let (selection, pattern) = word(tail);
    Ok(match selection.to_ascii_uppercase().as_str() {
        "" => VariableList::All,
        "LIKE" => VariableList::Like(required_filename(pattern)?),
        "EXCEPT" => VariableList::Except(required_filename(pattern)?),
        _ => return Err(SYNTAX),
    })
}

pub(super) fn arguments(mut source: &str) -> Result<Vec<&str>, &'static str> {
    let mut expressions = Vec::new();
    loop {
        let (expression, tail) = Expression::comma_prefix(source)?;
        expressions.push(expression);
        match tail {
            Some(tail) => source = tail,
            None => return Ok(expressions),
        }
    }
}

fn positioned(source: &str) -> Result<Positioned<'_>, &'static str> {
    let (row, tail) = Expression::comma_prefix(source)?;
    let (column, clauses) = split_keywords(tail.ok_or(SYNTAX)?, &["SAY", "GET"], |expr| {
        Expression::validate_syntax(expr).is_ok()
    })
    .ok_or(SYNTAX)?;
    let (keyword, operand) = word(clauses);
    let (say, get) = if keyword.eq_ignore_ascii_case("SAY") {
        let (say, get) = split_keywords(operand, &["GET"], |expr| {
            Expression::validate_syntax(expr).is_ok()
        })
        .map_or((operand, None), |(say, get)| (say, Some(word(get).1)));
        Expression::validate_syntax(say)?;
        (Some(say), get)
    } else {
        (None, Some(operand))
    };
    let get = get
        .map(|source| {
            let (target, tail) = word(source);
            let valid = target.split_once("->").map_or_else(
                || identifier(target),
                |(alias, name)| identifier(alias) && identifier(name),
            );
            if !valid {
                return Err(SYNTAX);
            }
            let picture = if tail.is_empty() {
                None
            } else {
                let (keyword, picture) = word(tail);
                if !matches!(keyword.to_ascii_uppercase().as_str(), "PICTURE" | "PICT") {
                    return Err(SYNTAX);
                }
                Expression::validate_syntax(picture)?;
                Some(picture)
            };
            Ok((target, picture))
        })
        .transpose()?;
    Ok(Positioned {
        row,
        column,
        say,
        get,
    })
}

const SCOPES: &[&str] = &["ALL", "REST", "NEXT", "RECORD", "RECO"];
const AGGREGATE_CLAUSES: &[&str] = &[
    "ALL", "REST", "NEXT", "RECORD", "RECO", "FOR", "WHILE", "TO",
];
const TRANSFER_CLAUSES: &[&str] = &[
    "ALL", "REST", "NEXT", "RECORD", "RECO", "FOR", "TYPE", "FIELDS",
];

fn starts_with_keyword(source: &str, keywords: &[&str]) -> bool {
    let keyword = word(source).0;
    keywords
        .iter()
        .any(|name| name.eq_ignore_ascii_case(keyword))
}

fn scope<'a>(keyword: &str, source: &'a str) -> Result<(Scope, &'a str), &'static str> {
    Ok(match keyword {
        "ALL" => (Scope::All, source),
        "REST" => (Scope::Rest, source),
        "NEXT" | "RECORD" | "RECO" => {
            let (value, tail) = word(source);
            let number = value.parse().map_err(|_| SYNTAX)?;
            let scope = if keyword == "NEXT" {
                Scope::Next(number)
            } else {
                Scope::Record(number)
            };
            (scope, tail)
        }
        _ => return Err(SYNTAX),
    })
}

fn predicate<'a>(source: &'a str, clauses: &[&str]) -> Result<(&'a str, &'a str), &'static str> {
    let (condition, tail) = split_keywords(source, clauses, |prefix| {
        Expression::validate_syntax(prefix).is_ok()
    })
    .unwrap_or((source, ""));
    Expression::validate_syntax(condition)?;
    Ok((condition, tail))
}

fn browse(mut tail: &str) -> Result<Browse<'_>, &'static str> {
    const CLAUSES: &[&str] = &["FIELDS", "NOAPPEND", "NOFOLLOW"];
    let mut options = Browse::default();
    while !tail.is_empty() {
        let (keyword, operand) = word(tail);
        match keyword.to_ascii_uppercase().as_str() {
            "FIELDS" if options.fields.is_none() => {
                let (names, rest) = field_clause(operand, CLAUSES)?;
                options.fields = Some(names);
                tail = rest;
            }
            "NOAPPEND" if !options.noappend => {
                options.noappend = true;
                tail = operand;
            }
            "NOFOLLOW" if !options.nofollow => {
                options.nofollow = true;
                tail = operand;
            }
            _ => return Err(SYNTAX),
        }
    }
    Ok(options)
}

fn change(mut tail: &str) -> Result<Command<'_>, &'static str> {
    const CLAUSES: &[&str] = &["FIELDS", "ALL", "REST", "NEXT", "RECORD", "RECO", "FOR"];
    let mut fields = None;
    let mut scan = Scan::default();
    while !tail.is_empty() {
        let (keyword, operand) = word(tail);
        let keyword = keyword.to_ascii_uppercase();
        tail = match keyword.as_str() {
            "FIELDS" if fields.is_none() => {
                let (names, rest) = field_clause(operand, CLAUSES)?;
                fields = Some(names);
                rest
            }
            "FOR" if scan.filter.is_none() => {
                let (condition, rest) = predicate(operand, CLAUSES)?;
                scan.filter = Some(condition);
                rest
            }
            _ if scan.scope.is_none() => {
                let (selection, rest) = scope(&keyword, operand)?;
                scan.scope = Some(selection);
                rest
            }
            _ => return Err(SYNTAX),
        };
    }
    Ok(Command::Change { fields, scan })
}

fn field_clause<'a>(
    source: &'a str,
    clauses: &[&str],
) -> Result<(Vec<&'a str>, &'a str), &'static str> {
    let (names, tail) = split_keywords(source, clauses, |prefix| identifiers(prefix).is_ok())
        .unwrap_or((source, ""));
    Ok((identifiers(names)?, tail))
}

fn aggregate(source: &str, average: bool) -> Result<Aggregate<'_>, &'static str> {
    let (columns, mut tail) = if starts_with_keyword(source, AGGREGATE_CLAUSES) {
        ("", source)
    } else {
        split_keywords(source, AGGREGATE_CLAUSES, |prefix| {
            Expression::columns(prefix, &[]).is_ok()
        })
        .unwrap_or((source, ""))
    };
    let mut scan = Scan::default();
    let mut variables = None;
    while !tail.is_empty() {
        let (keyword, value) = word(tail);
        let keyword = keyword.to_ascii_uppercase();
        tail = match keyword.as_str() {
            "TO" if variables.is_none() => {
                variables = Some(identifiers(value)?);
                ""
            }
            "FOR" if scan.filter.is_none() => {
                let (condition, tail) = predicate(value, AGGREGATE_CLAUSES)?;
                scan.filter = Some(condition);
                tail
            }
            "WHILE" if scan.while_true.is_none() => {
                let (condition, tail) = predicate(value, AGGREGATE_CLAUSES)?;
                scan.while_true = Some(condition);
                tail
            }
            _ if scan.scope.is_none() => {
                let (selection, tail) = scope(&keyword, value)?;
                scan.scope = Some(selection);
                tail
            }
            _ => return Err(SYNTAX),
        };
    }
    Ok(Aggregate {
        average,
        columns: (!columns.is_empty()).then_some(columns),
        scan,
        variables,
    })
}

fn transfer(source: &str, copy: bool) -> Result<Command<'_>, &'static str> {
    let (file, mut tail) = filename_prefix(source)?;
    let mut fields = None;
    let mut scan = Scan::default();
    let mut format = TransferFormat::Dbf;
    let clauses = if copy {
        TRANSFER_CLAUSES
    } else {
        &["FOR", "TYPE"]
    };
    while !tail.is_empty() {
        let (keyword, value) = word(tail);
        let keyword = keyword.to_ascii_uppercase();
        tail = match keyword.as_str() {
            "FIELDS" if copy && fields.is_none() => {
                let (names, tail) = field_clause(value, clauses)?;
                fields = Some(names);
                tail
            }
            "FOR" if scan.filter.is_none() => {
                let (condition, tail) = predicate(value, clauses)?;
                scan.filter = Some(condition);
                tail
            }
            "TYPE" if format == TransferFormat::Dbf => {
                let (encoding, tail) = transfer_format(value)?;
                format = encoding;
                tail
            }
            _ if copy && scan.scope.is_none() => {
                let (selection, tail) = scope(&keyword, value)?;
                scan.scope = Some(selection);
                tail
            }
            _ => return Err(SYNTAX),
        };
    }
    Ok(if copy {
        Command::Copy {
            file,
            fields,
            scan,
            format,
        }
    } else {
        Command::AppendFrom {
            file,
            filter: scan.filter,
            format,
        }
    })
}

fn copy_structure(source: &str) -> Result<Command<'_>, &'static str> {
    let (to, source) = word(source);
    if !to.eq_ignore_ascii_case("TO") {
        return Err(SYNTAX);
    }
    let (file, tail) = filename_prefix(source)?;
    let fields = if tail.is_empty() {
        None
    } else {
        let (fields, names) = word(tail);
        if !fields.eq_ignore_ascii_case("FIELDS") {
            return Err(SYNTAX);
        }
        Some(identifiers(names)?)
    };
    Ok(Command::CopyStructure { file, fields })
}

fn transfer_format(source: &str) -> Result<(TransferFormat, &str), &'static str> {
    use heritage_dos_console::{CodePage, encode_char};

    let (kind, tail) = word(source);
    if kind.eq_ignore_ascii_case("SDF") {
        return Ok((TransferFormat::Sdf, tail));
    }
    if !kind.eq_ignore_ascii_case("DELIMITED") && !kind.eq_ignore_ascii_case("DELI") {
        return Err(SYNTAX);
    }
    let (keyword, value) = word(tail);
    let mut format = TransferFormat::Delimited {
        separator: b',',
        quote: Some(b'"'),
    };
    if !keyword.eq_ignore_ascii_case("WITH") {
        return Ok((format, tail));
    }
    let (raw, tail) = word(value);
    if raw.eq_ignore_ascii_case("BLANK") {
        format = TransferFormat::Delimited {
            separator: b' ',
            quote: None,
        };
    } else {
        let (delimiter, rest) = if raw.len() == 1 && !tail.starts_with(['\'', '"']) {
            (raw.to_owned(), tail)
        } else if value.starts_with(['\'', '"']) {
            quoted_text(value)?
        } else {
            (raw.to_owned(), tail)
        };
        let mut chars = delimiter.chars();
        let ch = chars.next().filter(|ch| !ch.is_control()).ok_or(SYNTAX)?;
        if chars.next().is_some() {
            return Err(SYNTAX);
        }
        let quote = encode_char(CodePage::Cp437, ch)
            .filter(|&byte| byte != b',')
            .ok_or(SYNTAX)?;
        return Ok((
            TransferFormat::Delimited {
                separator: b',',
                quote: Some(quote),
            },
            rest,
        ));
    }
    Ok((format, tail))
}

fn sort(source: &str) -> Result<Command<'_>, &'static str> {
    let (keyword, source) = word(source);
    let (file, source) = filename_prefix(source)?;
    let (on, source) = word(source);
    if !keyword.eq_ignore_ascii_case("TO") || !on.eq_ignore_ascii_case("ON") {
        return Err(SYNTAX);
    }
    let (field, mut tail) = word(source);
    let (name, order) = if let Some((name, order)) = field.split_once('/') {
        (name, Some(order))
    } else if tail.starts_with('/') {
        let (order, rest) = word(&tail[1..]);
        tail = rest;
        (field, Some(order))
    } else {
        (field, None)
    };
    if identifiers(name)?.len() != 1 {
        return Err(SYNTAX);
    }
    let descending = match order.map(str::to_ascii_uppercase).as_deref() {
        None | Some("A") => false,
        Some("D") => true,
        _ => return Err(SYNTAX),
    };
    Ok(Command::Sort {
        file,
        field: name,
        descending,
        filter: filter(tail)?,
    })
}

fn input(source: &str, kind: InputKind) -> Result<Command<'_>, &'static str> {
    let (keyword, tail) = word(source);
    let (prompt, variable) = if keyword.eq_ignore_ascii_case("TO") {
        (None, Some(tail))
    } else if let Some((prompt, variable)) = split_keyword(source, "TO") {
        (Some(prompt), Some(variable))
    } else {
        ((!source.is_empty()).then_some(source), None)
    };
    if let Some(variable) = variable {
        if identifiers(variable)?.len() != 1 {
            return Err(SYNTAX);
        }
    } else if kind != InputKind::Wait {
        return Err(SYNTAX);
    }
    Ok(Command::Input(kind, prompt, variable))
}

fn label_form(input: &str) -> Result<LabelForm<'_>, &'static str> {
    const CLAUSES: &[&str] = &[
        "ALL", "REST", "NEXT", "RECORD", "RECO", "FOR", "WHILE", "SAMPLE", "TO",
    ];
    let (form, rest) = word(input);
    if !form.eq_ignore_ascii_case("FORM") {
        return Err(SYNTAX);
    }
    let (name, mut rest) = filename_prefix(rest)?;
    let mut label = LabelForm {
        name,
        scan: Scan::default(),
        sample: false,
        output: None,
    };
    while !rest.is_empty() {
        let (keyword, operand) = word(rest);
        let keyword = keyword.to_ascii_uppercase();
        rest = match keyword.as_str() {
            "FOR" if label.scan.filter.is_none() => {
                let (condition, tail) = predicate(operand, CLAUSES)?;
                label.scan.filter = Some(condition);
                tail
            }
            "WHILE" if label.scan.while_true.is_none() => {
                let (condition, tail) = predicate(operand, CLAUSES)?;
                label.scan.while_true = Some(condition);
                tail
            }
            "SAMPLE" if !label.sample => {
                label.sample = true;
                operand
            }
            "TO" if label.output.is_none() => {
                let (file, operand) = word(operand);
                if !file.eq_ignore_ascii_case("FILE") {
                    return Err(SYNTAX);
                }
                let (output, tail) = filename_prefix(operand)?;
                label.output = Some(output);
                tail
            }
            _ if label.scan.scope.is_none() => {
                let (selection, tail) = scope(&keyword, operand)?;
                label.scan.scope = Some(selection);
                tail
            }
            _ => return Err(SYNTAX),
        };
    }
    Ok(label)
}

fn report_form(input: &str) -> Result<ReportForm<'_>, &'static str> {
    let (keyword, rest) = word(input);
    if !keyword.eq_ignore_ascii_case("FORM") {
        return Err(SYNTAX);
    }
    let (name, mut rest) = filename_prefix(rest)?;
    let mut report = ReportForm {
        name,
        heading: None,
        filter: None,
        plain: false,
        noeject: false,
        output: None,
    };
    while !rest.is_empty() {
        let (keyword, operand) = word(rest);
        rest = match keyword.to_ascii_uppercase().as_str() {
            "HEADING" if report.heading.is_none() => {
                let (heading, tail) = if operand.starts_with(['\'', '"']) {
                    quoted_text(operand)?
                } else {
                    let (heading, tail) = filename_prefix(operand)?;
                    (heading.to_owned(), tail)
                };
                report.heading = Some(heading);
                tail
            }
            "FOR" if report.filter.is_none() && !operand.is_empty() => {
                let (filter, tail) = split_keywords(
                    operand,
                    &["HEADING", "FOR", "PLAIN", "NOEJECT", "TO"],
                    |source| Expression::validate_syntax(source).is_ok(),
                )
                .unwrap_or((operand, ""));
                report.filter = Some(filter);
                tail
            }
            "PLAIN" if !report.plain => {
                report.plain = true;
                operand
            }
            "NOEJECT" if !report.noeject => {
                report.noeject = true;
                operand
            }
            "TO" if report.output.is_none() => {
                let (kind, operand) = word(operand);
                if !kind.eq_ignore_ascii_case("FILE") {
                    return Err(SYNTAX);
                }
                let (name, tail) = filename_prefix(operand)?;
                report.output = Some(name);
                tail
            }
            _ => return Err(SYNTAX),
        };
    }
    Ok(report)
}

fn list(input: &str) -> Result<Command<'_>, &'static str> {
    let (first, rest) = word(input);
    if matches!(first.to_ascii_uppercase().as_str(), "STRUCTURE" | "STRU") && rest.is_empty() {
        return Ok(Command::Structure);
    }
    if starts_with_keyword(input, SCOPES) {
        let (scope, tail) = scope(&first.to_ascii_uppercase(), rest)?;
        return listing(scope, tail);
    }
    listing(Scope::All, input)
}

fn display(input: &str) -> Result<Command<'_>, &'static str> {
    let (first, rest) = word(input);
    let (scope, tail) = match first.to_ascii_uppercase().as_str() {
        "STRUCTURE" | "STRU" if rest.is_empty() => return Ok(Command::Structure),
        "STATUS" | "STAT" => return Ok(Command::Status(filename(rest)?)),
        keyword if starts_with_keyword(input, SCOPES) => scope(keyword, rest)?,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browse_grammar_accepts_projection_and_distinct_options() {
        let command = Command::parse("brow nofollow fields NAME, price noappend").unwrap();
        assert!(command.requires_dbase3());
        let Command::Browse(options) = command else {
            panic!("expected BROWSE")
        };
        assert_eq!(options.fields, Some(vec!["NAME", "price"]));
        assert!(options.noappend && options.nofollow);
        assert!(!Command::parse("BROWSE").unwrap().requires_dbase3());
        for invalid in [
            "BROWSE FIELDS",
            "BROWSE FIELDS NAME,",
            "BROWSE NOAPPEND NOAPPEND",
            "BROWSE NOFOLLOW junk",
        ] {
            assert!(Command::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn record_form_grammar_keeps_scope_and_for_predicate() {
        assert!(matches!(
            Command::parse("EDIT 12"),
            Ok(Command::Edit(Some(12)))
        ));
        assert!(matches!(
            Command::parse("EDIT RECORD 12"),
            Ok(Command::EditScope(Scope::Record(12)))
        ));
        assert!(matches!(
            Command::parse("EDIT REST"),
            Ok(Command::EditScope(Scope::Rest))
        ));
        let Command::Change { fields, scan } =
            Command::parse("CHAN FIELDS NAME, STAMP NEXT 3 FOR NAME = 'ALL FOR'").unwrap()
        else {
            panic!("expected CHANGE")
        };
        assert_eq!(fields, Some(vec!["NAME", "STAMP"]));
        assert!(matches!(scan.scope, Some(Scope::Next(3))));
        assert_eq!(scan.filter, Some("NAME = 'ALL FOR'"));
        for invalid in [
            "EDIT RECORD",
            "EDIT ALL REST",
            "CHANGE NEXT -1",
            "CHANGE FOR",
            "CHANGE ALL NEXT 1",
            "CHANGE FOR .T. FOR .F.",
        ] {
            assert!(Command::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn aggregate_grammar_keeps_nested_commas_and_clause_names_in_literals() {
        let request = aggregate(
            "IIF(NAME = 'TO FOR', QTY, 0), PRICE REST FOR QTY > 0 WHILE ACTIVE TO A, B",
            true,
        )
        .unwrap();
        assert!(request.average);
        assert_eq!(request.columns, Some("IIF(NAME = 'TO FOR', QTY, 0), PRICE"));
        assert!(matches!(request.scan.scope, Some(Scope::Rest)));
        assert_eq!(request.scan.filter, Some("QTY > 0"));
        assert_eq!(request.scan.while_true, Some("ACTIVE"));
        assert_eq!(request.variables, Some(vec!["A", "B"]));
        for invalid in [
            "QTY NEXT",
            "QTY ALL REST",
            "FOR TO N",
            "QTY TO N,",
            "QTY WHILE",
        ] {
            assert!(aggregate(invalid, false).is_err(), "{invalid}");
        }
    }

    #[test]
    fn transfer_grammar_checks_clauses_and_delimiter_width() {
        assert!(matches!(
            Command::parse(
                "COPY TO 'A B.csv' FIELDS NAME, QTY FOR NAME = 'TYPE' TYPE DELIMITED WITH '|'"
            ),
            Ok(Command::Copy {
                file: "A B.csv",
                format: TransferFormat::Delimited {
                    separator: b',',
                    quote: Some(b'|')
                },
                scan: Scan {
                    filter: Some("NAME = 'TYPE'"),
                    ..
                },
                ..
            })
        ));
        for invalid in [
            "APPEND FROM f TYPE SDF TYPE DELIMITED",
            "APPEND FROM f TYPE DELIMITED WITH 'ab'",
            "COPY TO f FIELDS NAME,",
            "SORT TO f ON NAME/X",
            "ACCEPT 'without destination'",
            "STORE 1 TO A,,B",
        ] {
            assert!(Command::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn relation_grammar_distinguishes_into_in_quotes_and_dbase3_commands() {
        let command = Command::parse("SET RELA TO TRIM('look INTO this') INTO CHILD").unwrap();
        assert!(command.requires_dbase3());
        assert!(matches!(
            command,
            Command::SetRelation(Some(("TRIM('look INTO this')", "CHILD")))
        ));
        assert!(matches!(
            Command::parse("SET RELATION TO"),
            Ok(Command::SetRelation(None))
        ));
        for invalid in [
            "SET RELATION",
            "SET RELATION TO INTO CHILD",
            "SET RELATION TO ID INTO",
            "SET RELATION TO ID INTO CHILD EXTRA",
        ] {
            assert!(Command::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn report_grammar_handles_quoted_text_and_keywords_inside_filters() {
        assert_eq!(
            report_form(
                "FORM 'My Report' HEADING 'It''s July' FOR AMOUNT > PLAIN .AND. TRIM(NAME) = 'TO FILE' PLAIN NOEJECT TO FILE 'My Output.txt'"
            ),
            Ok(ReportForm {
                name: "My Report",
                heading: Some("It's July".to_owned()),
                filter: Some("AMOUNT > PLAIN .AND. TRIM(NAME) = 'TO FILE'"),
                plain: true,
                noeject: true,
                output: Some("My Output.txt"),
            })
        );
        assert_eq!(
            report_form("FORM sales HEADING ''")
                .unwrap()
                .heading
                .as_deref(),
            Some("")
        );
        for invalid in [
            "FORM",
            "FORM SALES HEADING",
            "FORM SALES PLAIN PLAIN",
            "FORM SALES TO PRINTER",
            "FORM SALES TO FILE",
            "FORM SALES FOR",
        ] {
            assert_eq!(report_form(invalid), Err(SYNTAX), "{invalid}");
        }
    }
}

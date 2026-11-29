//! Expressions accepted at the dBASE III dot prompt.

use std::cmp::Ordering;
use std::fmt;
use std::iter::Peekable;

use heritage_dos_console::{CodePage, decode_byte};

use crate::dbf::dbase3::{Field, FieldType, MAX_FILE_BYTES, Record};
use crate::runtime::dbase3::Cursor;

use super::WorkAreas;
use super::functions::{Date, Function};

const SYNTAX: &str = "Syntax error";
const TYPE: &str = "Data type mismatch";
const MAX_EXPRESSION_TOKENS: usize = 256;

#[derive(Debug, Clone)]
pub(super) enum Value {
    Text(String),
    Number(f64),
    Logical(bool),
    Date(Date),
}

impl Value {
    pub(super) fn logical(self) -> Result<bool, &'static str> {
        match self {
            Self::Logical(value) => Ok(value),
            _ => Err(TYPE),
        }
    }

    pub(super) fn number(self) -> Result<f64, &'static str> {
        match self {
            Self::Number(value) => Ok(value),
            _ => Err(TYPE),
        }
    }

    pub(super) fn text(self) -> Result<String, &'static str> {
        match self {
            Self::Text(value) => Ok(value),
            _ => Err(TYPE),
        }
    }
    pub(super) fn date(self) -> Result<Date, &'static str> {
        match self {
            Self::Date(value) => Ok(value),
            _ => Err(TYPE),
        }
    }

    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "C",
            Self::Number(_) => "N",
            Self::Logical(_) => "L",
            Self::Date(_) => "D",
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(value) => output.write_str(value),
            Self::Number(value) => value.fmt(output),
            Self::Logical(true) => output.write_str(".T."),
            Self::Logical(false) => output.write_str(".F."),
            Self::Date(value) => output.write_str(&value.american()),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Context<'a, 'data> {
    pub record: Option<&'a Record<'data>>,
    pub cursor: Option<Cursor>,
    pub count: usize,
    pub found: bool,
    pub work: Option<WorkAreas<'a>>,
    pub type_depth: usize,
}

#[derive(Debug, Clone)]
pub(super) enum Expression {
    Text(String),
    Number(f64),
    Logical(bool),
    Field(usize, FieldType),
    QualifiedField(String, String),
    Variable(String),
    Function(Function, Vec<Self>),
    Not(Box<Self>),
    Signed { negate: bool, operand: Box<Self> },
    Binary(Binary, Box<Self>, Box<Self>),
}

impl Expression {
    pub(super) fn parse(source: &str, fields: &[Field]) -> Result<Self, &'static str> {
        Self::parse_with_fields(source, Some(fields))
    }

    pub(super) fn validate_syntax(source: &str) -> Result<(), &'static str> {
        Self::parse_with_fields(source, None).map(|_| ())
    }

    pub(super) fn comma_prefix(source: &str) -> Result<(&str, Option<&str>), &'static str> {
        let mut lexer = Lexer(source, source.len());
        let mut depth = 0usize;
        while let Some(token) = lexer.next()? {
            match token {
                Token::Open => depth += 1,
                Token::Close => depth = depth.saturating_sub(1),
                Token::Comma(end) if depth == 0 => {
                    let expression = source[..end].trim_end();
                    Self::validate_syntax(expression)?;
                    return Ok((expression, Some(lexer.0.trim_start())));
                }
                _ => {}
            }
        }
        Self::validate_syntax(source)?;
        Ok((source, None))
    }

    fn parse_with_fields(source: &str, fields: Option<&[Field]>) -> Result<Self, &'static str> {
        let mut parser = Parser::new(source, fields)?;
        let expression = parser.expression(0)?;
        if parser.tokens.next().is_some() {
            return Err(SYNTAX);
        }
        Ok(expression)
    }

    pub(super) fn columns<'a>(
        source: &'a str,
        fields: &[Field],
    ) -> Result<Vec<(&'a str, Self)>, &'static str> {
        let mut parser = Parser::new(source, Some(fields))?;
        let mut columns = Vec::new();
        let mut start = 0;
        loop {
            let expression = parser.expression(0)?;
            match parser.tokens.next() {
                Some(Token::Comma(end)) => {
                    columns.push((source[start..end].trim(), expression));
                    start = end + 1;
                }
                None => {
                    columns.push((source[start..].trim(), expression));
                    return Ok(columns);
                }
                _ => return Err(SYNTAX),
            }
        }
    }

    pub(super) fn evaluate(&self, context: &Context<'_, '_>) -> Result<Value, &'static str> {
        Ok(match self {
            Self::Text(value) => Value::Text(value.clone()),
            Self::Number(value) => Value::Number(*value),
            Self::Logical(value) => Value::Logical(*value),
            Self::Field(index, kind) => {
                let record = context.record.ok_or("End of file encountered")?;
                field_value(*kind, record, *index)?
            }
            Self::QualifiedField(alias, field) => context
                .work
                .ok_or("Alias not found")?
                .qualified(alias, field, context.record)?,
            Self::Variable(name) => context
                .work
                .and_then(|work| work.variables.get(name))
                .map(|value| value.as_ref().clone())
                .ok_or("Variable not found")?,
            Self::Function(function, arguments) => function.evaluate(arguments, context)?,
            Self::Not(operand) => Value::Logical(!operand.evaluate(context)?.logical()?),
            Self::Signed { negate, operand } => {
                let value = operand.evaluate(context)?.number()?;
                Value::Number(if *negate { -value } else { value })
            }
            Self::Binary(operator, left, right) => {
                let left = left.evaluate(context)?;
                match operator {
                    Binary::And => {
                        Value::Logical(left.logical()? && right.evaluate(context)?.logical()?)
                    }
                    Binary::Or => {
                        Value::Logical(left.logical()? || right.evaluate(context)?.logical()?)
                    }
                    _ => operator.evaluate(
                        left,
                        right.evaluate(context)?,
                        context.work.is_none_or(|work| work.exact),
                    )?,
                }
            }
        })
    }
}

pub(super) fn quoted_text(input: &str) -> Result<(String, &str), &'static str> {
    let quote = input
        .chars()
        .next()
        .filter(|ch| matches!(ch, '\'' | '"'))
        .ok_or(SYNTAX)?;
    let mut lexer = Lexer(input, input.len());
    let Token::Text(text) = lexer.quoted(quote)? else {
        unreachable!("quoted token")
    };
    if !lexer.0.is_empty() && !lexer.0.starts_with(char::is_whitespace) {
        return Err(SYNTAX);
    }
    Ok((text, lexer.0.trim_start()))
}

pub(super) fn field_value(
    kind: FieldType,
    record: &Record<'_>,
    index: usize,
) -> Result<Value, &'static str> {
    let bytes = record.values().nth(index).expect("bound field index");
    Ok(match kind {
        FieldType::Character => Value::Text(decode_field(bytes)),
        FieldType::Date => Value::Date(Date::from_disk(str::from_utf8(bytes).unwrap_or(""))),
        FieldType::Memo => Value::Text(decode_memo(record.memo(index).unwrap_or_default())),
        FieldType::Numeric => {
            let text = str::from_utf8(bytes).map_err(|_| TYPE)?.trim_ascii();
            let number = if text.is_empty() {
                0.0
            } else {
                text.parse::<f64>().map_err(|_| TYPE)?
            };
            Value::Number(finite(number)?)
        }
        FieldType::Logical => Value::Logical(matches!(bytes[0], b'T' | b't' | b'Y' | b'y')),
    })
}

pub(super) fn display_field(record: &Record<'_>, index: usize, kind: FieldType) -> String {
    if kind == FieldType::Memo {
        return decode_memo(record.memo(index).unwrap_or_default());
    }
    decode_field(record.values().nth(index).expect("bound field index"))
}

pub(super) fn decode_memo(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| match byte {
            b'\r' => '\r',
            b'\n' => '\n',
            b'\t' => '\t',
            0 => ' ',
            _ => decode_byte(CodePage::Cp437, byte),
        })
        .collect()
}

pub(super) fn decode_field(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| match byte {
            0 => ' ',
            _ => decode_byte(CodePage::Cp437, byte),
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Binary {
    Or,
    And,
    Equal,
    Unequal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Binary {
    fn precedence(self) -> u8 {
        match self {
            Self::Or => 1,
            Self::And => 2,
            Self::Equal
            | Self::Unequal
            | Self::Less
            | Self::LessEqual
            | Self::Greater
            | Self::GreaterEqual => 4,
            Self::Add | Self::Subtract => 5,
            Self::Multiply | Self::Divide => 6,
        }
    }

    fn evaluate(self, left: Value, right: Value, exact: bool) -> Result<Value, &'static str> {
        if let (Self::Add, Value::Text(left), Value::Text(right)) = (self, &left, &right) {
            if left.len().saturating_add(right.len()) > MAX_FILE_BYTES {
                return Err("Text expression exceeds 64 MiB");
            }
            return Ok(Value::Text(format!("{left}{right}")));
        }
        match self {
            Self::Add | Self::Subtract | Self::Multiply | Self::Divide => {
                let left = left.number()?;
                let right = right.number()?;
                let value = match self {
                    Self::Add => left + right,
                    Self::Subtract => left - right,
                    Self::Multiply => left * right,
                    Self::Divide if right == 0.0 => return Err("Division by zero"),
                    Self::Divide => left / right,
                    _ => unreachable!(),
                };
                Ok(Value::Number(finite(value)?))
            }
            Self::Or | Self::And => unreachable!("logical operators short circuit"),
            _ => {
                let order = match (left, right) {
                    (Value::Text(left), Value::Text(right))
                        if !exact && left.starts_with(&right) =>
                    {
                        Ordering::Equal
                    }
                    (Value::Text(left), Value::Text(right)) if !exact => left.cmp(&right),
                    (Value::Text(left), Value::Text(right)) => {
                        left.trim_end_matches(' ').cmp(right.trim_end_matches(' '))
                    }
                    (Value::Number(left), Value::Number(right)) => {
                        left.partial_cmp(&right).expect("finite numbers")
                    }
                    (Value::Logical(left), Value::Logical(right)) => left.cmp(&right),
                    (Value::Date(left), Value::Date(right)) => left.cmp(&right),
                    _ => return Err(TYPE),
                };
                Ok(Value::Logical(match self {
                    Self::Equal => order == Ordering::Equal,
                    Self::Unequal => order != Ordering::Equal,
                    Self::Less => order == Ordering::Less,
                    Self::LessEqual => order != Ordering::Greater,
                    Self::Greater => order == Ordering::Greater,
                    Self::GreaterEqual => order != Ordering::Less,
                    _ => unreachable!(),
                }))
            }
        }
    }
}

pub(super) fn finite(number: f64) -> Result<f64, &'static str> {
    if number.is_finite() {
        Ok(number)
    } else {
        Err("Numeric value out of range")
    }
}

#[derive(Debug)]
enum Token<'a> {
    Text(String),
    Number(f64),
    Logical(bool),
    Name(&'a str),
    Arrow,
    Comma(usize),
    Open,
    Close,
    Not,
    Operator(Binary),
}

struct Lexer<'a>(&'a str, usize);

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Result<Option<Token<'a>>, &'static str> {
        self.0 = self.0.trim_start();
        let Some(first) = self.0.chars().next() else {
            return Ok(None);
        };
        let token = match first {
            '\'' | '"' => self.quoted(first)?,
            '.' if self
                .0
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_alphabetic) =>
            {
                self.dotted()?
            }
            '0'..='9' | '.' => self.number()?,
            'A'..='Z' | 'a'..='z' | '_' => {
                let length = self
                    .0
                    .bytes()
                    .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    .count();
                Token::Name(self.take(length))
            }
            '-' if self.0.starts_with("->") => {
                self.take(2);
                Token::Arrow
            }
            ',' => {
                let offset = self.1 - self.0.len();
                self.take(1);
                Token::Comma(offset)
            }
            '(' | ')' => {
                self.take(1);
                if first == '(' {
                    Token::Open
                } else {
                    Token::Close
                }
            }
            _ => Token::Operator(self.operator()?),
        };
        Ok(Some(token))
    }

    fn take(&mut self, length: usize) -> &'a str {
        let (token, rest) = self.0.split_at(length);
        self.0 = rest;
        token
    }

    fn quoted(&mut self, quote: char) -> Result<Token<'a>, &'static str> {
        self.take(1);
        let mut text = String::new();
        loop {
            let end = self.0.find(quote).ok_or(SYNTAX)?;
            text.push_str(self.take(end));
            self.take(1);
            if !self.0.starts_with(quote) {
                return Ok(Token::Text(text));
            }
            self.take(1);
            text.push(quote);
        }
    }

    fn dotted(&mut self) -> Result<Token<'a>, &'static str> {
        let end = self.0[1..].find('.').ok_or(SYNTAX)? + 2;
        let token = match self.take(end).to_ascii_uppercase().as_str() {
            ".T." | ".TRUE." => Token::Logical(true),
            ".F." | ".FALSE." => Token::Logical(false),
            ".NOT." => Token::Not,
            ".AND." => Token::Operator(Binary::And),
            ".OR." => Token::Operator(Binary::Or),
            _ => return Err(SYNTAX),
        };
        Ok(token)
    }

    fn number(&mut self) -> Result<Token<'a>, &'static str> {
        let integer = self.0.bytes().take_while(u8::is_ascii_digit).count();
        let mut length = integer;
        if self.0.as_bytes().get(integer) == Some(&b'.')
            && (integer == 0
                || !self
                    .0
                    .as_bytes()
                    .get(integer + 1)
                    .is_some_and(u8::is_ascii_alphabetic))
        {
            length += 1 + self.0[integer + 1..]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
        }
        let number = self.take(length).parse::<f64>().map_err(|_| SYNTAX)?;
        Ok(Token::Number(finite(number)?))
    }

    fn operator(&mut self) -> Result<Binary, &'static str> {
        let (operator, length) = match self.0.as_bytes() {
            [b'<', b'>', ..] => (Binary::Unequal, 2),
            [b'<', b'=', ..] => (Binary::LessEqual, 2),
            [b'>', b'=', ..] => (Binary::GreaterEqual, 2),
            [b'=', ..] => (Binary::Equal, 1),
            [b'#', ..] => (Binary::Unequal, 1),
            [b'<', ..] => (Binary::Less, 1),
            [b'>', ..] => (Binary::Greater, 1),
            [b'+', ..] => (Binary::Add, 1),
            [b'-', ..] => (Binary::Subtract, 1),
            [b'*', ..] => (Binary::Multiply, 1),
            [b'/', ..] => (Binary::Divide, 1),
            _ => return Err(SYNTAX),
        };
        self.take(length);
        Ok(operator)
    }
}

struct Parser<'a, 'field> {
    fields: Option<&'field [Field]>,
    tokens: Peekable<std::vec::IntoIter<Token<'a>>>,
}

impl<'a, 'field> Parser<'a, 'field> {
    fn new(source: &'a str, fields: Option<&'field [Field]>) -> Result<Self, &'static str> {
        let mut tokens = Vec::new();
        let mut lexer = Lexer(source, source.len());
        while let Some(token) = lexer.next()? {
            if tokens.len() == MAX_EXPRESSION_TOKENS {
                return Err("Expression is too long");
            }
            tokens.push(token);
        }
        Ok(Self {
            fields,
            tokens: tokens.into_iter().peekable(),
        })
    }

    fn expression(&mut self, minimum: u8) -> Result<Expression, &'static str> {
        let mut left = match self.tokens.next().ok_or(SYNTAX)? {
            Token::Text(value) => Expression::Text(value),
            Token::Number(value) => Expression::Number(value),
            Token::Logical(value) => Expression::Logical(value),
            Token::Name(name) => self.name(name)?,
            Token::Open => {
                let expression = self.expression(0)?;
                self.close()?;
                expression
            }
            Token::Not => Expression::Not(Box::new(self.expression(3)?)),
            Token::Operator(operator @ (Binary::Add | Binary::Subtract)) => Expression::Signed {
                negate: matches!(operator, Binary::Subtract),
                operand: Box::new(self.expression(7)?),
            },
            _ => return Err(SYNTAX),
        };
        while let Some(&Token::Operator(operator)) = self.tokens.peek() {
            let precedence = operator.precedence();
            if precedence < minimum {
                break;
            }
            self.tokens.next();
            let right = self.expression(precedence + 1)?;
            left = Expression::Binary(operator, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn name(&mut self, name: &str) -> Result<Expression, &'static str> {
        if matches!(self.tokens.peek(), Some(Token::Arrow)) {
            self.tokens.next();
            let Some(Token::Name(field)) = self.tokens.next() else {
                return Err(SYNTAX);
            };
            if name.eq_ignore_ascii_case("M") {
                return Ok(Expression::Variable(field.to_ascii_uppercase()));
            }
            return Ok(Expression::QualifiedField(
                name.to_owned(),
                field.to_owned(),
            ));
        }
        if matches!(self.tokens.peek(), Some(Token::Open)) {
            self.tokens.next();
            let function = Function::parse(name)?;
            let mut arguments = Vec::new();
            if !matches!(self.tokens.peek(), Some(Token::Close)) {
                loop {
                    arguments.push(self.expression(0)?);
                    if !matches!(self.tokens.peek(), Some(Token::Comma(_))) {
                        break;
                    }
                    self.tokens.next();
                }
            }
            self.close()?;
            if !function.arity().contains(&arguments.len()) {
                return Err(SYNTAX);
            }
            return Ok(Expression::Function(function, arguments));
        }
        Ok(self
            .fields
            .unwrap_or_default()
            .iter()
            .enumerate()
            .find(|(_, field)| field.name().eq_ignore_ascii_case(name))
            .map_or_else(
                || Expression::Variable(name.to_ascii_uppercase()),
                |(index, field)| Expression::Field(index, field.kind()),
            ))
    }

    fn close(&mut self) -> Result<(), &'static str> {
        if matches!(self.tokens.next(), Some(Token::Close)) {
            Ok(())
        } else {
            Err(SYNTAX)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate(source: &str) -> Result<String, &'static str> {
        Expression::parse(source, &[])?
            .evaluate(&Context {
                record: None,
                cursor: None,
                count: 0,
                found: false,
                work: None,
                type_depth: 0,
            })
            .map(|value| value.to_string())
    }

    #[test]
    fn operators_apply_precedence_and_preserve_literals() {
        for (source, expected) in [
            ("-2 * (3 + +4) + .5", "-13.5"),
            ("3 <> 2 .AND. 3 # 2 .AND. 2 < 3 .AND. 3 > 2", ".T."),
            (".NOT. 2 >= 3 .and. 2 <= 2 .or. .false.", ".T."),
            (".F. .AND. 1/0 = 1", ".F."),
            ("UPPER(TRIM('a''b  '))", "A'B"),
            ("'BETA  ' = \"BETA\"", ".T."),
        ] {
            assert_eq!(evaluate(source), Ok(expected.to_owned()), "{source}");
        }
    }

    #[test]
    fn invalid_expressions_return_a_diagnostic() {
        for (source, expected) in [
            ("unknown", "Variable not found"),
            ("unknown()", "Function not found"),
            ("RECNO()", "No database in use"),
            ("1/", "Syntax error"),
            ("(1+2", "Syntax error"),
            ("'unfinished", "Syntax error"),
            ("TRIM()", "Syntax error"),
            ("RECNO(2)", "Syntax error"),
            ("LOWER(2)", "Data type mismatch"),
            ("+'text'", "Data type mismatch"),
            ("1/0", "Division by zero"),
        ] {
            assert_eq!(evaluate(source), Err(expected), "{source}");
        }
        assert_eq!(evaluate(&"+".repeat(257)), Err("Expression is too long"));
    }
}

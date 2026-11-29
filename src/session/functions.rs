//! Standard functions and Gregorian date values for dot-prompt expressions.

use std::fmt::Write;

use heritage_dos_console::{CodePage, decode_byte, encode_char};

use crate::dbf::dbase3::{FieldType, MAX_FILE_BYTES, writer};

use super::WorkAreas;
use super::expression::{Context, Expression, Value, finite};
use super::files;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    fn new(year: u16, month: u8, day: u8) -> Self {
        if year <= 9999 && writer::valid_calendar_date(year, month, day) {
            Self { year, month, day }
        } else {
            Self::default()
        }
    }

    pub(super) fn from_disk(source: &str) -> Self {
        if source.len() != 8 || !source.bytes().all(|byte| byte.is_ascii_digit()) {
            return Self::default();
        }
        Self::new(
            source[..4].parse().expect("year digits"),
            source[4..6].parse().expect("month digits"),
            source[6..].parse().expect("day digits"),
        )
    }

    pub(super) fn from_american(source: &str) -> Self {
        let mut parts = source.trim().split('/');
        let (Some(month), Some(day), Some(year), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Self::default();
        };
        let (month, day, year) = (month.trim(), day.trim(), year.trim());
        if !matches!(year.len(), 2 | 4)
            || !(1..=2).contains(&month.len())
            || !(1..=2).contains(&day.len())
            || ![month, day, year]
                .iter()
                .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return Self::default();
        }
        let month = month.parse().expect("month digits");
        let day = day.parse().expect("day digits");
        let century = if year.len() == 2 { 1900 } else { 0 };
        let year = year.parse::<u16>().expect("year digits") + century;
        Self::new(year, month, day)
    }

    pub(super) fn disk(self) -> String {
        if self.year == 0 {
            return " ".repeat(8);
        }
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }

    pub(super) fn american(self) -> String {
        if self.year == 0 {
            return "  /  /  ".to_owned();
        }
        format!("{:02}/{:02}/{:02}", self.month, self.day, self.year % 100)
    }

    fn weekday(self) -> usize {
        if self.year == 0 {
            return 0;
        }
        let year = usize::from(self.year) - usize::from(self.month <= 2);
        let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        (year + year / 4 - year / 100
            + year / 400
            + offsets[usize::from(self.month - 1)]
            + usize::from(self.day))
            % 7
            + 1
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Function {
    Substr,
    At,
    Left,
    Right,
    Str,
    Val,
    Ltrim,
    Rtrim,
    Trim,
    Upper,
    Lower,
    Len,
    Asc,
    Chr,
    Space,
    Replicate,
    Stuff,
    Transform,
    Abs,
    Int,
    Round,
    Max,
    Min,
    Sqrt,
    Mod,
    Exp,
    Log,
    Date,
    Dtoc,
    Ctod,
    Year,
    Month,
    Day,
    Dow,
    Cdow,
    Cmonth,
    Iif,
    Found,
    Eof,
    Bof,
    Deleted,
    Recno,
    RecCount,
    Alias,
    Dbf,
    Type,
    File,
    IsAlpha,
    IsLower,
    IsUpper,
}

impl Function {
    pub(super) fn parse(name: &str) -> Result<Self, &'static str> {
        Ok(match name.to_ascii_uppercase().as_str() {
            "SUBSTR" => Self::Substr,
            "AT" => Self::At,
            "LEFT" => Self::Left,
            "RIGHT" => Self::Right,
            "STR" => Self::Str,
            "VAL" => Self::Val,
            "LTRIM" => Self::Ltrim,
            "RTRIM" => Self::Rtrim,
            "TRIM" => Self::Trim,
            "UPPER" => Self::Upper,
            "LOWER" => Self::Lower,
            "LEN" => Self::Len,
            "ASC" => Self::Asc,
            "CHR" => Self::Chr,
            "SPACE" => Self::Space,
            "REPLICATE" => Self::Replicate,
            "STUFF" => Self::Stuff,
            "TRANSFORM" => Self::Transform,
            "ABS" => Self::Abs,
            "INT" => Self::Int,
            "ROUND" => Self::Round,
            "MAX" => Self::Max,
            "MIN" => Self::Min,
            "SQRT" => Self::Sqrt,
            "MOD" => Self::Mod,
            "EXP" => Self::Exp,
            "LOG" => Self::Log,
            "DATE" => Self::Date,
            "DTOC" => Self::Dtoc,
            "CTOD" => Self::Ctod,
            "YEAR" => Self::Year,
            "MONTH" => Self::Month,
            "DAY" => Self::Day,
            "DOW" => Self::Dow,
            "CDOW" => Self::Cdow,
            "CMONTH" => Self::Cmonth,
            "IIF" => Self::Iif,
            "FOUND" => Self::Found,
            "EOF" => Self::Eof,
            "BOF" => Self::Bof,
            "DELETED" => Self::Deleted,
            "RECNO" => Self::Recno,
            "RECCOUNT" => Self::RecCount,
            "ALIAS" => Self::Alias,
            "DBF" => Self::Dbf,
            "TYPE" => Self::Type,
            "FILE" => Self::File,
            "ISALPHA" => Self::IsAlpha,
            "ISLOWER" => Self::IsLower,
            "ISUPPER" => Self::IsUpper,
            _ => return Err("Function not found"),
        })
    }

    pub(super) fn arity(self) -> std::ops::RangeInclusive<usize> {
        use Function::*;
        match self {
            Date | Found | Eof | Bof | Deleted | Recno | RecCount | Alias | Dbf => 0..=0,
            Substr | At => 2..=3,
            Str => 1..=3,
            Left | Right | Replicate | Transform | Round | Max | Min | Mod => 2..=2,
            Stuff => 4..=4,
            Iif => 3..=3,
            _ => 1..=1,
        }
    }

    pub(super) fn evaluate(
        self,
        arguments: &[Expression],
        context: &Context<'_, '_>,
    ) -> Result<Value, &'static str> {
        use Function::*;
        let value = |index: usize| arguments[index].evaluate(context);
        let text = |index| value(index)?.text();
        let number = |index| value(index)?.number();
        let date = |index| value(index)?.date();
        let size = |index| -> Result<usize, &'static str> { to_size(number(index)?) };
        let result = match self {
            Substr => {
                let start = position(number(1)?)?;
                let length = if arguments.len() == 3 {
                    size(2)?
                } else {
                    usize::MAX
                };
                Value::Text(text(0)?.chars().skip(start).take(length).collect())
            }
            At => {
                let needle = text(0)?;
                let haystack = text(1)?;
                let occurrence = if arguments.len() == 3 {
                    position(number(2)?)?
                } else {
                    0
                };
                let found = if needle.is_empty() {
                    0
                } else {
                    haystack
                        .match_indices(&needle)
                        .nth(occurrence)
                        .map_or(0, |(offset, _)| haystack[..offset].chars().count() + 1)
                };
                Value::Number(found as f64)
            }
            Left | Right => {
                let source = text(0)?;
                let length = size(1)?;
                let skip = if matches!(self, Right) {
                    source.chars().count().saturating_sub(length)
                } else {
                    0
                };
                Value::Text(source.chars().skip(skip).take(length).collect())
            }
            Str => {
                let width = if arguments.len() >= 2 { size(1)? } else { 10 };
                let decimals = if arguments.len() == 3 { size(2)? } else { 0 };
                Value::Text(format_str(number(0)?, width, decimals)?)
            }
            Val => Value::Number(val(&text(0)?)?),
            Ltrim => Value::Text(text(0)?.trim_start_matches(' ').to_owned()),
            Rtrim | Trim => Value::Text(text(0)?.trim_end_matches(' ').to_owned()),
            Upper => Value::Text(text(0)?.to_uppercase()),
            Lower => Value::Text(text(0)?.to_lowercase()),
            Len => Value::Number(text(0)?.chars().count() as f64),
            Asc => {
                let first = text(0)?.chars().next().unwrap_or('\0');
                let byte = if first.is_ascii() {
                    first as u8
                } else {
                    encode_char(CodePage::Cp437, first)
                        .ok_or("Text contains a character outside CP437")?
                };
                Value::Number(f64::from(byte))
            }
            Chr => {
                let byte = number(0)?.trunc().rem_euclid(256.0) as u8;
                let ch = if byte.is_ascii() {
                    char::from(byte)
                } else {
                    decode_byte(CodePage::Cp437, byte)
                };
                Value::Text(ch.to_string())
            }
            Space => Value::Text(repeat(" ", size(0)?)?),
            Replicate => Value::Text(repeat(&text(0)?, size(1)?)?),
            Stuff => {
                let mut source = text(0)?;
                let start = char_offset(&source, position(number(1)?)?);
                let end = start + char_offset(&source[start..], size(2)?);
                let insert = text(3)?;
                if source.len() - (end - start) + insert.len() > MAX_FILE_BYTES {
                    return Err("Text expression exceeds 64 MiB");
                }
                source.replace_range(start..end, &insert);
                Value::Text(source)
            }
            Transform => Value::Text(transform(value(0)?, &text(1)?)?),
            Abs => Value::Number(number(0)?.abs()),
            Int => Value::Number(number(0)?.trunc() + 0.0),
            Round => Value::Number(round(number(0)?, number(1)?)?),
            Max | Min => {
                let (left, right) = (value(0)?, value(1)?);
                let maximum = matches!(self, Max);
                match (left, right) {
                    (Value::Number(left), Value::Number(right)) => Value::Number(if maximum {
                        left.max(right)
                    } else {
                        left.min(right)
                    }),
                    (Value::Date(left), Value::Date(right)) => Value::Date(if maximum {
                        left.max(right)
                    } else {
                        left.min(right)
                    }),
                    _ => return Err("Data type mismatch"),
                }
            }
            Sqrt => Value::Number(finite(number(0)?.sqrt())?),
            Mod => {
                let (left, right) = (number(0)?, number(1)?);
                if right == 0.0 {
                    return Err("Division by zero");
                }
                let remainder = left % right;
                Value::Number(
                    if remainder != 0.0 && remainder.is_sign_negative() != right.is_sign_negative()
                    {
                        remainder + right
                    } else {
                        remainder + 0.0
                    },
                )
            }
            Exp => Value::Number(finite(number(0)?.exp())?),
            Log => Value::Number(finite(number(0)?.ln())?),
            Date => {
                let (year, month, day) = writer::calendar_today();
                Value::Date(self::Date::new(year, month, day))
            }
            Dtoc => Value::Text(date(0)?.american()),
            Ctod => Value::Date(self::Date::from_american(&text(0)?)),
            Year => Value::Number(f64::from(date(0)?.year)),
            Month => Value::Number(f64::from(date(0)?.month)),
            Day => Value::Number(f64::from(date(0)?.day)),
            Dow => Value::Number(date(0)?.weekday() as f64),
            Cdow => Value::Text(
                [
                    "",
                    "Sunday",
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                ][date(0)?.weekday()]
                .to_owned(),
            ),
            Cmonth => Value::Text(
                [
                    "",
                    "January",
                    "February",
                    "March",
                    "April",
                    "May",
                    "June",
                    "July",
                    "August",
                    "September",
                    "October",
                    "November",
                    "December",
                ][usize::from(date(0)?.month)]
                .to_owned(),
            ),
            Iif => return value(if value(0)?.logical()? { 1 } else { 2 }),
            Found => Value::Logical(context.found),
            Alias => Value::Text(context.work.map_or("", WorkAreas::alias).to_owned()),
            Dbf => Value::Text(
                context
                    .work
                    .and_then(WorkAreas::open)
                    .map_or_else(String::new, |table| {
                        super::file_name(&table.path).into_owned()
                    }),
            ),
            Type => Value::Text(expression_type(&text(0)?, context).to_owned()),
            File => {
                let name = text(0)?;
                Value::Logical(context.work.is_some_and(|work| {
                    files::resolve(&work.directory.join(name.trim_end_matches(' ')))
                        .is_ok_and(|path| path.is_file())
                }))
            }
            IsAlpha | IsLower | IsUpper => {
                Value::Logical(text(0)?.chars().next().is_some_and(|ch| match self {
                    IsAlpha => ch.is_alphabetic(),
                    IsLower => ch.is_lowercase(),
                    IsUpper => ch.is_uppercase(),
                    _ => unreachable!(),
                }))
            }
            Recno | RecCount | Bof | Eof | Deleted => {
                let cursor = context.cursor.ok_or("No database in use")?;
                match self {
                    Recno => Value::Number(cursor.recno as f64),
                    RecCount => Value::Number(context.count as f64),
                    Bof => Value::Logical(cursor.bof),
                    Eof => Value::Logical(cursor.eof),
                    Deleted => Value::Logical(cursor.deleted),
                    _ => unreachable!(),
                }
            }
        };
        Ok(result)
    }
}

fn expression_type(source: &str, context: &Context<'_, '_>) -> &'static str {
    if context.type_depth >= 3 {
        return "U";
    }
    let fields = context
        .work
        .and_then(WorkAreas::open)
        .map_or(&[][..], |table| table.area.table().fields());
    let Ok(expression) = Expression::parse(source, fields) else {
        return "U";
    };
    let field = match &expression {
        Expression::Field(_, kind) => Some(*kind),
        Expression::QualifiedField(alias, name) => context
            .work
            .and_then(|work| work.qualified_field(alias, name).ok())
            .map(|(_, _, field)| field.kind()),
        _ => None,
    };
    match field {
        Some(FieldType::Character) => "C",
        Some(FieldType::Memo) => "M",
        Some(FieldType::Date) => "D",
        Some(FieldType::Logical) => "L",
        Some(FieldType::Numeric) => "N",
        None => expression
            .evaluate(&Context {
                type_depth: context.type_depth + 1,
                ..*context
            })
            .map_or("U", |value| value.kind()),
    }
}

fn to_size(number: f64) -> Result<usize, &'static str> {
    if number < 0.0 {
        return Err("Argument out of range");
    }
    Ok(number as usize)
}

fn position(number: f64) -> Result<usize, &'static str> {
    to_size(number)?
        .checked_sub(1)
        .ok_or("Argument out of range")
}

fn char_offset(text: &str, position: usize) -> usize {
    text.char_indices()
        .nth(position)
        .map_or(text.len(), |(offset, _)| offset)
}

fn repeat(text: &str, count: usize) -> Result<String, &'static str> {
    if text.len().saturating_mul(count) > MAX_FILE_BYTES {
        return Err("Text expression exceeds 64 MiB");
    }
    if text.is_empty() {
        return Ok(String::new());
    }
    Ok(text.repeat(count))
}

fn val(text: &str) -> Result<f64, &'static str> {
    let text = text.trim_start();
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let integer = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = integer;
    if let Some(fraction) = unsigned[integer..].strip_prefix('.') {
        end += 1 + fraction.bytes().take_while(u8::is_ascii_digit).count();
    }
    let end = end + text.len() - unsigned.len();
    finite(text[..end].parse().unwrap_or(0.0))
}

fn round(number: f64, decimals: f64) -> Result<f64, &'static str> {
    let decimals = decimals.trunc();
    if decimals > 308.0 {
        return Ok(number);
    }
    if decimals < -308.0 {
        return Ok(0.0);
    }
    let scale = 10_f64.powi(decimals as i32);
    let scaled = number * scale;
    if !scaled.is_finite() {
        return Ok(number);
    }
    // Multiplying a decimal by its scale can put a half fraction one ULP below the tie.
    let magnitude = scaled.abs();
    let integral = magnitude.trunc();
    let halves = magnitude - integral >= 0.5 || magnitude.next_up() - integral >= 0.5;
    let rounded = (integral + f64::from(halves)).copysign(scaled) / scale;
    finite(rounded + 0.0)
}

fn format_str(number: f64, width: usize, decimals: usize) -> Result<String, &'static str> {
    if width == 0 {
        return Err("Argument out of range");
    }
    if decimals >= width || (decimals != 0 && decimals + 1 >= width) {
        return repeat("*", width);
    }
    if width > MAX_FILE_BYTES {
        return Err("Text expression exceeds 64 MiB");
    }
    let number = round(number, decimals as f64)?;
    let formatted = format!("{number:.decimals$}");
    if formatted.len() > width {
        repeat("*", width)
    } else {
        Ok(format!("{formatted:>width$}"))
    }
}

pub(super) fn transform(value: Value, picture: &str) -> Result<String, &'static str> {
    let (flags, mask) = if let Some(specification) = picture.strip_prefix('@') {
        let (flags, mask) = super::command::word(specification);
        (flags.to_ascii_uppercase(), mask)
    } else {
        (String::new(), picture)
    };
    let result = match value {
        Value::Number(number) if !mask.is_empty() => numeric_picture(number, mask, &flags)?,
        Value::Text(text) if !mask.is_empty() => {
            let mut input = text.chars();
            mask.chars()
                .map(|position| {
                    if matches!(position, 'X' | 'A' | 'N' | '9' | '#' | '!' | 'L' | 'Y') {
                        let ch = input.next().unwrap_or(' ');
                        if position == '!' {
                            ch.to_uppercase().next().unwrap_or(ch)
                        } else {
                            ch
                        }
                    } else {
                        if !flags.contains('R') {
                            input.next();
                        }
                        position
                    }
                })
                .collect()
        }
        Value::Logical(logical) if !mask.is_empty() => mask
            .chars()
            .map(|position| match position {
                'Y' => {
                    if logical {
                        'Y'
                    } else {
                        'N'
                    }
                }
                'L' | '#' => {
                    if logical {
                        'T'
                    } else {
                        'F'
                    }
                }
                _ => position,
            })
            .collect(),
        _ => value.to_string(),
    };
    Ok(if flags.contains('!') {
        result.to_uppercase()
    } else {
        result
    })
}

fn numeric_picture(number: f64, mask: &str, flags: &str) -> Result<String, &'static str> {
    let slot = |ch| matches!(ch, '9' | '#' | '$' | '*');
    let (whole, fraction) = mask.split_once('.').unwrap_or((mask, ""));
    let width = whole.chars().filter(|&ch| slot(ch)).count();
    let places = fraction.chars().filter(|&ch| slot(ch)).count();
    if width == 0 || (flags.contains('Z') && number == 0.0) {
        return Ok(if width == 0 {
            mask.to_owned()
        } else {
            " ".repeat(mask.chars().count())
        });
    }
    let value = format_str(number, width + places + usize::from(places != 0), places)?;
    if value.starts_with('*') {
        return Ok("*".repeat(mask.chars().count()));
    }
    let (integer, decimals) = value.split_once('.').unwrap_or((&value, ""));
    let mut integer = integer.chars();
    let mut decimals = decimals.chars();
    let mut result = String::with_capacity(mask.len());
    let mut started = false;
    for ch in whole.chars() {
        if slot(ch) {
            let digit = integer.next().expect("integer picture width");
            started |= digit != ' ';
            result.push(if digit == ' ' && matches!(ch, '*' | '$') {
                ch
            } else {
                digit
            });
        } else if ch == ',' && !started {
            result.push(' ');
        } else {
            result.push(ch);
        }
    }
    if mask.contains('.') {
        result.push('.');
        for ch in fraction.chars() {
            result
                .write_char(if slot(ch) {
                    decimals.next().expect("fraction picture width")
                } else {
                    ch
                })
                .expect("write to string");
        }
    }
    Ok(if flags.contains('B') {
        format!(
            "{:<width$}",
            result.trim_start(),
            width = result.chars().count()
        )
    } else {
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gregorian_dates_handle_centuries_and_sunday_based_weekdays() {
        for (input, disk, weekday) in [
            ("01/01/0001", "00010101", 2),
            ("12/31/1999", "19991231", 6),
            ("01/02/2000", "20000102", 1),
            ("02/29/2000", "20000229", 3),
            ("02/29/2100", "        ", 0),
        ] {
            let date = Date::from_american(input);
            assert_eq!(date.disk(), disk);
            assert_eq!(Date::from_disk(disk), date);
            assert_eq!(date.weekday(), weekday);
        }
    }

    #[test]
    fn numeric_pictures_preserve_padding_and_handle_overflow() {
        assert_eq!(numeric_picture(42.0, "$9,999", "").as_deref(), Ok("$   42"));
        assert_eq!(numeric_picture(42.0, "9999", "B").as_deref(), Ok("42  "));
        assert_eq!(numeric_picture(0.0, "99.99", "Z").as_deref(), Ok("     "));
        assert_eq!(numeric_picture(42.0, "9.9", "").as_deref(), Ok("***"));
    }
}

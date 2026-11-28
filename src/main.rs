use std::error::Error;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use heritage_dbase::dbf::dbase3::{MAX_FILE_BYTES, Table};
use heritage_dbase::runtime::dbase3::{Command as Navigation, Position, WorkArea};

const USAGE: &str = "Usage:\n  heritage-dbase dbf inspect <file.dbf>\n  heritage-dbase dbf rows <file.dbf> [--deleted on|off]\n  heritage-dbase dbf navigate <file.dbf> <commands.prg> [--cursor]\n\nSupported profile: DOS dBASE III, non-memo DBF (0x03).";
const MAX_SCRIPT_BYTES: usize = 16 * 1024;
const MAX_COMMANDS: usize = 256;

enum Command<'a> {
    Help,
    Inspect(&'a Path),
    Rows {
        path: &'a Path,
        hide_deleted: bool,
    },
    Navigate {
        path: &'a Path,
        script: &'a Path,
        show_cursor: bool,
    },
}

fn parse_args(args: &[OsString]) -> Option<Command<'_>> {
    match args {
        [] => Some(Command::Help),
        [arg] if arg == "--help" || arg == "-h" => Some(Command::Help),
        [dbf, inspect, path] if dbf == "dbf" && inspect == "inspect" => {
            Some(Command::Inspect(Path::new(path)))
        }
        [dbf, rows, path] if dbf == "dbf" && rows == "rows" => Some(Command::Rows {
            path: Path::new(path),
            hide_deleted: false,
        }),
        [dbf, rows, path, deleted, value]
            if dbf == "dbf" && rows == "rows" && deleted == "--deleted" =>
        {
            let hide_deleted = match value.to_str()? {
                "on" => true,
                "off" => false,
                _ => return None,
            };
            Some(Command::Rows {
                path: Path::new(path),
                hide_deleted,
            })
        }
        [dbf, navigate, path, script] if dbf == "dbf" && navigate == "navigate" => {
            Some(Command::Navigate {
                path: Path::new(path),
                script: Path::new(script),
                show_cursor: false,
            })
        }
        [dbf, navigate, path, script, cursor]
            if dbf == "dbf" && navigate == "navigate" && cursor == "--cursor" =>
        {
            Some(Command::Navigate {
                path: Path::new(path),
                script: Path::new(script),
                show_cursor: true,
            })
        }
        _ => None,
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(command) = parse_args(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut out = BufWriter::new(io::stdout().lock());
    match run(command, &mut out).and_then(|()| Ok(out.flush()?)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("heritage-dbase: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command<'_>, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let path = match command {
        Command::Help => {
            writeln!(out, "{USAGE}")?;
            return Ok(());
        }
        Command::Inspect(path) | Command::Rows { path, .. } | Command::Navigate { path, .. } => {
            path
        }
    };
    let bytes = read_input(path, MAX_FILE_BYTES)?;
    let table = Table::parse(&bytes)?;

    match command {
        Command::Inspect(_) => inspect(&table, out)?,
        Command::Rows { hide_deleted, .. } => rows(&table, hide_deleted, out)?,
        Command::Navigate {
            script,
            show_cursor,
            ..
        } => navigate(&table, script, show_cursor, out)?,
        Command::Help => unreachable!(),
    }
    Ok(())
}

fn read_input(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let metadata = path.metadata()?;
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("input must be a regular file of at most {max_bytes} bytes"),
        )
    };
    if !metadata.is_file() || metadata.len() > max_bytes as u64 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(invalid());
    }
    Ok(bytes)
}

fn navigate(
    table: &Table<'_>,
    path: &Path,
    show_cursor: bool,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let bytes = read_input(path, MAX_SCRIPT_BYTES)?;
    if !bytes.is_ascii() {
        return Err("navigation script must contain ASCII text".into());
    }
    let script = std::str::from_utf8(&bytes)?;
    let mut area = WorkArea::new(table);
    let mut trace = Vec::new();
    for (index, line) in script.lines().enumerate() {
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let number = index + 1;
        if trace.len() == MAX_COMMANDS {
            return Err(format!(
                "line {number}: navigation script exceeds {MAX_COMMANDS} commands"
            )
            .into());
        }
        let command = line
            .parse::<Navigation>()
            .map_err(|error| format!("line {number}: {error}"))?;
        area.execute(command)
            .map_err(|error| format!("line {number}: {error}"))?;
        let state = match area.position() {
            Position::Record(_) => "record",
            Position::Bof(_) => "bof",
            Position::AfterLast => "eof",
            Position::Empty => "empty",
        };
        trace.push((number, state, area.cursor()));
    }
    if show_cursor {
        writeln!(out, "line\trecno\tbof\teof\tdeleted")?;
    } else {
        writeln!(out, "line\tstate\trecno\tdeleted")?;
    }
    for (line, state, cursor) in trace {
        if show_cursor {
            writeln!(
                out,
                "{line}\t{}\t{}\t{}\t{}",
                cursor.recno, cursor.bof, cursor.eof, cursor.deleted
            )?;
        } else if !cursor.eof {
            writeln!(out, "{line}\t{state}\t{}\t{}", cursor.recno, cursor.deleted)?;
        } else {
            writeln!(out, "{line}\t{state}\t\t")?;
        }
    }
    Ok(())
}

fn inspect(table: &Table<'_>, out: &mut impl Write) -> io::Result<()> {
    let [year, month, day] = table.update_date().0;
    writeln!(out, "marker\t03")?;
    writeln!(out, "updated-bytes\t{year}\t{month}\t{day}")?;
    writeln!(out, "records\t{}", table.record_count())?;
    writeln!(out, "record-width\t{}", table.record_width())?;
    for field in table.fields() {
        writeln!(
            out,
            "field\t{}\t{}\t{}\t{}",
            field.name(),
            field.kind().marker(),
            field.width(),
            field.decimals(),
        )?;
    }
    Ok(())
}

fn rows(table: &Table<'_>, hide_deleted: bool, out: &mut impl Write) -> io::Result<()> {
    write!(out, "recno\tdeleted")?;
    for field in table.fields() {
        write!(out, "\t{}", field.name())?;
    }
    writeln!(out)?;
    for record in table.records() {
        if hide_deleted && record.deleted() {
            continue;
        }
        write!(out, "{}\t{}", record.number(), record.deleted())?;
        for value in record.values() {
            write!(out, "\t")?;
            for &byte in value {
                match byte {
                    b'\\' => write!(out, "\\\\")?,
                    b' '..=b'~' => out.write_all(&[byte])?,
                    _ => write!(out, "\\x{byte:02x}")?,
                }
            }
        }
        writeln!(out)?;
    }
    Ok(())
}

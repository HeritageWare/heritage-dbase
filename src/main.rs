use std::error::Error;
use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

use heritage_dbase::dbf::dbase2;
use heritage_dbase::dbf::dbase3::{MAX_FILE_BYTES, Table};
use heritage_dbase::read_input;
use heritage_dbase::runtime::dbase3::{Command as Navigation, Position, WorkArea};
use heritage_dbase::session::{Profile, Session};
use heritage_dos_console::{CrosstermBackend, HeadlessBackend, parse_scripted_keys};

const USAGE: &str = "Usage:\n  heritage-dbase dbf inspect <file.dbf>\n  heritage-dbase dbf rows <file.dbf> [--deleted on|off]\n  heritage-dbase dbf navigate <file.dbf> <commands.prg> [--cursor]\n\nSupported profile: DOS dBASE III, non-memo DBF (0x03).";
const MAX_SCRIPT_BYTES: usize = 16 * 1024;
const MAX_COMMANDS: usize = 256;

enum Command<'a> {
    Help,
    Session(SessionOptions<'a>),
    Inspect {
        path: &'a Path,
        profile: Profile,
    },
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

#[derive(Default)]
struct SessionOptions<'a> {
    profile: Option<Profile>,
    directory: Option<&'a Path>,
    keys: Option<&'a Path>,
    program: Option<&'a str>,
    with: Option<&'a str>,
}

fn parse_args(args: &[OsString]) -> Option<Command<'_>> {
    match args {
        [arg] if arg == "--help" || arg == "-h" => Some(Command::Help),
        [dbf, inspect, path] if dbf == "dbf" && inspect == "inspect" => Some(Command::Inspect {
            path: Path::new(path),
            profile: Profile::Dbase3,
        }),
        [dbf, inspect, flag, profile, path]
            if dbf == "dbf" && inspect == "inspect" && flag == "--profile" =>
        {
            Some(Command::Inspect {
                path: Path::new(path),
                profile: parse_profile(profile)?,
            })
        }
        [dbf, inspect, path, flag, profile]
            if dbf == "dbf" && inspect == "inspect" && flag == "--profile" =>
        {
            Some(Command::Inspect {
                path: Path::new(path),
                profile: parse_profile(profile)?,
            })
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
        [] => Some(Command::Session(SessionOptions::default())),
        [run, options @ ..] if run == "run" => {
            if let Some((program, options)) = options.split_first()
                && !program.to_str()?.starts_with('-')
            {
                parse_session_options(options, Some(program.to_str()?))
            } else {
                parse_session_options(options, None)
            }
        }
        [option, ..] if option == "--profile" || option == "--headless-keys" => {
            parse_session_options(args, None)
        }
        _ => None,
    }
}

fn parse_session_options<'a>(
    args: &'a [OsString],
    program: Option<&'a str>,
) -> Option<Command<'a>> {
    let mut options = SessionOptions {
        program,
        ..SessionOptions::default()
    };
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args.next()?;
        match flag.to_str()? {
            "--profile" if options.profile.is_none() => {
                options.profile = Some(parse_profile(value)?);
            }
            "--dir" if options.directory.is_none() => options.directory = Some(Path::new(value)),
            "--headless-keys" if options.keys.is_none() => options.keys = Some(Path::new(value)),
            "--with" if options.with.is_none() && options.program.is_some() => {
                options.with = Some(value.to_str()?);
            }
            _ => return None,
        }
    }
    Some(Command::Session(options))
}

fn parse_profile(value: &OsString) -> Option<Profile> {
    match value.to_str()? {
        "dbase2" => Some(Profile::Dbase2),
        "dbase3" => Some(Profile::Dbase3),
        _ => None,
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(command) = parse_args(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = match command {
        Command::Session(options) => run_session(options),
        _ => {
            let mut out = BufWriter::new(io::stdout().lock());
            run(command, &mut out).and_then(|()| Ok(out.flush()?))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("heritage-dbase: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_session(options: SessionOptions<'_>) -> Result<(), Box<dyn Error>> {
    let directory = options
        .directory
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if !directory.is_dir() {
        return Err(format!("{} is not a directory", directory.display()).into());
    }
    let mut session = Session::with_profile(directory, options.profile.unwrap_or_default());
    if let Some(path) = options.keys {
        let script = read_input(path, MAX_SCRIPT_BYTES)?;
        let keys = parse_scripted_keys(str::from_utf8(&script)?)?;
        if let Some(program) = options.program {
            session.start_program(program, options.with)?;
        }
        session.run(&mut HeadlessBackend::with_keys(keys))?;
        writeln!(
            io::stdout().lock(),
            "{}",
            session.buffer().render_snapshot()
        )?;
    } else {
        let mut backend = CrosstermBackend::enter()?;
        if let Some(program) = options.program {
            session.start_program(program, options.with)?;
        }
        session.run(&mut backend)?;
    }
    Ok(())
}

fn run(command: Command<'_>, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let path = match command {
        Command::Help => {
            writeln!(out, "{USAGE}")?;
            return Ok(());
        }
        Command::Inspect { path, .. }
        | Command::Rows { path, .. }
        | Command::Navigate { path, .. } => path,
        Command::Session(_) => unreachable!(),
    };
    let bytes = read_input(path, MAX_FILE_BYTES)?;
    let table = if matches!(
        command,
        Command::Inspect {
            profile: Profile::Dbase2,
            ..
        }
    ) {
        dbase2::parse(&bytes)?
    } else {
        Table::parse(&bytes)?
    };

    match command {
        Command::Inspect { .. } => inspect(&table, out)?,
        Command::Rows { hide_deleted, .. } => rows(&table, hide_deleted, out)?,
        Command::Navigate {
            script,
            show_cursor,
            ..
        } => navigate(&table, script, show_cursor, out)?,
        Command::Help | Command::Session(_) => unreachable!(),
    }
    Ok(())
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
    writeln!(out, "marker\t{:02X}", table.marker())?;
    if table.marker() == 0x02 {
        writeln!(out, "updated-bytes\t{month}\t{day}\t{year}")?;
    } else {
        writeln!(out, "updated-bytes\t{year}\t{month}\t{day}")?;
    }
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

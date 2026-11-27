use std::error::Error;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use heritage_dbase::dbf::dbase3::{MAX_FILE_BYTES, Table};

const USAGE: &str = "Usage:\n  heritage-dbase dbf inspect <file.dbf>\n  heritage-dbase dbf rows <file.dbf> [--deleted on|off]\n\nSupported profile: DOS dBASE III, non-memo DBF (0x03).";

enum Command<'a> {
    Help,
    Inspect(&'a Path),
    Rows { path: &'a Path, hide_deleted: bool },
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
        Command::Inspect(path) | Command::Rows { path, .. } => path,
    };
    let metadata = path.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES as u64 {
        return Err("input must be a regular file of at most 64 MiB".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let table = Table::parse(&bytes)?;

    match command {
        Command::Inspect(_) => inspect(&table, out)?,
        Command::Rows { hide_deleted, .. } => rows(&table, hide_deleted, out)?,
        Command::Help => unreachable!(),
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

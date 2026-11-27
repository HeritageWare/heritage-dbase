use std::path::Path;
use std::process::Command as Process;

use heritage_dbase::dbf::dbase3::Table;
use heritage_dbase::runtime::dbase3::{Command, Error, Position, WorkArea};

const DEMO: &[u8] = include_bytes!("../fixtures/demo.dbf");

#[test]
fn commands_are_case_insensitive_and_reject_extra_syntax() {
    assert_eq!("gO tO bottom".parse(), Ok(Command::Bottom));
    assert_eq!("skip".parse(), Ok(Command::Skip(1)));
    assert_eq!("SKIP -2".parse(), Ok(Command::Skip(-2)));
    assert_eq!("GO 2".parse(), Ok(Command::Go(2)));
    assert_eq!("set deleted off".parse(), Ok(Command::SetDeleted(false)));
    for line in [
        "GO TOP junk",
        "GO TO",
        "SKIP +-1",
        "USE demo",
        "SET DELETED",
    ] {
        assert_eq!(line.parse::<Command>(), Err(Error::Syntax), "{line}");
    }
}

#[test]
fn physical_navigation_preserves_deletion_and_both_boundaries() {
    let table = Table::parse(DEMO).unwrap();
    let mut area = WorkArea::new(&table);
    assert_eq!(area.position(), Position::Record(1));
    area.execute(Command::Skip(1)).unwrap();
    assert!(area.current().unwrap().deleted());
    area.execute(Command::SetDeleted(true)).unwrap();
    assert_eq!(area.position(), Position::Record(2));
    area.execute(Command::Skip(1)).unwrap();
    assert_eq!(area.position(), Position::Record(3));
    area.execute(Command::Skip(1)).unwrap();
    assert_eq!(area.position(), Position::AfterLast);
    assert!(area.current().is_none());
    area.execute(Command::Skip(-2)).unwrap();
    assert_eq!(area.position(), Position::Record(1));
    area.execute(Command::Skip(i32::MIN)).unwrap();
    assert_eq!(area.position(), Position::Bof(1));
    assert_eq!(area.current().unwrap().number(), 1);
    area.execute(Command::Skip(1)).unwrap();
    assert_eq!(area.position(), Position::Record(3));
    assert_eq!(
        area.execute(Command::Go(0)),
        Err(Error::RecordOutOfRange(0))
    );
    assert_eq!(area.position(), Position::Record(3));
    area.execute(Command::Go(2)).unwrap();
    assert!(area.current().unwrap().deleted());
}

#[test]
fn all_hidden_rows_stay_addressable_by_physical_number() {
    let mut bytes = DEMO.to_vec();
    let header = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    let width = usize::from(u16::from_le_bytes([bytes[10], bytes[11]]));
    for number in 0..3 {
        bytes[header + width * number] = b'*';
    }
    let table = Table::parse(&bytes).unwrap();
    let mut area = WorkArea::new(&table);
    area.execute(Command::SetDeleted(true)).unwrap();
    area.execute(Command::Bottom).unwrap();
    assert_eq!(area.position(), Position::Empty);
    area.execute(Command::Skip(-1)).unwrap();
    assert!(area.current().is_none());
    area.execute(Command::Go(3)).unwrap();
    assert_eq!(area.position(), Position::Record(3));
    assert!(area.current().unwrap().deleted());
}

#[test]
fn cli_runs_the_checked_in_navigation_script() {
    let result = Process::new(env!("CARGO_BIN_EXE_heritage-dbase"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
        .args([
            "dbf",
            "navigate",
            "fixtures/demo.dbf",
            "fixtures/navigate.prg",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        concat!(
            "line\tstate\trecno\tdeleted\n",
            "2\trecord\t1\tfalse\n",
            "3\trecord\t2\ttrue\n",
            "4\trecord\t2\ttrue\n",
            "5\trecord\t1\tfalse\n",
            "6\trecord\t3\tfalse\n",
            "7\teof\t\t\n",
            "8\trecord\t3\tfalse\n",
            "9\trecord\t2\ttrue\n",
            "10\tbof\t1\tfalse\n",
            "11\trecord\t3\tfalse\n",
        ),
    );
}

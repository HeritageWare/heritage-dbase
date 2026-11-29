use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use heritage_dbase::dbf::{dbase2, dbase3::Table};
use heritage_dbase::session::Session;
use heritage_dos_console::{COLS, HeadlessBackend, ROWS, ScreenBuffer, parse_scripted_keys};

const DEMO: &[u8] = include_bytes!("../fixtures/demo.dbf");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        loop {
            let path = target.join(format!(
                "stage2d-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), bytes).unwrap();
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn replay(session: &mut Session, script: &str) -> ScreenBuffer {
    let mut backend = HeadlessBackend::with_keys(parse_scripted_keys(script).unwrap());
    session.run(&mut backend).unwrap();
    backend.last_frame().unwrap().clone()
}

fn commands(session: &mut Session, lines: &[&str]) -> String {
    let script: String = lines
        .iter()
        .map(|line| format!("TEXT:{line}\nENTER\n"))
        .collect();
    replay(session, &script).render_snapshot()
}

fn assert_line(snapshot: &str, expected: &str) {
    assert!(
        snapshot.lines().any(|line| line.trim_end() == expected),
        "{snapshot}"
    );
}

#[test]
fn memo_tables_write_display_pack_and_reopen_multiblock_cp437_text() {
    let dir = Workspace::new();
    let mut session = Session::new(dir.0.clone());
    replay(
        &mut session,
        concat!(
            "TEXT:CREATE notes\nENTER\n",
            "TEXT:NAME\nENTER\nTEXT:C\nENTER\nTEXT:8\nENTER\nENTER\n",
            "TEXT:NOTE\nENTER\nTEXT:M\nCTRL+W",
        ),
    );
    let empty = dir.read("notes.dbf");
    assert_eq!(empty[0], 0x83);
    assert_eq!(&empty[75..82], &[b'M', 9, 0, 0, 0, 10, 0]);
    let empty_memos = dir.read("notes.dbt");
    assert_eq!(empty_memos.len(), 512);
    assert_eq!(&empty_memos[..4], &1u32.to_le_bytes());

    let memo = format!("{}Café", "x".repeat(507));
    replay(
        &mut session,
        &format!(
            "TEXT:APPEND\nENTER\nTEXT:FIRST\nTAB\nTEXT:original\nCTRL+W\n\
             TEXT:APPEND\nENTER\nTEXT:SECOND\nTAB\nTEXT:{memo}\nCTRL+W\n\
             TEXT:EDIT 1\nENTER\nTAB\nTEXT:edited\nCTRL+N\nTEXT:detail\nCTRL+W",
        ),
    );
    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "? NOTE",
            "REPLACE NOTE WITH NOTE + ' memo'",
            "DISPLAY",
            "DISPLAY STRUCTURE",
        ],
    );
    assert_line(&screen, "edited");
    assert!(screen.contains("detail memo"));
    assert!(screen.contains("NOTE") && screen.contains("Memo") && screen.contains("10"));
    let dbf = dir.read("notes.dbf");
    let table = Table::parse(&dbf)
        .unwrap()
        .with_memos(dir.read("notes.dbt"))
        .unwrap();
    assert_eq!(
        table.record(1).unwrap().memo(1),
        Some(b"edited\r\ndetail memo".as_slice())
    );
    let rows = commands(&mut session, &["LIST NOTE FOR NAME = 'FIRST'"]);
    assert!(rows.contains("detail memo"));
    assert!(!rows.contains("Café"));

    commands(&mut session, &["GO TOP", "DELETE", "PACK", "QUIT"]);
    let dbf = dir.read("notes.dbf");
    let dbt = dir.read("notes.dbt");
    assert_eq!(dbt.len(), 3 * 512);
    assert_eq!(&dbt[..4], &3u32.to_le_bytes());
    assert_eq!(&dbt[1019..1025], b"Caf\x82\x1a\x1a");
    let table = Table::parse(&dbf).unwrap().with_memos(dbt).unwrap();
    assert_eq!(table.record_count(), 1);
    let record = table.record(1).unwrap();
    assert_eq!(
        record.values().collect::<Vec<_>>(),
        [b"SECOND  ".as_slice(), b"         1"]
    );
    assert_eq!(record.memo(1).unwrap().len(), 511);
    assert!(!record.deleted());

    let mut reopened = Session::new(dir.0.clone());
    let screen = commands(&mut reopened, &["USE NOTES.DBF", "? NOTE"]);
    assert!(screen.contains("Café"));
    let screen = commands(
        &mut reopened,
        &["CLEAR", "REPLACE NOTE WITH ''", "PACK", "? NOTE"],
    );
    assert!(screen.contains(". REPLACE NOTE WITH ''"));
    assert_eq!(dir.read("notes.dbt").len(), 512);
    let bytes = dir.read("notes.dbf");
    let table = Table::parse(&bytes)
        .unwrap()
        .with_memos(dir.read("notes.dbt"))
        .unwrap();
    assert_eq!(table.record(1).unwrap().memo(1), Some(b"".as_slice()));
}

#[test]
fn stale_and_missing_memo_sidecars_do_not_change_the_dbf() {
    let dir = Workspace::new();
    let mut session = Session::new(dir.0.clone());
    replay(
        &mut session,
        "TEXT:CREATE notes\nENTER\nTEXT:NOTE\nTAB\nTEXT:M\nCTRL+W\n\
        TEXT:APPEND\nENTER\nTEXT:original\nCTRL+W",
    );
    let dbf = dir.read("notes.dbf");
    let mut dbt = dir.read("notes.dbt");
    dbt[512] = b'O';
    dir.write("notes.dbt", &dbt);
    let screen = commands(&mut session, &["REPLACE NOTE WITH 'discarded'"]);
    assert!(screen.contains("Cannot update DBT: File changed since it was opened"));
    assert_eq!(dir.read("notes.dbf"), dbf);
    assert_eq!(dir.read("notes.dbt"), dbt);

    fs::remove_file(dir.0.join("notes.dbt")).unwrap();
    let screen = commands(&mut session, &["USE notes", "? NOTE"]);
    assert!(screen.contains("Cannot open DBT"));
    assert_line(&screen, "original");
    assert_eq!(dir.read("notes.dbf"), dbf);
}

#[test]
fn work_areas_keep_their_tables_cursors_and_locate_state() {
    let dir = Workspace::new();
    dir.write("people.dbf", DEMO);
    dir.write("orders.dbf", DEMO);
    let mut session = Session::new(dir.0.clone());

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "SELECT 1",
            "USE people",
            "LOCATE FOR PEOPLE->NAME = 'BETA' .OR. PEOPLE->NAME = 'CAFé'",
            "SELECT 2",
            "USE orders.DBF",
            "? A->NAME",
            "? ALIAS()",
            "? RECNO()",
            "DISPLAY A->NAME, ORDERS->NAME",
        ],
    );
    assert_line(&screen, "BETA");
    assert_line(&screen, "ORDERS");
    assert_line(&screen, "1");
    assert!(screen.contains("BETA") && screen.contains("ALPHA"));

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "REPLACE PEOPLE->NAME WITH B->NAME FOR A->NAME = 'BETA'",
            "DISPLAY STATUS A",
            "? ALIAS()",
            "LIST OFF A->NAME, B->NAME FOR B->NAME = A->NAME",
        ],
    );
    assert_line(&screen, "Work area: 1");
    assert_line(&screen, "Alias: PEOPLE");
    assert_line(&screen, "ORDERS");
    assert!(screen.contains("ALPHA"));
    assert!(!screen.contains("End of file encountered"));
    let bytes = dir.read("people.dbf");
    assert_eq!(
        Table::parse(&bytes)
            .unwrap()
            .record(2)
            .unwrap()
            .values()
            .next(),
        Some(b"ALPHA   ".as_slice())
    );
    assert_eq!(dir.read("orders.dbf"), DEMO);

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "SELECT 1",
            "? RECNO()",
            "CONTINUE",
            "? NAME",
            "SELECT ORDERS",
            "USE",
            "? ALIAS()",
            "SELECT J",
            "DISPLAY STATUS",
            "SELECT 11",
            "SELECT PEOPLE",
            "? RECNO()",
        ],
    );
    assert_line(&screen, "2");
    assert_line(&screen, "Record: 3");
    assert_line(&screen, "CAFé");
    assert_line(&screen, "Work area: 10");
    assert_line(&screen, "Invalid work area");
    assert_line(&screen, "3");
}

#[test]
fn assist_opens_a_real_table_lists_records_and_returns_to_the_dot_prompt() {
    let dir = Workspace::new();
    dir.write("demo table.dbf", DEMO);
    let mut session = Session::new(dir.0.clone());
    let menu = replay(&mut session, "TEXT:ASSIST\nENTER");
    let lines = menu.render_text_lines();
    assert_eq!(lines.len(), ROWS);
    assert!(lines.iter().all(|line| line.chars().count() == COLS));
    for label in [
        "Set Up", "Create", "Update", "Position", "Retrieve", "Organize", "Modify", "Tools",
    ] {
        assert!(lines[0].contains(label), "{label}");
    }
    assert!(lines[2].contains("Database file"));

    let listed = replay(
        &mut session,
        "ENTER\nTEXT:\"demo table\"\nENTER\nRIGHT\nRIGHT\nRIGHT\nRIGHT\nENTER",
    );
    let snapshot = listed.render_snapshot();
    assert!(snapshot.contains(". USE \"demo table\""));
    assert!(snapshot.contains(". LIST"));
    assert!(snapshot.contains("ALPHA") && snapshot.contains("CAFé"));
    assert!(!listed.cursor().2);

    let dot = replay(&mut session, "ESC");
    assert_line(&dot.render_snapshot(), ".");
    assert!(!dot.render_text_lines()[0].contains("Retrieve"));
    assert!(dot.cursor().2);
    let screen = commands(&mut session, &["? EOF()", "GO TOP", "? NAME"]);
    assert_line(&screen, ".T.");
    assert_line(&screen, "ALPHA");

    let quit_menu = replay(&mut session, "F2\nLEFT\nDOWN");
    assert!(quit_menu.render_snapshot().contains("Quit ASSIST"));
    let dot = replay(&mut session, "ENTER");
    assert_line(&dot.render_snapshot(), ".");
    assert!(dot.cursor().2);
    assert_eq!(dir.read("demo table.dbf"), DEMO);
}

#[test]
fn dbase2_cli_round_trips_a_fixed_header_and_physical_records() {
    let dir = Workspace::new();
    let exe = env!("CARGO_BIN_EXE_heritage-dbase");
    dir.write(
        "create.keys",
        concat!(
            "TEXT:CREATE produce\nENTER\n",
            "TEXT:NAME\nTAB\nTEXT:C\nTAB\nTEXT:8\nTAB\nTAB\n",
            "TEXT:PRICE\nTAB\nTEXT:N\nTAB\nTEXT:6\nTAB\nTEXT:2\nTAB\n",
            "TEXT:ACTIVE\nTAB\nTEXT:L\nCTRL+W\n",
            "TEXT:APPEND\nENTER\nTEXT:APPLE\nTAB\nTEXT:1.25\nTAB\nTEXT:T\nCTRL+W\n",
            "TEXT:APPEND\nENTER\nTEXT:PEAR\nTAB\nTEXT:2.50\nTAB\nTEXT:N\nCTRL+W\n",
            "TEXT:EDIT 2\nENTER\nTEXT:PLUM\nCTRL+W\n",
            "TEXT:GO TOP\nENTER\nTEXT:BROWSE\nENTER\nESC\n",
            "TEXT:DELETE\nENTER\nTEXT:RECALL\nENTER\nTEXT:DELETE\nENTER\n",
            "TEXT:CLEAR\nENTER\nTEXT:LIST\nENTER\nTEXT:DISPLAY STRUCTURE\nENTER\nTEXT:QUIT\nENTER",
        ),
    );
    let run = |keys: &str| {
        let output = Command::new(exe)
            .arg("--headless-keys")
            .arg(dir.0.join(keys))
            .args(["--profile", "dbase2", "--dir"])
            .arg(&dir.0)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty());
        String::from_utf8(output.stdout).unwrap()
    };
    dir.write("empty.keys", "");
    let startup = run("empty.keys");
    assert!(startup.contains("Profile: dBASE II (DOS)"));
    assert_line(&startup, ".");

    let screen = run("create.keys");
    assert!(screen.contains("APPLE") && screen.contains("PLUM") && screen.contains("Numeric"));
    assert!(screen.contains("Number of records: 2"));
    let before = dir.read("produce.dbf");
    assert_eq!(&before[..3], &[0x02, 2, 0]);
    assert!((1..=12).contains(&before[3]));
    assert!((1..=31).contains(&before[4]));
    assert!(before[5] < 100);
    assert_eq!(&before[6..8], &[16, 0]);
    for (offset, name, attributes) in [
        (8, b"NAME\0\0\0\0\0\0\0".as_slice(), [b'C', 8, 1, 0, 0]),
        (24, b"PRICE\0\0\0\0\0\0".as_slice(), [b'N', 6, 9, 0, 2]),
        (40, b"ACTIVE\0\0\0\0\0".as_slice(), [b'L', 1, 15, 0, 0]),
    ] {
        assert_eq!(&before[offset..offset + 11], name);
        assert_eq!(&before[offset + 11..offset + 16], &attributes);
    }
    assert_eq!(before[56], 0x0D);
    assert!(before[57..520].iter().all(|&byte| byte == 0));
    assert_eq!(&before[520..], b"*APPLE     1.25T PLUM      2.50F\x1a");

    dir.write(
        "pack.keys",
        concat!(
            "TEXT:USE PRODUCE.DBF\nENTER\nTEXT:GO 1\nENTER\nTEXT:SKIP\nENTER\n",
            "TEXT:DISPLAY\nENTER\nTEXT:PACK\nENTER\nTEXT:? NAME\nENTER\nTEXT:QUIT\nENTER",
        ),
    );
    let screen = run("pack.keys");
    assert_line(&screen, "PLUM");
    assert!(screen.contains(". QUIT") && screen.contains("visible=false"));
    let packed = dir.read("produce.dbf");
    assert_eq!(&packed[..3], &[0x02, 1, 0]);
    assert_eq!(&packed[520..], b" PLUM      2.50F\x1a");
    let table = dbase2::parse(&packed).unwrap();
    assert_eq!(table.record_count(), 1);
    assert!(!table.record(1).unwrap().deleted());
    assert!(!dir.0.join("produce.dbt").exists());

    let output = Command::new(exe)
        .args(["dbf", "inspect", "--profile", "dbase2"])
        .arg(dir.0.join("produce.dbf"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with("marker\t02\nupdated-bytes\t"));
    assert!(stdout.contains("records\t1\nrecord-width\t16\nfield\tNAME\tC\t8\t0\n"));
}

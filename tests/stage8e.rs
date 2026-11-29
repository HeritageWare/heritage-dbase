use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use heritage_dbase::dbf::dbase3::Table;
use heritage_dbase::session::Session;
use heritage_dos_console::{COLS, HeadlessBackend, ROWS, ScreenBuffer, parse_scripted_keys};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        loop {
            let path = target.join(format!(
                "stage8e-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    fn session(&self) -> Session {
        Session::new(self.0.clone())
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

fn commands(session: &mut Session, lines: &[&str]) -> ScreenBuffer {
    let keys = lines
        .iter()
        .map(|line| format!("TEXT:{line}\nENTER\n"))
        .collect::<String>();
    replay(session, &keys)
}

fn create_stock(session: &mut Session) {
    replay(
        session,
        concat!(
            "TEXT:CREATE STOCK\nENTER\n",
            "TEXT:NAME\nTAB\nTEXT:C\nTAB\nTEXT:8\nTAB\nTAB\n",
            "TEXT:PRICE\nTAB\nTEXT:N\nTAB\nTEXT:7\nTAB\nTEXT:2\nTAB\n",
            "TEXT:ACTIVE\nTAB\nTEXT:L\nTAB\nTAB\nTAB\n",
            "TEXT:STAMP\nTAB\nTEXT:D\nTAB\nTAB\nTAB\nCTRL+W",
        ),
    );
}

fn seed_stock(session: &mut Session, records: &[(&str, u32)]) {
    create_stock(session);
    for (name, price) in records {
        commands(
            session,
            &[
                "APPEND BLANK",
                &format!("REPLACE NAME WITH '{name}'"),
                &format!("REPLACE PRICE WITH {price}"),
            ],
        );
    }
}

fn assert_screen(frame: &ScreenBuffer, row: usize, text: &str) {
    let lines = frame.render_text_lines();
    assert_eq!(lines.len(), ROWS);
    assert!(lines.iter().all(|line| line.chars().count() == COLS));
    assert!(lines[row].contains(text), "{}", frame.render_snapshot());
}

fn assert_reply(session: &mut Session, command: &str, reply: &str) {
    let frame = commands(session, &["CLEAR", command]);
    assert!(
        frame
            .render_text_lines()
            .iter()
            .any(|line| line.trim_end() == reply),
        "{}",
        frame.render_snapshot(),
    );
}

fn field(table: &Table<'_>, number: usize, index: usize) -> Vec<u8> {
    table
        .record(number)
        .unwrap()
        .values()
        .nth(index)
        .unwrap()
        .to_vec()
}

#[test]
fn browse_projects_fields_and_stages_edits_in_visible_index_order() {
    let dir = Workspace::new();
    let mut session = dir.session();
    seed_stock(
        &mut session,
        &[
            ("ZULU", 4),
            ("ALPHA", 3),
            ("BRAVO", 2),
            ("ECHO", 1),
            ("DELTA", 5),
        ],
    );
    let grid = commands(
        &mut session,
        &[
            "DELETE RECORD 2",
            "INDEX ON NAME TO BYNAME",
            "SET DELETED ON",
            "SET FILTER TO PRICE >= 2",
            "GO 2",
            "BROWSE FIELDS PRICE, name, ACTIVE, STAMP NOAPPEND",
        ],
    );
    assert_screen(&grid, 0, "BROWSE");
    assert_screen(&grid, 2, "PRICE   NAME");
    assert_screen(&grid, 3, "BRAVO");
    assert_screen(&grid, 4, "DELTA");
    assert_screen(&grid, 5, "ZULU");
    assert_screen(&grid, 21, "Record 3/5");
    let screen = grid.render_snapshot();
    assert!(!screen.contains("ALPHA") && !screen.contains("ECHO"));

    let marked = replay(
        &mut session,
        concat!(
            "TAB\nTEXT:GAMMA\nSHIFT+TAB\nTEXT:12.34\n",
            "RIGHT\nRIGHT\nTEXT:Y\nTAB\nTEXT:20240229\nCTRL+U",
        ),
    );
    assert_screen(&marked, 3, "3*");
    assert_screen(&marked, 21, "Record 3/5  Del");

    let next = replay(&mut session, "DOWN\nLEFT\nLEFT\nLEFT\nTEXT:6.25");
    assert_screen(&next, 21, "Record 5/5");
    replay(&mut session, "UP\nCTRL+W");

    let dbf = dir.bytes("stock.dbf");
    let ndx = dir.bytes("byname.ndx");
    let table = Table::parse(&dbf).unwrap();
    assert!(table.record(3).unwrap().deleted());
    assert_eq!(field(&table, 3, 0), b"GAMMA   ");
    assert_eq!(field(&table, 3, 1), b"  12.34");
    assert_eq!(field(&table, 3, 2), b"T");
    assert_eq!(field(&table, 3, 3), b"20240229");
    assert_eq!(field(&table, 5, 1), b"   6.25");
    assert_reply(&mut session, "? RECNO()", "3");

    let mut reopened = dir.session();
    commands(&mut reopened, &["USE STOCK INDEX BYNAME", "SEEK 'GAMMA'"]);
    assert_reply(&mut reopened, "? RECNO()", "3");
    commands(&mut reopened, &["SEEK 'BRAVO'"]);
    assert_reply(&mut reopened, "? FOUND()", ".F.");

    commands(&mut reopened, &["GO 3", "BROWSE"]);
    let recalled = replay(&mut reopened, "CTRL+U\nTEXT:DISCARD");
    assert_screen(&recalled, 21, "Record 3/5");
    assert!(!recalled.render_text_lines()[21].contains("Del"));
    replay(&mut reopened, "ESC");
    assert_eq!(dir.bytes("stock.dbf"), dbf);
    assert_eq!(dir.bytes("byname.ndx"), ndx);
}

#[test]
fn browse_pages_and_noappend_keeps_navigation_inside_existing_rows() {
    let dir = Workspace::new();
    let mut session = dir.session();
    create_stock(&mut session);
    commands(&mut session, &["APPEND BLANK"; 40]);
    let expected = dir.bytes("stock.dbf");
    let frame = commands(&mut session, &["GO TOP", "BROWSE FIELDS NAME NOAPPEND"]);
    assert_screen(&frame, 21, "Record 1/40");
    assert_eq!(frame.cursor(), (3, 12, true));

    let page = replay(&mut session, "PGDN");
    assert_screen(&page, 21, "Record 19/40");
    let first = replay(&mut session, "PGUP");
    assert_screen(&first, 21, "Record 1/40");
    let last = replay(&mut session, "PGDN\nPGDN\nPGDN\nDOWN");
    assert_screen(&last, 21, "Record 40/40");
    replay(&mut session, "CTRL+END");
    assert_eq!(dir.bytes("stock.dbf"), expected);
}

#[test]
fn browse_can_append_and_noappend_handles_an_empty_view() {
    let dir = Workspace::new();
    let mut session = dir.session();
    create_stock(&mut session);
    commands(&mut session, &["INDEX ON NAME TO BYNAME"]);
    let empty = commands(&mut session, &["BROWSE NOAPPEND"]);
    assert_screen(&empty, 3, "No records");
    replay(&mut session, "DOWN\nTEXT:IGNORED\nCTRL+W");
    let bytes = dir.bytes("stock.dbf");
    assert_eq!(Table::parse(&bytes).unwrap().record_count(), 0);

    commands(&mut session, &["BROWSE FIELDS NAME"]);
    let new = replay(&mut session, "TEXT:FIRST");
    assert_screen(&new, 21, "Record 1  New");
    replay(&mut session, "CTRL+END");
    commands(&mut session, &["BROWSE FIELDS NAME"]);
    replay(&mut session, "DOWN\nTEXT:SECOND\nUP\nCTRL+W");
    let bytes = dir.bytes("stock.dbf");
    let table = Table::parse(&bytes).unwrap();
    assert_eq!(table.record_count(), 2);
    assert_eq!(field(&table, 1, 0), b"FIRST   ");
    assert_eq!(field(&table, 2, 0), b"SECOND  ");

    let mut reopened = dir.session();
    commands(&mut reopened, &["USE STOCK INDEX BYNAME", "SEEK 'SECOND'"]);
    assert_reply(&mut reopened, "? RECNO()", "2");
}

#[test]
fn browse_nofollow_retains_the_related_area_cursor() {
    let dir = Workspace::new();
    let mut session = dir.session();
    seed_stock(&mut session, &[("FIRST", 1), ("SECOND", 2)]);
    commands(
        &mut session,
        &[
            "COPY TO CHILDREN",
            "SELECT 2",
            "USE CHILDREN",
            "SELECT 1",
            "GO TOP",
            "SET RELATION TO RECNO() INTO CHILDREN",
            "BROWSE NOFOLLOW",
        ],
    );
    replay(&mut session, "DOWN\nESC");
    assert_reply(&mut session, "? RECNO()", "2");
    commands(&mut session, &["SELECT 2"]);
    assert_reply(&mut session, "? RECNO()", "1");

    commands(&mut session, &["SELECT 1", "GO TOP", "BROWSE"]);
    replay(&mut session, "DOWN\nESC");
    commands(&mut session, &["SELECT 2"]);
    assert_reply(&mut session, "? RECNO()", "2");
}

#[test]
fn edit_and_change_use_record_forms_with_scopes_and_conditions() {
    let dir = Workspace::new();
    let mut session = dir.session();
    seed_stock(
        &mut session,
        &[("ZULU", 1), ("ALPHA", 2), ("BETA", 3), ("DELTA", 4)],
    );
    commands(&mut session, &["INDEX ON NAME TO BYNAME", "GO TOP"]);
    let form = commands(&mut session, &["EDIT RECORD 1"]);
    assert_screen(&form, 0, "EDIT  Record 1");
    assert_screen(&form, 3, "NAME         ZULU");
    assert_screen(&form, 4, "PRICE        1.00");
    let marked = replay(&mut session, "PGDN\nCTRL+U\nTEXT:OMEGA");
    assert_screen(&marked, 21, "Record 1/4  Del");
    replay(&mut session, "CTRL+W");

    let form = commands(&mut session, &["GO TOP", "EDIT NEXT 2"]);
    assert_screen(&form, 0, "EDIT  Record 2");
    let last = replay(&mut session, "PGDN\nPGDN\nTEXT:CANCEL");
    assert_screen(&last, 0, "EDIT  Record 3");
    let before = dir.bytes("stock.dbf");
    replay(&mut session, "ESC");
    assert_eq!(dir.bytes("stock.dbf"), before);

    let form = commands(
        &mut session,
        &[
            "SET DELETED ON",
            "CHANGE FIELDS STAMP, PRICE ALL FOR PRICE >= 3",
        ],
    );
    assert_screen(&form, 0, "CHANGE  Record 3");
    assert_screen(&form, 3, "STAMP");
    assert_screen(&form, 4, "PRICE        3.00");
    assert!(!form.render_snapshot().contains("ACTIVE"));
    let last = replay(
        &mut session,
        "TEXT:20260405\nPGDN\nTEXT:20261031\nTAB\nTEXT:9",
    );
    assert_screen(&last, 0, "CHANGE  Record 4");
    let first = replay(&mut session, "PGUP");
    assert_screen(&first, 0, "CHANGE  Record 3");
    replay(&mut session, "CTRL+W");

    let bytes = dir.bytes("stock.dbf");
    let table = Table::parse(&bytes).unwrap();
    assert!(table.record(1).unwrap().deleted());
    assert_eq!(field(&table, 1, 0), b"OMEGA   ");
    assert_eq!(field(&table, 2, 3), b"        ");
    assert_eq!(field(&table, 3, 3), b"20260405");
    assert_eq!(field(&table, 4, 3), b"20261031");
    assert_eq!(field(&table, 4, 1), b"   9.00");

    let empty = commands(&mut session, &["CHANGE ALL FOR PRICE < 0"]);
    assert_screen(&empty, 3, "No records");
    replay(&mut session, "CTRL+W");
    assert_eq!(dir.bytes("stock.dbf"), bytes);
}

#[test]
fn a_failed_browse_save_leaves_all_drafts_and_files_intact() {
    let dir = Workspace::new();
    let mut session = dir.session();
    seed_stock(&mut session, &[("FIRST", 1), ("SECOND", 2)]);
    commands(
        &mut session,
        &["INDEX ON NAME TO BYNAME", "BROWSE FIELDS NAME, STAMP"],
    );
    let dbf = dir.bytes("stock.dbf");
    let ndx = dir.bytes("byname.ndx");

    let error = replay(
        &mut session,
        "TEXT:NEW\nCTRL+U\nDOWN\nTAB\nTEXT:20230229\nCTRL+W",
    );
    assert_screen(
        &error,
        22,
        "Record 2, STAMP: Enter a valid date as YYYYMMDD",
    );
    assert_eq!(dir.bytes("stock.dbf"), dbf);
    assert_eq!(dir.bytes("byname.ndx"), ndx);

    replay(&mut session, "BACKTAB\nTAB\nTEXT:20240229\nCTRL+END");
    let bytes = dir.bytes("stock.dbf");
    let table = Table::parse(&bytes).unwrap();
    assert!(table.record(1).unwrap().deleted());
    assert_eq!(field(&table, 1, 0), b"NEW     ");
    assert_eq!(field(&table, 2, 3), b"20240229");
    commands(&mut session, &["SEEK 'NEW'"]);
    assert_reply(&mut session, "? RECNO()", "1");
}

#[test]
fn append_saves_successive_records_and_discards_the_empty_or_canceled_form() {
    let dir = Workspace::new();
    let mut session = dir.session();
    create_stock(&mut session);
    commands(&mut session, &["INDEX ON PRICE TO BYPRICE", "APPEND"]);
    let next = replay(
        &mut session,
        "TEXT:ZULU\nTAB\nTEXT:3.25\nTAB\nTEXT:N\nTAB\nTEXT:20231105\nENTER",
    );
    assert_screen(&next, 0, "APPEND  Record 2");
    assert_screen(&next, 21, "Record 2  New");
    let next = replay(&mut session, "TEXT:ALPHA\nTAB\nTEXT:1.25\nTAB\nTAB\nENTER");
    assert_screen(&next, 0, "APPEND  Record 3");

    let dbf = dir.bytes("stock.dbf");
    let ndx = dir.bytes("byprice.ndx");
    replay(&mut session, "TEXT:CANCEL\nESC");
    assert_eq!(dir.bytes("stock.dbf"), dbf);
    assert_eq!(dir.bytes("byprice.ndx"), ndx);
    commands(&mut session, &["APPEND"]);
    replay(&mut session, "TAB\nTAB\nTAB\nENTER");
    commands(&mut session, &["APPEND"]);
    replay(&mut session, "TEXT:X\nBACKSPACE\nCTRL+W");
    assert_eq!(dir.bytes("stock.dbf"), dbf);
    assert_eq!(dir.bytes("byprice.ndx"), ndx);

    let table = Table::parse(&dbf).unwrap();
    assert_eq!(table.record_count(), 2);
    assert_eq!(field(&table, 1, 2), b"F");
    assert_eq!(field(&table, 1, 3), b"20231105");
    assert_eq!(field(&table, 2, 0), b"ALPHA   ");
    assert_eq!(field(&table, 2, 1), b"   1.25");
    let mut reopened = dir.session();
    commands(&mut reopened, &["USE STOCK INDEX BYPRICE", "GO TOP"]);
    assert_reply(&mut reopened, "? NAME", "ALPHA");
    commands(&mut reopened, &["SEEK 3.25"]);
    assert_reply(&mut reopened, "? RECNO()", "1");
}

#[test]
fn append_can_retry_after_an_active_index_update_fails() {
    let dir = Workspace::new();
    let mut session = dir.session();
    create_stock(&mut session);
    commands(&mut session, &["INDEX ON NAME TO BYNAME", "APPEND"]);
    let dbf = dir.bytes("stock.dbf");
    let ndx = dir.bytes("byname.ndx");
    let path = dir.0.join("byname.ndx");
    fs::write(&path, b"stale").unwrap();
    let error = replay(&mut session, "TEXT:RETRY\nCTRL+W");
    assert_screen(&error, 0, "APPEND  Record 1");
    assert_screen(&error, 22, "Cannot update NDX");
    assert_eq!(dir.bytes("stock.dbf"), dbf);
    assert_eq!(dir.bytes("byname.ndx"), b"stale");

    fs::write(path, ndx).unwrap();
    replay(&mut session, "CTRL+W");
    commands(&mut session, &["SEEK 'RETRY'"]);
    assert_reply(&mut session, "? FOUND()", ".T.");
    let bytes = dir.bytes("stock.dbf");
    let table = Table::parse(&bytes).unwrap();
    assert_eq!(table.record_count(), 1);
    assert_eq!(field(&table, 1, 0), b"RETRY   ");
}

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use heritage_dbase::dbf::dbase3::Table;
use heritage_dbase::session::Session;
use heritage_dos_console::{COLS, HeadlessBackend, ROWS, ScreenBuffer, parse_scripted_keys};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&base).unwrap();
        loop {
            let name = format!(
                "session-write-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            );
            let path = base.join(name);
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        fs::read(self.path(name)).unwrap()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn replay(session: &mut Session, script: &str) -> HeadlessBackend {
    let mut backend = HeadlessBackend::with_keys(parse_scripted_keys(script).unwrap());
    session.run(&mut backend).unwrap();
    backend
}

fn commands(session: &mut Session, lines: &[&str]) -> HeadlessBackend {
    let script: String = lines
        .iter()
        .map(|line| format!("TEXT:{line}\nENTER\n"))
        .collect();
    replay(session, &script)
}

fn lines(frame: &ScreenBuffer) -> Vec<String> {
    frame
        .render_text_lines()
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

fn replies(session: &mut Session, command: &str) -> Vec<String> {
    let frame = commands(session, &["CLEAR", command]);
    lines(frame.last_frame().unwrap())
}

fn values(table: &Table<'_>, record: usize) -> Vec<Vec<u8>> {
    table
        .record(record)
        .unwrap()
        .values()
        .map(<[u8]>::to_vec)
        .collect()
}

fn assert_order(session: &mut Session, expected: &[&str]) {
    let output = replies(session, "LIST OFF");
    let actual: Vec<_> = output
        .iter()
        .skip(2)
        .take(expected.len())
        .map(|line| line.split_ascii_whitespace().next().unwrap())
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(output[2 + expected.len()], ".");
}

#[test]
fn writes_edits_browses_indexes_and_executes_a_saved_program() {
    let dir = Workspace::new();
    let mut session = Session::new(dir.0.clone());
    replay(&mut session, "TEXT:CREATE canceled\nENTER\nTEXT:ABORT\nESC");
    assert!(!dir.path("canceled.dbf").exists());

    let created = replay(
        &mut session,
        concat!(
            "TEXT:CREATE stock\nENTER\n",
            "TEXT:NAME\nENTER\nTEXT:C\nENTER\nTEXT:8\nENTER\nENTER\n",
            "TEXT:PRICE\nTAB\nTEXT:N\nTAB\nTEXT:8\nTAB\nTEXT:2\nTAB\n",
            "TEXT:ACTIVE\nENTER\nTEXT:L\nENTER\nENTER\nENTER\n",
            "TEXT:STAMP\nENTER\nTEXT:D\nENTER\nENTER\nENTER\nENTER",
        ),
    );
    let structure = &created.frames()[13];
    let screen = structure.render_text_lines();
    assert_eq!(screen.len(), ROWS);
    assert!(screen.iter().all(|line| line.chars().count() == COLS));
    assert!(screen[0].contains("CREATE"));
    assert!(screen[2].contains("Field Name") && screen[2].contains("Dec"));
    let empty = dir.bytes("stock.dbf");
    assert_eq!(empty[0], 0x03);
    assert_eq!(&empty[4..12], &[0, 0, 0, 0, 161, 0, 26, 0]);
    assert_eq!(&empty[160..], &[0x0D, 0x1A]);
    for (offset, marker, start, width, decimals) in [
        (32, b'C', 1, 8, 0),
        (64, b'N', 9, 8, 2),
        (96, b'L', 17, 1, 0),
        (128, b'D', 18, 8, 0),
    ] {
        assert_eq!(
            &empty[offset + 11..offset + 18],
            &[marker, start, 0, 0, 0, width, decimals]
        );
    }

    replay(
        &mut session,
        concat!(
            "TEXT:APPEND\nENTER\nTEXT:ZULU\nDOWN\nTEXT:2.345\nENTER\n",
            "TEXT:Y\nTAB\nTEXT:20240229\nCTRL+W\n",
            "TEXT:APPEND\nENTER\nTEXT:ALPHA\nTAB\nTEXT:-1\nTAB\nTEXT:N\nCTRL+W\n",
            "TEXT:APPEND\nENTER\nTEXT:ESCAPED\nESC\n",
            "TEXT:EDIT 1\nENTER\nTEXT:OMEGA\nPGDN\nTEXT:BRAVO\nPGUP\nCTRL+W",
        ),
    );
    let appended = dir.bytes("stock.dbf");
    let table = Table::parse(&appended).unwrap();
    assert_eq!(table.record_count(), 2);
    assert_eq!(
        values(&table, 1),
        [
            b"OMEGA   ".to_vec(),
            b"    2.35".to_vec(),
            b"T".to_vec(),
            b"20240229".to_vec()
        ]
    );
    assert_eq!(values(&table, 2)[0], b"BRAVO   ");

    commands(
        &mut session,
        &["APPEND BLANK", "REPLACE NAME WITH 'FOR'", "GO TOP"],
    );
    let browsed = replay(
        &mut session,
        "TEXT:BROWSE\nENTER\nCTRL+T\nDOWN\nRIGHT\nTEXT:10.5\nCTRL+W",
    );
    assert!(browsed.frames().iter().any(|frame| {
        let rows = lines(frame);
        rows[0].contains("BROWSE")
            && rows
                .iter()
                .any(|line| line.contains("1*") && line.contains("OMEGA"))
    }));
    let marked = dir.bytes("stock.dbf");
    let table = Table::parse(&marked).unwrap();
    assert!(table.record(1).unwrap().deleted());
    assert_eq!(marked[161], b'*');
    assert_eq!(values(&table, 2)[1], b"   10.50");
    assert_eq!(
        values(&table, 3)[1..],
        [b"        ".to_vec(), b" ".to_vec(), b"        ".to_vec()]
    );

    replay(
        &mut session,
        "TEXT:BROWSE\nENTER\nCTRL+T\nLEFT\nTEXT:DISCARD\nESC",
    );
    assert_eq!(dir.bytes("stock.dbf"), marked);
    commands(&mut session, &["RECALL RECORD 1"]);
    assert_eq!(dir.bytes("stock.dbf")[161], b' ');
    commands(
        &mut session,
        &["DELETE ALL", "RECALL FOR NAME <> 'BRAVO'", "PACK"],
    );
    let packed = dir.bytes("stock.dbf");
    let table = Table::parse(&packed).unwrap();
    assert_eq!(table.record_count(), 2);
    assert_eq!(values(&table, 2)[0], b"FOR     ");
    assert!(table.records().all(|record| !record.deleted()));
    assert_eq!(packed.last(), Some(&0x1A));

    commands(&mut session, &["INDEX ON UPPER(NAME) TO byname"]);
    assert_order(&mut session, &["FOR", "OMEGA"]);
    let found = commands(
        &mut session,
        &["CLEAR", "SEEK 'OME'", "? FOUND()", "? RECNO()"],
    );
    let output = lines(found.last_frame().unwrap());
    assert_eq!(&output[2..6], &[". ? FOUND()", ".T.", ". ? RECNO()", "1"]);
    let miss = commands(
        &mut session,
        &["CLEAR", "SEEK 'missing'", "? FOUND()", "? EOF()"],
    );
    let output = lines(miss.last_frame().unwrap());
    assert_eq!(&output[2..6], &[". ? FOUND()", ".F.", ". ? EOF()", ".T."]);

    let program = [
        "GO TOP",
        "DO WHILE .NOT. EOF()",
        "IF NAME = 'FOR'",
        "REPLACE PRICE WITH 4.75",
        "ELSE",
        "REPLACE ACTIVE WITH .F.",
        "ENDIF",
        "SKIP",
        "ENDDO",
        "SEEK 'FOR'",
        "IF FOUND()",
        "REPLACE NAME WITH 'Z-FOR'",
        "ELSE",
        "REPLACE NAME WITH 'ERROR'",
        "ENDIF",
    ];
    let mut script = String::from("TEXT:MODIFY COMMAND update\nENTER\n");
    script.extend(program.iter().map(|line| format!("TEXT:{line}\nENTER\n")));
    script.push_str(
        "TEXT:EXTRAX\nLEFT\nBACKSPACE\nRIGHT\nHOME\nDELETE\nDELETE\nDELETE\nDELETE\nDELETE\nCTRL+W",
    );
    replay(&mut session, &script);
    let mut expected_program = program.join("\r\n");
    expected_program.push_str("\r\n");
    assert_eq!(dir.bytes("update.prg"), expected_program.as_bytes());
    replay(
        &mut session,
        "TEXT:MODIFY COMMAND update.prg\nENTER\nTEXT:DISCARD\nESC",
    );
    assert_eq!(dir.bytes("update.prg"), expected_program.as_bytes());

    commands(&mut session, &["DO update"]);
    assert_order(&mut session, &["OMEGA", "Z-FOR"]);
    let final_screen = commands(&mut session, &["QUIT"]);
    assert!(!final_screen.last_frame().unwrap().cursor().2);

    let mut reopened = Session::new(dir.0.clone());
    commands(&mut reopened, &["USE STOCK INDEX BYNAME.NDX"]);
    assert_order(&mut reopened, &["OMEGA", "Z-FOR"]);
    let updated = dir.bytes("stock.dbf");
    let table = Table::parse(&updated).unwrap();
    assert_eq!(
        values(&table, 1),
        [
            b"OMEGA   ".to_vec(),
            b"    2.35".to_vec(),
            b"F".to_vec(),
            b"20240229".to_vec()
        ]
    );
    assert_eq!(values(&table, 2)[1], b"    4.75");

    let index = dir.bytes("byname.ndx");
    assert_eq!(index.len(), 1024);
    assert_eq!(&index[0..8], &[1, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!(&index[12..24], &[8, 0, 31, 0, 0, 0, 16, 0, 0, 0, 0, 0]);
    assert_eq!(&index[24..36], b"UPPER(NAME)\0");
    assert_eq!(&index[516..532], b"\0\0\0\0\x01\0\0\0OMEGA   ");
    assert_eq!(&index[532..548], b"\0\0\0\0\x02\0\0\0Z-FOR   ");
}

#[test]
fn updates_indexed_order_and_record_numbers_through_append_edit_and_pack() {
    let dir = Workspace::new();
    let mut session = Session::new(dir.0.clone());
    replay(
        &mut session,
        "TEXT:CREATE stock\nENTER\nTEXT:NAME\nENTER\nTEXT:C\nENTER\nTEXT:8\nCTRL+W",
    );
    commands(
        &mut session,
        &[
            "INDEX ON NAME TO byname",
            "APPEND BLANK",
            "REPLACE NAME WITH 'ZULU'",
            "APPEND BLANK",
            "REPLACE NAME WITH 'BETA'",
        ],
    );
    replay(
        &mut session,
        "TEXT:APPEND\nENTER\nTEXT:ALPHA\nCTRL+W\nTEXT:EDIT 1\nENTER\nTEXT:AARDVARK\nCTRL+W",
    );

    let display = commands(&mut session, &["GO TOP", "CLEAR", "DISPLAY NEXT 2 OFF"]);
    let output = lines(display.last_frame().unwrap());
    assert_eq!(&output[2..4], &["  AARDVARK", "  ALPHA"]);
    assert_eq!(replies(&mut session, "? RECNO()")[1], "3");
    commands(&mut session, &["GO BOTTOM", "SKIP -1"]);
    assert_eq!(replies(&mut session, "? RECNO()")[1], "3");
    let browse = commands(&mut session, &["BROWSE"]);
    let output = lines(browse.last_frame().unwrap());
    assert!(
        output[3]
            .trim_matches('│')
            .split_ascii_whitespace()
            .eq(["1", "AARDVARK"])
    );
    assert!(
        output[4]
            .trim_matches('│')
            .split_ascii_whitespace()
            .eq(["3", "ALPHA"])
    );
    assert!(
        output[5]
            .trim_matches('│')
            .split_ascii_whitespace()
            .eq(["2", "BETA"])
    );
    replay(&mut session, "PGDN\nPGUP\nESC");
    assert_eq!(replies(&mut session, "? RECNO()")[1], "1");

    commands(
        &mut session,
        &[
            "DELETE FOR NAME = 'AARDVARK'",
            "SET DELETED ON",
            "SEEK 'AARD'",
        ],
    );
    assert_eq!(replies(&mut session, "? FOUND()")[1], ".F.");
    commands(&mut session, &["PACK", "SEEK 'ALPHA'"]);
    assert_eq!(replies(&mut session, "? RECNO()")[1], "2");
    commands(&mut session, &["SET INDEX TO"]);
    assert_order(&mut session, &["BETA", "ALPHA"]);
    commands(&mut session, &["SET INDEX TO BYNAME"]);
    assert_order(&mut session, &["ALPHA", "BETA"]);
}

#[test]
fn invalid_values_and_stale_files_leave_dbf_and_index_bytes_intact() {
    let dir = Workspace::new();
    let mut session = Session::new(dir.0.clone());
    replay(
        &mut session,
        concat!(
            "TEXT:CREATE stock\nENTER\nTEXT:NAME\nENTER\nTEXT:C\nENTER\nTEXT:3\nCTRL+W\n",
            "TEXT:APPEND\nENTER\nTEXT:ONE\nCTRL+W\nTEXT:INDEX ON NAME TO names\nENTER",
        ),
    );
    let before = dir.bytes("stock.dbf");
    let ndx = dir.bytes("names.ndx");
    let output = replies(&mut session, "REPLACE NAME WITH 'LONG' FOR .T.");
    assert_eq!(output[1], "Value does not fit field width");
    let output = replies(&mut session, "REPLACE NAME WITH 10");
    assert_eq!(output[1], "Data type mismatch");
    assert_eq!(dir.bytes("stock.dbf"), before);
    assert_eq!(dir.bytes("names.ndx"), ndx);

    let mut second = Session::new(dir.0.clone());
    commands(
        &mut second,
        &["USE stock INDEX names", "REPLACE NAME WITH 'TWO'"],
    );
    let updated_table = dir.bytes("stock.dbf");
    let updated_index = dir.bytes("names.ndx");
    assert_ne!(updated_table, before);
    let output = replies(&mut session, "APPEND BLANK");
    assert_eq!(output[1], "File changed since it was opened");
    assert_eq!(dir.bytes("stock.dbf"), updated_table);
    assert_eq!(dir.bytes("names.ndx"), updated_index);

    fs::remove_file(dir.path("names.ndx")).unwrap();
    let output = replies(&mut second, "APPEND BLANK");
    assert!(output[1].starts_with("Cannot update NDX:"), "{output:?}");
    assert_eq!(dir.bytes("stock.dbf"), updated_table);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn prg_uses_nested_control_flow_and_resumes_after_modal_input() {
    let dir = Workspace::new();
    fs::write(dir.path("inner.prg"), b"APPEND\r\n? UPPER(NAME)\r\n\x1A").unwrap();
    fs::write(
        dir.path("outer.prg"),
        b"IF .F.\n? 'skipped'\nELSE\nIF .T.\nDO inner\nENDIF\nENDIF\n? RECNO()",
    )
    .unwrap();
    fs::write(dir.path("bad.prg"), b"APPEND BLANK\nELSE").unwrap();
    let mut session = Session::new(dir.0.clone());
    replay(
        &mut session,
        "TEXT:CREATE stock\nENTER\nTEXT:NAME\nENTER\nTEXT:C\nENTER\nTEXT:8\nCTRL+W",
    );
    let live = commands(&mut session, &["DO outer"]);
    assert!(lines(live.last_frame().unwrap())[0].contains("APPEND"));
    let saved = replay(&mut session, "TEXT:Café\nCTRL+W");
    let output = lines(saved.last_frame().unwrap());
    assert!(output.windows(2).any(|window| window == ["CAFÉ", "1"]));
    assert!(!output.iter().any(|line| line.contains("skipped")));
    assert!(replies(&mut session, "DO bad")[1].contains("bad.prg:2: ELSE without matching IF"));
    let bytes = dir.bytes("stock.dbf");
    let table = Table::parse(&bytes).unwrap();
    assert_eq!(table.record_count(), 1);
    assert_eq!(values(&table, 1)[0], b"Caf\x82    ");
}

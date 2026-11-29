use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use heritage_dbase::session::{Profile, Session};
use heritage_dos_console::{COLS, HeadlessBackend, ROWS, ScreenBuffer, parse_scripted_keys};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&base).unwrap();
        loop {
            let path = base.join(format!(
                "stage3e-{}-{}",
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

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), bytes).unwrap();
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn dbf(fields: &[(&str, u8, u8, u8)], rows: &[&[u8]]) -> Vec<u8> {
    let header = 32 + 32 * fields.len() + 1;
    let width = 1 + fields
        .iter()
        .map(|(_, _, width, _)| usize::from(*width))
        .sum::<usize>();
    let mut bytes = vec![0; header];
    bytes[0..4].copy_from_slice(&[3, 85, 1, 2]);
    bytes[4..8].copy_from_slice(&(rows.len() as u32).to_le_bytes());
    bytes[8..10].copy_from_slice(&(header as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&(width as u16).to_le_bytes());
    let mut address = 1u32;
    for (descriptor, &(name, kind, width, decimals)) in bytes[32..header - 1]
        .as_chunks_mut::<32>()
        .0
        .iter_mut()
        .zip(fields)
    {
        descriptor[..name.len()].copy_from_slice(name.as_bytes());
        descriptor[11] = kind;
        descriptor[12..16].copy_from_slice(&address.to_le_bytes());
        descriptor[16..18].copy_from_slice(&[width, decimals]);
        address += u32::from(width);
    }
    bytes[header - 1] = b'\r';
    for row in rows {
        assert_eq!(row.len(), width);
        bytes.extend_from_slice(row);
    }
    bytes.push(0x1a);
    bytes
}

fn replay(session: &mut Session, script: &str) -> ScreenBuffer {
    let mut backend = HeadlessBackend::with_keys(parse_scripted_keys(script).unwrap());
    session.run(&mut backend).unwrap();
    backend.last_frame().unwrap().clone()
}

fn commands(session: &mut Session, lines: &[&str]) -> ScreenBuffer {
    let script: String = lines
        .iter()
        .map(|line| format!("TEXT:{line}\nENTER\n"))
        .collect();
    replay(session, &script)
}

fn assert_lines(screen: &ScreenBuffer, expected: &[&str]) {
    let lines: Vec<_> = screen
        .render_text_lines()
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect();
    assert!(
        lines.windows(expected.len()).any(|lines| lines == expected),
        "{}",
        screen.render_snapshot()
    );
}

fn related_session(dir: &Workspace) -> Session {
    dir.write(
        "ORDERS.DBF",
        dbf(
            &[
                ("ORDERNO", b'N', 3, 0),
                ("CUSTID", b'N', 2, 0),
                ("AMOUNT", b'N', 6, 2),
            ],
            &[
                b" 102 1 10.25",
                b" 101 2  5.50",
                b" 103 9  2.00",
                b"*104 2 99.00",
                b" 105 1  4.25",
            ],
        ),
    );
    dir.write(
        "CUSTOMERS.DBF",
        dbf(
            &[("ID", b'N', 2, 0), ("NAME", b'C', 8, 0)],
            &[b"  2BETA    ", b"  1Caf\x82    "],
        ),
    );
    let mut session = Session::new(dir.0.clone());
    let screen = commands(
        &mut session,
        &[
            "USE CUSTOMERS",
            "INDEX ON ID TO BYID",
            "USE",
            "SELECT 1",
            "USE ORDERS",
            "SELECT 2",
            "USE CUSTOMERS INDEX BYID",
            "SELECT 1",
            "SET RELATION TO CUSTID INTO CUSTOMERS",
        ],
    );
    assert_lines(&screen, &[". SET RELATION TO CUSTID INTO CUSTOMERS", "."]);
    session
}

#[test]
fn indexed_relations_follow_navigation_and_resolve_each_scan_record() {
    let dir = Workspace::new();
    let mut session = related_session(&dir);
    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "DISPLAY STATUS",
            "? TRIM(CUSTOMERS->NAME)",
            "SET DELETED ON",
            "LIST ORDERNO, CUSTOMERS->NAME",
        ],
    );
    assert_lines(&screen, &["SET RELATION TO CUSTID INTO CUSTOMERS"]);
    assert_lines(&screen, &["Café"]);
    assert_lines(
        &screen,
        &[
            "Record#  ORDERNO CUSTOMERS->NAME",
            "      1  102     Café",
            "      2  101     BETA",
            "      3  103",
            "      5  105     Café",
            ".",
        ],
    );
    let screen = commands(
        &mut session,
        &[
            "CLEAR", "SELECT 2", "? EOF()", "SELECT 1", "GO 3", "SELECT 2", "? EOF()",
        ],
    );
    assert_lines(&screen, &[". ? EOF()", ".T.", ". SELECT 1"]);
    assert_lines(&screen, &[". ? EOF()", ".T.", "."]);

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "SELECT 1",
            "INDEX ON ORDERNO TO BYORDER",
            "GO TOP",
            "DISPLAY ORDERNO, CUSTOMERS->NAME",
            "SKIP",
            "? TRIM(CUSTOMERS->NAME)",
            "GO BOTTOM",
            "? TRIM(CUSTOMERS->NAME)",
            "SEEK 101",
            "? TRIM(CUSTOMERS->NAME)",
        ],
    );
    assert_lines(&screen, &["      2  101     BETA"]);
    assert_lines(
        &screen,
        &[". ? TRIM(CUSTOMERS->NAME)", "Café", ". GO BOTTOM"],
    );
    assert_lines(
        &screen,
        &[". ? TRIM(CUSTOMERS->NAME)", "Café", ". SEEK 101"],
    );
    assert_lines(&screen, &["Record: 2", ". ? TRIM(CUSTOMERS->NAME)", "BETA"]);

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "LOCATE FOR CUSTOMERS->NAME = 'Café'",
            "? ORDERNO",
            "CONTINUE",
            "? ORDERNO",
            "CONTINUE",
            "SELECT 2",
            "? EOF()",
        ],
    );
    assert_lines(&screen, &["Record: 1", ". ? ORDERNO", "102"]);
    assert_lines(&screen, &["Record: 5", ". ? ORDERNO", "105"]);
    assert_lines(
        &screen,
        &["No record found", ". SELECT 2", ". ? EOF()", ".T."],
    );
}

#[test]
fn unindexed_relations_follow_physical_records_chain_and_clear() {
    let dir = Workspace::new();
    let mut session = related_session(&dir);
    dir.write(
        "LABELS.DBF",
        dbf(&[("LABEL", b'C', 4, 0)], &[b" ONE ", b" TWO "]),
    );
    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "SELECT 2",
            "SET INDEX TO",
            "SELECT 3",
            "USE LABELS",
            "SELECT 2",
            "SET RELATION TO ID INTO LABELS",
            "SET RELATION TO ID INTO ORDERS",
            "SELECT 1",
            "GO TOP",
            "? CUSTOMERS->NAME",
            "? LABELS->LABEL",
            "DISPLAY RECORD 2 ORDERNO, CUSTOMERS->NAME, LABELS->LABEL",
            "GO 3",
            "SELECT 3",
            "? EOF()",
        ],
    );
    assert_lines(&screen, &["Circular work area relation"]);
    assert_lines(
        &screen,
        &[". ? CUSTOMERS->NAME", "BETA", ". ? LABELS->LABEL", "TWO"],
    );
    assert_lines(&screen, &["      2  101     Café            ONE"]);
    assert_lines(&screen, &[". ? EOF()", ".T.", "."]);

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "SELECT 1",
            "GO 1",
            "SET RELATION TO",
            "GO 2",
            "? CUSTOMERS->NAME",
            "SET RELATION TO CUSTID INTO CUSTOMERS",
            "SELECT 2",
            "USE",
            "SELECT 1",
            "DISPLAY STATUS",
        ],
    );
    assert_lines(&screen, &[". ? CUSTOMERS->NAME", "BETA"]);
    assert_lines(
        &screen,
        &["RECNO(): 2  BOF(): .F.  EOF(): .F.", "SET DELETED: OFF"],
    );
}

#[test]
fn report_editor_round_trips_related_columns_and_writes_exact_totals() {
    let dir = Workspace::new();
    let mut session = related_session(&dir);
    let screen = replay(&mut session, "TEXT:CREATE REPORT SALES\nENTER");
    let rows = screen.render_text_lines();
    assert_eq!(rows.len(), ROWS);
    assert!(rows.iter().all(|row| row.chars().count() == COLS));
    assert!(rows[0].contains("Create Report  SALES.frm"));
    assert!(rows[5].contains("Column expression"));

    replay(
        &mut session,
        concat!(
            "TEXT:Sales by customer\nTAB\nTEXT:Order\nTAB\nTEXT:ORDERNO\nTAB\nTEXT:5\nTAB\nTAB\n",
            "TEXT:Customer\nTAB\nTEXT:CUSTOMERS->NAME\nTAB\nTEXT:8\nTAB\nTAB\n",
            "TEXT:Amount\nTAB\nTEXT:AMOUNT\nTAB\nTEXT:7\nTAB\nTEXT:Y\nCTRL+W",
        ),
    );
    let original = dir.read("SALES.frm");
    assert_eq!(original, b"HERITAGE REPORT 1\r\nSales by customer\r\nOrder\tORDERNO\t5\tN\r\nCustomer\tCUSTOMERS->NAME\t8\tN\r\nAmount\tAMOUNT\t7\tY\r\n");
    let screen = replay(
        &mut session,
        "TEXT:MODIFY REPORT sales\nENTER\nTEXT: draft\nESC",
    );
    assert_lines(&screen, &[". MODIFY REPORT sales", "."]);
    assert_eq!(dir.read("SALES.frm"), original);
    replay(
        &mut session,
        "TEXT:MODIFY REPORT sales\nENTER\nTEXT: detail\nCTRL+W",
    );
    assert!(
        dir.read("SALES.frm")
            .starts_with(b"HERITAGE REPORT 1\r\nSales by customer detail\r\n")
    );
    replay(&mut session, "TEXT:CREATE REPORT CANCELLED\nENTER\nESC");
    assert!(!dir.0.join("CANCELLED.frm").exists());

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "INDEX ON ORDERNO TO BYORDER",
            "SET DELETED ON",
            "REPORT FORM SALES TO FILE SALES.TXT",
            "SELECT 2",
            "? EOF()",
        ],
    );
    assert_lines(&screen, &["Report written to SALES.TXT"]);
    assert_lines(&screen, &[". ? EOF()", ".T.", "."]);
    assert_eq!(dir.read("SALES.TXT"), b"Page 1\r\nSales by customer detail\r\n\r\nOrder  Customer  Amount\r\n-----  --------  -------\r\n  101  BETA         5.50\r\n  102  Caf\x82        10.25\r\n  103               2.00\r\n  105  Caf\x82         4.25\r\nTotals\r\n                   22.00\r\n\x0c");

    let screen = commands(
        &mut session,
        &[
            "CLEAR",
            "SELECT 1",
            "REPORT FORM SALES HEADING 'Filtered FOR PLAIN' FOR (AMOUNT >= 4) .AND. CUSTOMERS->NAME = 'Café' NOEJECT TO FILE SALES.TXT",
        ],
    );
    assert_lines(&screen, &["Report written to SALES.TXT"]);
    let filtered = dir.read("SALES.TXT");
    assert_eq!(filtered, b"Page 1\r\nFiltered FOR PLAIN\r\n\r\nOrder  Customer  Amount\r\n-----  --------  -------\r\n  102  Caf\x82        10.25\r\n  105  Caf\x82         4.25\r\nTotals\r\n                   14.50\r\n");
    let screen = commands(
        &mut session,
        &["REPORT FORM SALES FOR 1 / 0 > 0 TO FILE SALES.TXT"],
    );
    assert_lines(&screen, &["Division by zero"]);
    assert_eq!(dir.read("SALES.TXT"), filtered);
}

#[test]
fn report_pages_pause_on_screen_and_repeat_file_headers() {
    let dir = Workspace::new();
    let rows: Vec<_> = (1..=24).map(|number| format!(" {number:>2}")).collect();
    let bytes: Vec<_> = rows.iter().map(|row| row.as_bytes()).collect();
    dir.write("ROWS.DBF", dbf(&[("N", b'N', 2, 0)], &bytes));
    dir.write(
        "NUMBERS.FRM",
        b"HERITAGE REPORT 1\r\nNumbers\r\nNumber\tN\t6\tY\r\n",
    );
    let mut session = Session::new(dir.0.clone());
    let first = commands(&mut session, &["USE ROWS", "REPORT FORM NUMBERS"]);
    assert_eq!(first.render_text_lines()[0].trim_end(), "Page 1");
    assert_eq!(first.render_text_lines()[23].trim_end(), "    19");
    assert!(first.render_text_lines()[24].contains("Next page"));
    assert!(!first.cursor().2);
    let second = replay(&mut session, "PGDN");
    assert_lines(
        &second,
        &[
            "Page 2", "Numbers", "", "Number", "------", "    20", "    21", "    22", "    23",
            "    24", "Totals", "   300",
        ],
    );
    assert!(second.render_text_lines()[24].contains("Return"));
    let prompt = replay(&mut session, "ENTER");
    assert_lines(&prompt, &[". REPORT FORM NUMBERS", "."]);
    assert!(prompt.cursor().2);

    commands(
        &mut session,
        &[
            "REPORT FORM NUMBERS NOEJECT TO FILE PAGES.TXT",
            "REPORT FORM NUMBERS PLAIN TO FILE PLAIN.TXT",
        ],
    );
    let pages = dir.read("PAGES.TXT");
    assert_eq!(pages.iter().filter(|&&byte| byte == 0x0c).count(), 1);
    assert!(
        pages
            .windows(20)
            .any(|part| part == b"\x0cPage 2\r\nNumbers\r\n\r\n")
    );
    assert!(pages.ends_with(b"Totals\r\n   300\r\n"));
    let plain = dir.read("PLAIN.TXT");
    assert_eq!(
        plain,
        format!(
            "Number\r\n------\r\n{}Totals\r\n   300\r\n",
            (1..=24)
                .map(|number| format!("{number:>6}\r\n"))
                .collect::<String>()
        )
        .as_bytes()
    );
}

#[test]
fn assist_dispatches_both_report_actions_and_dbase2_keeps_its_command_set() {
    let dir = Workspace::new();
    let mut session = related_session(&dir);
    let create = replay(&mut session, "F2\nRIGHT\nDOWN");
    assert!(create.render_snapshot().contains("Report"));
    replay(
        &mut session,
        "ENTER\nTEXT:ORDERS\nENTER\nTEXT:Orders\nTAB\nTEXT:Order\nTAB\nTEXT:ORDERNO\nTAB\nTEXT:5\nCTRL+W",
    );
    let retrieve = replay(&mut session, "RIGHT\nRIGHT\nRIGHT\nUP");
    assert!(retrieve.render_snapshot().contains("Report"));
    let report = replay(&mut session, "ENTER\nTEXT:ORDERS\nENTER");
    assert_lines(
        &report,
        &["Page 1", "Orders", "", "Order", "-----", "  102"],
    );
    let assist = replay(&mut session, "ESC");
    assert!(assist.render_text_lines()[0].contains("Retrieve"));
    assert!(replay(&mut session, "ESC").cursor().2);

    let mut dbase2 = Session::with_profile(dir.0.clone(), Profile::Dbase2);
    let screen = commands(
        &mut dbase2,
        &[
            "SET RELATION TO",
            "CREATE REPORT OTHER",
            "MODIFY REPORT ORDERS",
            "REPORT FORM ORDERS",
            "ASSIST",
        ],
    );
    assert_eq!(
        screen
            .render_snapshot()
            .matches("Command unavailable in the dBASE II profile")
            .count(),
        5
    );
    assert!(!dir.0.join("OTHER.frm").exists());
}

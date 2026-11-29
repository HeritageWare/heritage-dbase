use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use heritage_dbase::dbf::dbase3::Table;
use heritage_dbase::session::{Profile, Session};
use heritage_dos_console::{HeadlessBackend, ScreenBuffer, parse_scripted_keys};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&base).unwrap();
        loop {
            let path = base.join(format!(
                "stage4e-{}-{}",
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

    fn session(&self) -> Session {
        Session::new(self.0.clone())
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const FIELDS: &[(&str, u8, u8, u8)] = &[
    ("NAME", b'C', 8, 0),
    ("QTY", b'N', 3, 0),
    ("PRICE", b'N', 6, 2),
    ("ACTIVE", b'L', 1, 0),
    ("STAMP", b'D', 8, 0),
];
const ROWS: &[&[u8]] = &[
    b" Zebra     2  1.50T19850228",
    b"*Banana    4 10.00F19850303",
    b" Caf\x82,     9  2.50T20000229",
    b" Apple     2  4.00F        ",
    b" Pear      7  3.00T19991231",
];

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

fn fixture() -> (Workspace, Session) {
    let dir = Workspace::new();
    dir.write("stock.dbf", dbf(FIELDS, ROWS));
    let mut session = dir.session();
    run(&mut session, &["USE STOCK"]);
    (dir, session)
}

fn replay(session: &mut Session, script: &str) -> ScreenBuffer {
    let keys = parse_scripted_keys(script).unwrap();
    let mut backend = HeadlessBackend::with_keys(keys);
    session.run(&mut backend).unwrap();
    backend.last_frame().unwrap().clone()
}

fn run(session: &mut Session, lines: &[&str]) -> Vec<String> {
    let script = lines
        .iter()
        .map(|line| format!("TEXT:{line}\nENTER\n"))
        .collect::<String>();
    replay(session, &script)
        .render_text_lines()
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

fn expect(session: &mut Session, command: &str, output: &str) {
    let lines = run(session, &["CLEAR", command]);
    let prompt = lines.iter().rposition(|line| line == ".").unwrap();
    assert_eq!(lines[prompt - 1], output, "{command}\n{lines:#?}");
}

fn expressions(session: &mut Session, pairs: &[(&str, &str)]) {
    for (source, result) in pairs {
        expect(session, &format!("? {source}"), result);
    }
}

#[test]
fn string_functions_measure_and_slice_dos_characters() {
    let dir = Workspace::new();
    expressions(
        &mut dir.session(),
        &[
            ("SUBSTR('Café', 2, 2)", "af"),
            ("SUBSTR('Café', 4)", "é"),
            ("LEN(SUBSTR('abc', 9))", "0"),
            ("AT('é', 'Café été', 2)", "6"),
            ("AT('z', 'abc')", "0"),
            ("LEFT('Café', 3) + RIGHT('Café', 1)", "Café"),
            ("'[' + STR(1.255, 7, 2) + ']'", "[   1.26]"),
            ("'[' + STR(12) + ']'", "[        12]"),
            ("STR(99, 1)", "*"),
            ("VAL('  -12.75widgets') + VAL('words')", "-12.75"),
            ("'[' + LTRIM('  x ') + RTRIM('  y ') + ']'", "[x   y]"),
            ("TRIM('  x  ')", "  x"),
            ("UPPER('café') + LOWER('É')", "CAFÉé"),
            ("LEN('é ')", "2"),
            ("ASC('é')", "130"),
            ("ASC(CHR(13))", "13"),
            ("CHR(130)", "é"),
            ("'[' + SPACE(3) + ']'", "[   ]"),
            ("REPLICATE('éA', 3)", "éAéAéA"),
            ("STUFF('Café', 2, 2, 'o')", "Coé"),
            ("STUFF('abc', 4, 0, 'd')", "abcd"),
            ("TRANSFORM('5550123', '@R 999-9999')", "555-0123"),
            ("TRANSFORM('abc', '@!')", "ABC"),
            ("TRANSFORM('é', '!')", "É"),
            ("TRANSFORM(1234.567, '9,999.99')", "1,234.57"),
            ("TRANSFORM(.T., 'Y')", "Y"),
            ("LEFT('x', -1)", "Argument out of range"),
            ("SPACE(67108865)", "Text expression exceeds 64 MiB"),
            ("SUBSTR('abc')", "Syntax error"),
        ],
    );
}

#[test]
fn math_functions_handle_sign_precision_and_domain_errors() {
    let dir = Workspace::new();
    expressions(
        &mut dir.session(),
        &[
            ("ABS(-4.5) + INT(-2.9)", "2.5"),
            ("ROUND(-2.675, 2)", "-2.68"),
            ("ROUND(156, -1)", "160"),
            ("MAX(4, 7) + MIN(4, 7)", "11"),
            ("SQRT(81)", "9"),
            ("MOD(-10, 3)", "2"),
            ("MOD(10, -3)", "-2"),
            ("MOD(-10, 5)", "0"),
            ("ROUND(EXP(1), 6)", "2.718282"),
            ("LOG(EXP(2))", "2"),
            ("SQRT(-1)", "Numeric value out of range"),
            ("LOG(0)", "Numeric value out of range"),
            ("EXP(1000)", "Numeric value out of range"),
            ("MOD(1, 0)", "Division by zero"),
            ("MAX(1, '2')", "Data type mismatch"),
        ],
    );
}

#[test]
fn dates_round_trip_between_expressions_and_dbf_fields() {
    let (dir, mut session) = fixture();
    expressions(
        &mut session,
        &[
            ("TYPE('STAMP') + TYPE('DATE()')", "DD"),
            ("DTOC(STAMP)", "02/28/85"),
            ("YEAR(CTOD('02/29/2000'))", "2000"),
            ("MONTH(CTOD('2/29/00'))", "0"),
            ("DAY(CTOD('2/29/2000'))", "29"),
            ("DOW(CTOD('2/29/2000'))", "3"),
            ("CDOW(CTOD('2/29/2000'))", "Tuesday"),
            ("CMONTH(CTOD('2/29/2000'))", "February"),
            ("'[' + DTOC(CTOD('02/29/1900')) + ']'", "[  /  /  ]"),
            ("DOW(CTOD(''))", "0"),
            ("DTOC(MAX(CTOD('1/1/89'), STAMP))", "01/01/89"),
            ("YEAR(DATE()) >= 1980 .AND. MONTH(DATE()) >= 1", ".T."),
            ("CTOD(DTOC(STAMP)) = STAMP", ".T."),
        ],
    );
    run(&mut session, &["REPLACE STAMP WITH CTOD('07/15/2024')"]);
    let bytes = dir.read("stock.dbf");
    let dbf = Table::parse(&bytes).unwrap();
    assert_eq!(
        dbf.record(1).unwrap().values().last(),
        Some(&b"20240715"[..])
    );
}

#[test]
fn logical_table_and_file_functions_use_the_selected_context() {
    let (dir, mut session) = fixture();
    dir.write("present.txt", b"");
    expressions(
        &mut session,
        &[
            ("IIF(.T., 'yes', 1/0)", "yes"),
            ("IIF(.F., MISSING, 'no')", "no"),
            ("IIF(.F., 1/0, IIF(.T., 4, 0))", "4"),
            ("TYPE('NAME') + TYPE('QTY + PRICE') + TYPE('ACTIVE')", "CNL"),
            ("TYPE('missing')", "U"),
            ("FILE('PRESENT.TXT') .AND. .NOT. FILE('absent')", ".T."),
            (
                "ISALPHA('é2') .AND. ISLOWER('é') .AND. ISUPPER('Éa')",
                ".T.",
            ),
            ("ISALPHA('  X') .OR. ISLOWER('') .OR. ISUPPER('xZ')", ".F."),
            ("ALIAS() + ' ' + DBF()", "STOCK stock.dbf"),
            ("RECNO() * RECCOUNT()", "5"),
            ("FOUND() .OR. BOF() .OR. EOF() .OR. DELETED()", ".F."),
        ],
    );
    run(&mut session, &["GO 2"]);
    expressions(&mut session, &[("DELETED()", ".T.")]);
    run(&mut session, &["LOCATE FOR QTY = 9"]);
    expressions(&mut session, &[("FOUND() .AND. RECNO() = 3", ".T.")]);
    run(&mut session, &["GO BOTTOM", "SKIP"]);
    expressions(&mut session, &[("EOF() .AND. TYPE('QTY') = 'N'", ".T.")]);
    run(&mut session, &["USE"]);
    expressions(
        &mut session,
        &[
            ("LEN(ALIAS() + DBF())", "0"),
            ("RECNO()", "No database in use"),
        ],
    );
}

#[test]
fn filters_apply_to_navigation_listing_count_locate_and_reports() {
    let (dir, mut session) = fixture();
    dir.write(
        "stock.frm",
        b"HERITAGE REPORT 1\r\n\r\nName\tNAME\t8\tN\r\n",
    );
    run(
        &mut session,
        &["SET DELETED ON", "SET FILTER TO QTY > 2", "GO TOP"],
    );
    expressions(&mut session, &[("RECNO()", "3")]);
    run(&mut session, &["SKIP"]);
    expressions(&mut session, &[("RECNO()", "5")]);
    run(&mut session, &["SKIP -2"]);
    expressions(&mut session, &[("BOF() .AND. RECNO() = 3", ".T.")]);
    run(&mut session, &["GO BOTTOM", "SKIP 2"]);
    expressions(&mut session, &[("EOF()", ".T.")]);
    run(&mut session, &["SKIP -1"]);
    expressions(&mut session, &[("RECNO()", "5")]);
    expect(&mut session, "COUNT", "2 records");
    expect(&mut session, "COUNT FOR PRICE < 3", "1 records");
    expect(&mut session, "LOCATE FOR .T.", "Record: 3");
    expect(&mut session, "CONTINUE", "Record: 5");
    expect(&mut session, "CONTINUE", "No record found");
    let lines = run(&mut session, &["CLEAR", "SET HEADING OFF", "LIST NAME"]);
    assert!(lines[2].contains("Café,"));
    assert!(lines[3].contains("Pear"));
    assert_eq!(lines[4], ".");
    let lines = run(&mut session, &["CLEAR", "DISPLAY RECORD 1 NAME"]);
    assert_eq!(lines[1], ".");
    run(
        &mut session,
        &["REPORT FORM STOCK FOR PRICE < 3 PLAIN TO FILE RESULTS"],
    );
    assert_eq!(dir.read("RESULTS.txt"), b"Name\r\n--------\r\nCaf\x82,\r\n");
    run(&mut session, &["SET FILTER TO .F.", "GO TOP"]);
    expressions(&mut session, &[("EOF() .AND. BOF()", ".T.")]);
    run(&mut session, &["SET FILTER TO", "GO TOP"]);
    expressions(&mut session, &[("RECNO()", "1")]);
}

#[test]
fn filters_are_per_area_and_see_related_rows_in_index_order() {
    let (dir, mut session) = fixture();
    dir.write(
        "child.dbf",
        dbf(
            &[("KEY", b'N', 3, 0), ("OK", b'L', 1, 0)],
            &[b"   2F", b"   7T", b"   9T"],
        ),
    );
    run(
        &mut session,
        &[
            "SELECT 2",
            "USE CHILD",
            "INDEX ON KEY TO CHKEY",
            "SELECT 1",
            "INDEX ON QTY TO BYQTY",
            "SET RELATION TO QTY INTO CHILD",
            "SET FILTER TO CHILD->OK",
            "GO TOP",
        ],
    );
    expressions(&mut session, &[("RECNO()", "5"), ("CHILD->KEY", "7")]);
    expect(&mut session, "LOCATE FOR PRICE < 3", "Record: 3");
    run(&mut session, &["GO BOTTOM"]);
    expressions(&mut session, &[("RECNO()", "3"), ("CHILD->KEY", "9")]);
    run(&mut session, &["SELECT 2"]);
    expect(&mut session, "COUNT", "3 records");
    run(&mut session, &["SELECT 1"]);
    expect(&mut session, "COUNT", "2 records");
    run(&mut session, &["USE STOCK"]);
    expect(&mut session, "COUNT", "5 records");
}

#[test]
fn aggregates_handle_all_scopes_predicates_and_multiple_destinations() {
    let (_dir, mut session) = fixture();
    run(
        &mut session,
        &["SET DELETED ON", "SET FILTER TO PRICE >= 2"],
    );
    run(
        &mut session,
        &["SUM QTY, ROUND(QTY * PRICE, 2) ALL FOR ACTIVE TO ITEMS, VALUE"],
    );
    expressions(
        &mut session,
        &[("ITEMS", "16"), ("VALUE", "43.5"), ("EOF()", ".T.")],
    );
    run(
        &mut session,
        &["GO TOP", "AVERAGE QTY, PRICE NEXT 2 TO N, P"],
    );
    expressions(
        &mut session,
        &[("N", "5.5"), ("P", "3.25"), ("RECNO()", "4")],
    );
    run(
        &mut session,
        &["GO TOP", "SUM QTY WHILE QTY > 2 TO PARTIAL"],
    );
    expressions(&mut session, &[("PARTIAL", "9"), ("RECNO()", "4")]);
    run(
        &mut session,
        &["SUM QTY RECORD 1 TO ITEMS", "AVERAGE QTY FOR .F. TO EMPTY"],
    );
    expressions(&mut session, &[("ITEMS", "0"), ("EMPTY", "0")]);
    run(&mut session, &["SUM TO QT, PT"]);
    expressions(&mut session, &[("QT", "18"), ("PT", "9.5")]);
    expect(
        &mut session,
        "SUM QTY, PRICE TO ONE",
        "Expression and variable counts do not match",
    );
    expect(&mut session, "SUM NAME TO ITEMS", "Data type mismatch");
    expressions(&mut session, &[("ITEMS", "0")]);
    expect(&mut session, "AVERAGE PRICE RECORD 5", "PRICE: 3");
}

#[test]
fn dbf_copy_sort_and_append_preserve_schema_and_index_updates() {
    let (dir, mut session) = fixture();
    run(
        &mut session,
        &[
            "COPY TO projected FIELDS PRICE, NAME NEXT 3 FOR QTY >= 4",
            "SORT TO descending ON QTY/D FOR QTY >= 2",
            "SORT TO ascending ON NAME /A FOR ACTIVE",
        ],
    );
    let bytes = dir.read("projected.dbf");
    let copy = Table::parse(&bytes).unwrap();
    assert_eq!(
        copy.fields()
            .iter()
            .map(|field| field.name())
            .collect::<Vec<_>>(),
        ["PRICE", "NAME"]
    );
    assert_eq!(copy.record_count(), 2);
    assert!(copy.record(1).unwrap().deleted());
    assert_eq!(
        copy.record(2).unwrap().values().nth(1).unwrap(),
        b"Caf\x82,   "
    );
    let bytes = dir.read("descending.dbf");
    let sorted = Table::parse(&bytes).unwrap();
    assert_eq!(
        sorted
            .records()
            .map(|row| row.values().nth(1).unwrap().to_vec())
            .collect::<Vec<_>>(),
        [b"  9", b"  7", b"  4", b"  2", b"  2"]
    );
    assert_eq!(
        sorted.record(4).unwrap().values().next().unwrap(),
        b"Zebra   "
    );
    assert_eq!(
        sorted.record(5).unwrap().values().next().unwrap(),
        b"Apple   "
    );
    let bytes = dir.read("ascending.dbf");
    let sorted = Table::parse(&bytes).unwrap();
    assert_eq!(
        sorted
            .records()
            .map(|row| row.values().next().unwrap().to_vec())
            .collect::<Vec<_>>(),
        [b"Caf\x82,   ", b"Pear    ", b"Zebra   "]
    );

    dir.write("dest.dbf", dbf(FIELDS, &[]));
    run(&mut session, &["USE DEST", "INDEX ON PRICE TO BYPRICE"]);
    expect(
        &mut session,
        "APPEND FROM projected FOR PRICE < 3 .AND. QTY = 0",
        "1 records added",
    );
    expect(&mut session, "SEEK 2.50", "Record: 1");
    expressions(
        &mut session,
        &[("TRIM(NAME)", "Café,"), ("DELETED()", ".F.")],
    );
    run(&mut session, &["USE", "USE DEST INDEX BYPRICE"]);
    expect(&mut session, "FIND 2.50", "Record: 1");
    expressions(&mut session, &[("FOUND() .AND. RECCOUNT() = 1", ".T.")]);
    let before = dir.read("stock.dbf");
    run(&mut session, &["COPY TO stock"]);
    assert_eq!(dir.read("stock.dbf"), before);
}

#[test]
fn sdf_and_delimited_files_round_trip_and_reject_malformed_rows_atomically() {
    let (dir, mut session) = fixture();
    run(
        &mut session,
        &[
            "COPY TO 'fixed.dat' FOR ACTIVE TYPE SDF",
            "COPY TO 'quoted.csv' TYPE DELIMITED FOR QTY > 5",
            "COPY TO custom TYPE DELIMITED WITH '|' FOR QTY = 9",
            "COPY TO blanks FIELDS QTY, PRICE TYPE DELIMITED WITH BLANK",
        ],
    );
    let expected = [ROWS[0], ROWS[2], ROWS[4]]
        .iter()
        .flat_map(|row| row[1..].iter().copied().chain(*b"\r\n"))
        .collect::<Vec<_>>();
    assert_eq!(dir.read("fixed.dat"), expected);
    assert_eq!(
        dir.read("quoted.csv"),
        b"\"Caf\x82,\",9,2.50,T,20000229\r\n\"Pear\",7,3.00,T,19991231\r\n"
    );
    assert_eq!(dir.read("custom.txt"), b"|Caf\x82,|,9,2.50,T,20000229\r\n");
    assert_eq!(
        dir.read("blanks.txt"),
        b"2 1.50\r\n4 10.00\r\n9 2.50\r\n2 4.00\r\n7 3.00\r\n"
    );

    dir.write("dest.dbf", dbf(FIELDS, &[]));
    dir.write("quotes.csv", b"\"A\"\"B,C\",5,7.00,F,19850101\r\n\x1a");
    dir.write("bad.csv", b"\"good\",1,2.00,T,19850101\r\n\"broken,99\r\n");
    run(&mut session, &["USE dest"]);
    expect(
        &mut session,
        "APPEND FROM fixed.dat FOR PRICE > 2 TYPE SDF",
        "2 records added",
    );
    expect(
        &mut session,
        "APPEND FROM quotes.csv TYPE DELIMITED",
        "1 records added",
    );
    expect(
        &mut session,
        "APPEND FROM custom TYPE DELIMITED WITH '|'",
        "1 records added",
    );
    expressions(
        &mut session,
        &[("TRIM(NAME)", "Café,"), ("RECCOUNT()", "4")],
    );
    let before = dir.read("dest.dbf");
    expect(
        &mut session,
        "APPEND FROM bad.csv TYPE DELIMITED",
        "Unclosed delimited field",
    );
    assert_eq!(dir.read("dest.dbf"), before);
    run(
        &mut session,
        &["GO 3", "COPY TO doubled.csv RECORD 3 TYPE DELIMITED"],
    );
    expressions(&mut session, &[("TRIM(NAME)", "A\"B,C")]);
    assert_eq!(
        dir.read("doubled.csv"),
        b"\"A\"\"B,C\",5,7.00,F,19850101\r\n"
    );
}

#[test]
fn zap_truncates_dbf_and_dbt_and_rebuilds_the_active_ndx() {
    let dir = Workspace::new();
    let fields = [("ID", b'N', 3, 0), ("NOTE", b'M', 10, 0)];
    let mut bytes = dbf(&fields, &[b"   1          "]);
    bytes[0] = 0x83;
    dir.write("memos.dbf", bytes);
    let mut dbt = vec![0; 512];
    dbt[0] = 1;
    dir.write("memos.dbt", dbt);
    let mut session = dir.session();
    run(
        &mut session,
        &[
            "USE memos",
            "REPLACE NOTE WITH 'Café'",
            "INDEX ON ID TO BYID",
        ],
    );
    run(&mut session, &["COPY TO clone"]);
    assert_eq!(dir.read("clone.dbt"), dir.read("memos.dbt"));
    assert_eq!(dir.read("memos.dbt").len(), 1024);
    run(&mut session, &["ZAP"]);
    expressions(
        &mut session,
        &[
            ("RECCOUNT()", "0"),
            ("EOF() .AND. BOF()", ".T."),
            ("TYPE('NOTE')", "M"),
        ],
    );
    let bytes = dir.read("memos.dbf");
    assert_eq!(bytes.len(), 98);
    assert_eq!(bytes.last(), Some(&0x1a));
    assert_eq!(Table::parse(&bytes).unwrap().record_count(), 0);
    assert_eq!(dir.read("memos.dbt").len(), 512);
    run(&mut session, &["USE", "USE memos INDEX BYID"]);
    expect(&mut session, "FIND 1", "No record found");
    expect(&mut session, "APPEND FROM clone", "1 records added");
    expect(&mut session, "FIND 1", "Record: 1");
    expressions(&mut session, &[("NOTE", "Café")]);
}

#[test]
fn find_uses_literals_and_updates_found_with_character_and_numeric_indexes() {
    let (_dir, mut session) = fixture();
    expect(&mut session, "FIND App", "No index in use");
    run(
        &mut session,
        &["INDEX ON UPPER(NAME) TO BYNAME", "STORE 'ZEB' TO APP"],
    );
    expect(&mut session, "FIND APP", "Record: 4");
    expect(&mut session, "SEEK APP", "Record: 1");
    expect(&mut session, "FIND 'CAFÉ,'", "Record: 3");
    expect(&mut session, "FIND MISSING", "No record found");
    expressions(&mut session, &[(".NOT. FOUND() .AND. EOF()", ".T.")]);
    run(&mut session, &["INDEX ON QTY TO BYQTY"]);
    expect(&mut session, "FIND 7", "Record: 5");
    expect(&mut session, "FIND 5+2", "Invalid numeric search key");
    expressions(&mut session, &[("FOUND() .AND. RECNO() = 5", ".T.")]);
}

#[test]
fn store_wait_accept_and_input_work_at_the_prompt_and_inside_programs() {
    let (dir, mut session) = fixture();
    run(
        &mut session,
        &["STORE 3 TO Amount, Qty", "STORE 'wrong TO right' TO Text"],
    );
    expressions(
        &mut session,
        &[
            ("AMOUNT + M->QTY", "6"),
            ("QTY", "2"),
            ("TEXT", "wrong TO right"),
        ],
    );
    dir.write("inputs.prg", b"WAIT 'Press A' TO letter\r\nACCEPT 'Your name' TO person\r\nINPUT 'Number' TO result\r\nIF result = 7\r\n? person + letter\r\nENDIF\r\n");
    let screen = replay(&mut session, "TEXT:DO INPUTS\nENTER");
    assert!(screen.render_snapshot().contains("Press A"));
    let screen = replay(
        &mut session,
        "TEXT:A\nTEXT:Jo\nBACKSPACE\nTEXT:an\nENTER\nTEXT:amount + 4\nENTER",
    );
    let snapshot = screen.render_snapshot();
    assert!(snapshot.contains("Your name"));
    assert!(snapshot.contains("Number"));
    assert!(snapshot.contains("JanA"));
    expressions(
        &mut session,
        &[("TYPE('PERSON') + TYPE('RESULT')", "CN"), ("RESULT", "7")],
    );
    replay(
        &mut session,
        "TEXT:WAIT TO letter\nENTER\nENTER\nTEXT:ACCEPT TO person\nENTER\nENTER",
    );
    expressions(&mut session, &[("ASC(letter)", "13"), ("LEN(person)", "0")]);
    replay(&mut session, "TEXT:INPUT TO result\nENTER\nTEXT:1/0\nENTER");
    expressions(&mut session, &[("RESULT", "7")]);
    replay(&mut session, "TEXT:WAIT\nENTER\nTEXT:x");
    expressions(&mut session, &[("RESULT", "7")]);
}

#[test]
fn stage4e_commands_are_gated_to_dbase3() {
    let dir = Workspace::new();
    let mut session = Session::with_profile(dir.0.clone(), Profile::Dbase2);
    for command in [
        "SUM",
        "AVERAGE",
        "SET FILTER TO",
        "COPY TO file",
        "APPEND FROM file",
        "ZAP",
        "SORT TO file ON name",
        "STORE 1 TO n",
        "FIND x",
        "WAIT",
        "ACCEPT TO c",
        "INPUT TO n",
    ] {
        expect(
            &mut session,
            command,
            "Command unavailable in the dBASE II profile",
        );
    }
}

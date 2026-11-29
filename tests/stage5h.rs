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
                "stage5h-{}-{}",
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

    fn session(&self) -> Session {
        Session::new(self.0.clone())
    }

    fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.0.join(file), bytes).unwrap();
    }

    fn read(&self, file: &str) -> Vec<u8> {
        fs::read(self.0.join(file)).unwrap()
    }

    fn record_count(&self, file: &str) -> usize {
        Table::parse(&self.read(file)).unwrap().record_count()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn dbf(fields: &[(&str, u8, u8, u8)], rows: &[&[u8]]) -> Vec<u8> {
    let header = 33 + 32 * fields.len();
    let width = 1 + fields
        .iter()
        .map(|field| usize::from(field.2))
        .sum::<usize>();
    let mut bytes = vec![0; header];
    bytes[..4].copy_from_slice(&[3, 85, 1, 2]);
    bytes[4..8].copy_from_slice(&(rows.len() as u32).to_le_bytes());
    bytes[8..10].copy_from_slice(&(header as u16).to_le_bytes());
    bytes[10..12].copy_from_slice(&(width as u16).to_le_bytes());
    let mut offset = 1;
    let (descriptors, _) = bytes[32..header - 1].as_chunks_mut::<32>();
    for (descriptor, &(name, kind, width, decimals)) in descriptors.iter_mut().zip(fields) {
        descriptor[..name.len()].copy_from_slice(name.as_bytes());
        descriptor[11] = kind;
        descriptor[12..16].copy_from_slice(&u32::to_le_bytes(offset));
        descriptor[16..18].copy_from_slice(&[width, decimals]);
        offset += u32::from(width);
    }
    bytes[header - 1] = b'\r';
    for row in rows {
        assert_eq!(row.len(), width);
        bytes.extend_from_slice(row);
    }
    bytes.push(0x1a);
    bytes
}

fn lbl(dimensions: [u16; 6], lines: &[&[u8]]) -> Vec<u8> {
    let mut bytes = vec![b' '; 1034];
    bytes[0] = 2;
    bytes[1033] = 2;
    let (words, _) = bytes[61..73].as_chunks_mut::<2>();
    for (word, dimension) in words.iter_mut().zip(dimensions) {
        word.copy_from_slice(&dimension.to_le_bytes());
    }
    let (slots, _) = bytes[73..1033].as_chunks_mut::<60>();
    for (slot, line) in slots.iter_mut().zip(lines) {
        slot[..line.len()].copy_from_slice(line);
    }
    bytes
}

fn replay(session: &mut Session, script: &str) -> ScreenBuffer {
    let mut backend = HeadlessBackend::with_keys(parse_scripted_keys(script).unwrap());
    session.run(&mut backend).unwrap();
    backend.last_frame().unwrap().clone()
}

fn run(session: &mut Session, commands: &[&str]) -> Vec<String> {
    let keys = commands
        .iter()
        .map(|command| format!("TEXT:{command}\nENTER\n"))
        .collect::<String>();
    replay(session, &keys).render_text_lines()
}

fn expect(session: &mut Session, command: &str, expected: &str) {
    let screen = run(session, &["CLEAR", command]);
    let prompt = screen
        .iter()
        .rposition(|line| line.trim_end() == ".")
        .unwrap();
    assert_eq!(screen[prompt - 1].trim_end(), expected, "{command}");
}

fn people() -> Workspace {
    let dir = Workspace::new();
    dir.write(
        "people.dbf",
        dbf(
            &[("NAME", b'C', 8, 0), ("CITY", b'C', 8, 0)],
            &[
                b" ALPHA   LIMA    ",
                b" Caf\x82    RIO     ",
                b"*BRAVO   OSLO    ",
                b" DELTA   BOSTON  ",
                b" ECHO    BERLIN  ",
            ],
        ),
    );
    dir
}

#[test]
fn label_editor_creates_modifies_and_cancels_binary_definitions() {
    let dir = Workspace::new();
    let mut session = dir.session();
    let editor = replay(&mut session, "TEXT:CREATE LABEL 'Mail List'\nENTER");
    let screen = editor.render_text_lines();
    assert_eq!(screen.len(), 25);
    assert!(screen.iter().all(|line| line.chars().count() == 80));
    assert!(screen[0].contains("Create Label  Mail List.lbl"));
    assert!(screen[6].contains("Spaces between labels"));
    assert!(screen[9].contains("Label line expressions"));
    assert!(screen[24].contains("Ctrl+W Save  Esc Cancel"));
    replay(
        &mut session,
        concat!(
            "BACKSPACE\nBACKSPACE\nTEXT:6\nTAB\nBACKSPACE\nTEXT:2\nTAB\n",
            "BACKSPACE\nTEXT:2\nTAB\nTAB\nBACKSPACE\nTEXT:3\nTAB\nBACKSPACE\nTEXT:2\nTAB\n",
            "TEXT:Café mailing\nTAB\nTEXT:NAME\nTAB\nTEXT:TRIM(CITY)\nCTRL+W",
        ),
    );
    let mut expected = lbl([2, 6, 2, 1, 3, 2], &[b"NAME", b"TRIM(CITY)"]);
    expected[1..13].copy_from_slice(b"Caf\x82 mailing");
    assert_eq!(dir.read("Mail List.lbl"), expected);

    let screen = replay(&mut session, "TEXT:MODIFY LABEL 'mail list'\nENTER").render_text_lines();
    assert!(screen[0].contains("Modify Label  Mail List.lbl"));
    assert!(screen[2].contains("Café mailing"));
    assert!(screen[10].contains("NAME"));
    replay(&mut session, "TEXT:9\nESC");
    assert_eq!(dir.read("Mail List.lbl"), expected);

    replay(
        &mut session,
        "TEXT:MODIFY LABEL 'mail list'\nENTER\nBACKSPACE\nTEXT:7\nCTRL+W",
    );
    expected[63] = 7;
    assert_eq!(dir.read("Mail List.lbl"), expected);
    replay(&mut session, "TEXT:CREATE LABEL CANCELLED\nENTER\nESC");
    assert!(!dir.0.join("CANCELLED.lbl").exists());
}

#[test]
fn label_form_renders_multiple_columns_and_partial_bands_in_cp437() {
    let dir = people();
    dir.write("mail.lbl", lbl([2, 6, 2, 1, 3, 2], &[b"NAME", b"CITY"]));
    let mut session = dir.session();
    run(&mut session, &["USE PEOPLE", "SET DELETED ON"]);
    let screen = run(&mut session, &["LABEL FORM MAIL NEXT 3"]);
    assert_eq!(screen[0].trim_end(), "  ALPHA    Café");
    assert_eq!(screen[1].trim_end(), "  LIMA     RIO");
    assert!(screen[2].trim().is_empty());
    assert_eq!(screen[3].trim_end(), "  DELTA");
    assert_eq!(screen[4].trim_end(), "  BOSTON");
    replay(&mut session, "ESC");
    expect(&mut session, "? RECNO()", "4");
    expect(
        &mut session,
        "LABEL FORM MAIL FOR NAME <> 'ECHO' TO FILE 'Mail Output.txt'",
        "Labels written to Mail Output.txt",
    );
    assert_eq!(
        dir.read("Mail Output.txt"),
        b"  ALPHA    Caf\x82\r\n  LIMA     RIO\r\n\r\n  DELTA\r\n  BOSTON\r\n",
    );
    expect(&mut session, "? EOF()", ".T.");
}

#[test]
fn label_scopes_honor_filters_order_and_while_termination() {
    let dir = people();
    dir.write("layout.lbl", lbl([1, 8, 0, 0, 0, 1], &[b"NAME"]));
    let mut session = dir.session();
    run(
        &mut session,
        &[
            "USE PEOPLE",
            "INDEX ON NAME TO BYNAME",
            "SET DELETED ON",
            "SET FILTER TO CITY <> 'RIO'",
            "GO TOP",
            "LABEL FORM LAYOUT WHILE RECNO() <> 5 FOR CITY <> 'LIMA' TO FILE chosen",
        ],
    );
    assert_eq!(dir.read("chosen.txt"), b"DELTA\r\n");
    expect(&mut session, "? RECNO()", "5");
    run(&mut session, &["LABEL FORM LAYOUT RECORD 3 TO FILE marked"]);
    assert_eq!(dir.read("marked.txt"), b"BRAVO\r\n");

    expect(
        &mut session,
        "LABEL FORM LAYOUT FOR 1 / 0 > 0 TO FILE failed",
        "Division by zero",
    );
    assert!(!dir.0.join("failed.txt").exists());
    expect(&mut session, "? RECNO()", "3");
}

#[test]
fn label_sample_repeats_and_hands_off_to_the_record_run() {
    let dir = people();
    dir.write("mail.lbl", lbl([1, 5, 1, 1, 2, 2], &[b"NAME"]));
    let mut session = dir.session();
    run(&mut session, &["USE PEOPLE"]);
    let sample = run(
        &mut session,
        &["LABEL FORM MAIL NEXT 1 SAMPLE TO FILE proof"],
    );
    assert_eq!(sample[0].trim_end(), " *****  *****");
    assert!(sample[24].contains("More sample labels?"));
    assert!(!dir.0.join("proof.txt").exists());
    replay(&mut session, "TEXT:Y\nTEXT:N");
    assert_eq!(
        dir.read("proof.txt"),
        b" *****  *****\r\n\r\n *****  *****\r\n\r\n ALPHA\r\n",
    );
    run(&mut session, &["LABEL FORM MAIL SAMPLE TO FILE cancelled"]);
    replay(&mut session, "ESC");
    assert!(!dir.0.join("cancelled.txt").exists());
    expect(&mut session, "? RECNO()", "1");
}

#[test]
fn copy_structure_preserves_schema_and_creates_empty_memos() {
    let dir = Workspace::new();
    let mut session = dir.session();
    replay(
        &mut session,
        concat!(
            "TEXT:CREATE source\nENTER\n",
            "TEXT:NAME\nENTER\nTEXT:C\nENTER\nTEXT:8\nENTER\nENTER\n",
            "TEXT:COST\nENTER\nTEXT:N\nENTER\nTEXT:6\nENTER\nTEXT:2\nENTER\n",
            "TEXT:NOTE\nENTER\nTEXT:M\nCTRL+W",
        ),
    );
    run(
        &mut session,
        &[
            "APPEND BLANK",
            "REPLACE NOTE WITH 'Memo content'",
            "COPY STRUCTURE TO clone",
            "COPY STRUCTURE TO 'numeric first' FIELDS cost, name",
        ],
    );
    let source_bytes = dir.read("source.dbf");
    let clone_bytes = dir.read("clone.dbf");
    let projected_bytes = dir.read("numeric first.dbf");
    let source = Table::parse(&source_bytes).unwrap();
    let clone = Table::parse(&clone_bytes).unwrap();
    let projected = Table::parse(&projected_bytes).unwrap();
    assert_eq!(source.record_count(), 1);
    assert_eq!(clone.record_count(), 0);
    assert_eq!(projected.record_count(), 0);
    assert_eq!(clone.fields(), source.fields());
    assert_eq!(clone.marker(), 0x83);
    assert_eq!(dir.read("clone.dbt").len(), 512);
    assert!(dir.read("source.dbt").len() > 512);
    assert_eq!(projected.marker(), 3);
    assert_eq!(projected.fields()[0].name(), "COST");
    assert_eq!(projected.fields()[0].decimals(), 2);
    assert_eq!(projected.fields()[1].name(), "NAME");
    assert!(!dir.0.join("numeric first.dbt").exists());
    expect(&mut session, "? ALIAS()", "SOURCE");
    expect(&mut session, "? RECNO()", "1");
    expect(
        &mut session,
        "COPY STRUCTURE TO invalid FIELDS missing",
        "Variable not found",
    );
    assert!(!dir.0.join("invalid.dbf").exists());
}

#[test]
fn update_matches_keys_across_open_areas_and_rebuilds_the_target_index() {
    let dir = Workspace::new();
    dir.write(
        "master.dbf",
        dbf(
            &[
                ("ID", b'C', 3, 0),
                ("QTY", b'N', 3, 0),
                ("NAME", b'C', 6, 0),
            ],
            &[b" B    7OLD   ", b" A    3OLD   ", b" AB   6OLD   "],
        ),
    );
    dir.write(
        "changes.dbf",
        dbf(
            &[
                ("ID", b'C', 4, 0),
                ("DELTA", b'N', 3, 0),
                ("NOTE", b'C', 7, 0),
            ],
            &[
                b" A     4FIRST  ",
                b"*B    99DELETED",
                b" B     2SECOND ",
                b" A    12LATER  ",
            ],
        ),
    );
    let original = dir.read("changes.dbf");
    let mut session = dir.session();
    run(
        &mut session,
        &[
            "SELECT 2",
            "USE CHANGES",
            "GO 3",
            "SELECT 1",
            "USE MASTER",
            "INDEX ON NAME TO BYNAME",
            "GO 2",
            "SET DELETED ON",
            "UPDATE ON ID FROM CHANGES REPLACE QTY WITH QTY + CHANGES->DELTA, NAME WITH LEFT(CHANGES->NOTE, 6)",
        ],
    );
    expect(&mut session, "? RECNO()", "2");
    expect(&mut session, "? QTY", "7");
    expect(&mut session, "SEEK 'SECOND'", "Record: 1");
    expect(&mut session, "? QTY", "9");
    run(&mut session, &["GO 3"]);
    expect(&mut session, "? QTY", "6");
    expect(&mut session, "? TRIM(NAME)", "OLD");
    run(&mut session, &["SELECT 2"]);
    expect(&mut session, "? RECNO()", "3");
    assert_eq!(dir.read("changes.dbf"), original);
    run(
        &mut session,
        &["SELECT 1", "USE", "USE MASTER INDEX BYNAME"],
    );
    expect(&mut session, "SEEK 'FIRST'", "Record: 2");
}

#[test]
fn update_rolls_back_every_row_and_index_when_a_replacement_fails() {
    let dir = Workspace::new();
    dir.write(
        "master.dbf",
        dbf(
            &[("ID", b'N', 2, 0), ("QTY", b'N', 2, 0)],
            &[b"  1 1", b"  2 2"],
        ),
    );
    dir.write(
        "changes.dbf",
        dbf(
            &[("ID", b'N', 2, 0), ("AMOUNT", b'N', 3, 0)],
            &[b"  1 50", b"  2100"],
        ),
    );
    let mut session = dir.session();
    run(
        &mut session,
        &[
            "USE MASTER",
            "INDEX ON QTY TO BYQTY",
            "SELECT 2",
            "USE CHANGES",
            "SELECT 1",
        ],
    );
    let table = dir.read("master.dbf");
    let index = dir.read("BYQTY.ndx");
    expect(
        &mut session,
        "UPDATE ON ID FROM CHANGES REPLACE QTY WITH CHANGES->AMOUNT",
        "Value does not fit field width",
    );
    assert_eq!(dir.read("master.dbf"), table);
    assert_eq!(dir.read("BYQTY.ndx"), index);
    expect(&mut session, "SEEK 1", "Record: 1");
    expect(
        &mut session,
        "UPDATE ON ID FROM MASTER REPLACE QTY WITH 1",
        "UPDATE source must be in a different work area",
    );
}

#[test]
fn exact_switches_expression_and_filter_comparisons_for_the_whole_session() {
    let dir = people();
    let mut session = dir.session();
    run(&mut session, &["USE PEOPLE"]);
    expect(&mut session, "? 'ALPHA' = 'ALP'", ".T.");
    expect(&mut session, "? 'ALP' = 'ALPHA'", ".F.");
    expect(&mut session, "? 'ALPHA' = ''", ".T.");
    expect(&mut session, "COUNT FOR NAME = 'ALP'", "1 records");
    run(
        &mut session,
        &["SET FILTER TO NAME = 'ALP'", "SET EXACT ON"],
    );
    expect(&mut session, "COUNT", "0 records");
    expect(&mut session, "? 'ALPHA' = 'ALPHA  '", ".T.");
    expect(&mut session, "? 'ALPHA' > 'ALP'", ".T.");
    run(&mut session, &["SELECT 2"]);
    expect(&mut session, "? 'ALPHA' = 'ALP'", ".F.");
    run(&mut session, &["SELECT 1", "SET EXACT OFF"]);
    expect(&mut session, "COUNT", "1 records");
    let mut dbase2 = Session::with_profile(dir.0.clone(), Profile::Dbase2);
    expect(
        &mut dbase2,
        "SET EXACT OFF",
        "Command unavailable in the dBASE II profile",
    );
}

#[test]
fn safety_protects_existing_outputs_and_allows_explicit_replacement() {
    let dir = people();
    let original = dir.read("people.dbf");
    dir.write("target.DBF", &original);
    dir.write("mail.txt", b"existing labels");
    let label = lbl([1, 6, 0, 0, 0, 1], &[b"NAME"]);
    dir.write("mail.lbl", &label);
    let mut session = dir.session();
    run(&mut session, &["USE PEOPLE"]);
    expect(&mut session, "CREATE LABEL MAIL", "File already exists");
    expect(
        &mut session,
        "COPY STRUCTURE TO target",
        "File already exists",
    );
    expect(
        &mut session,
        "LABEL FORM MAIL TO FILE MAIL",
        "File already exists",
    );
    assert_eq!(dir.read("target.DBF"), original);
    assert_eq!(dir.read("mail.txt"), b"existing labels");

    run(
        &mut session,
        &["SET SAFETY OFF", "COPY STRUCTURE TO target"],
    );
    assert_eq!(dir.record_count("target.DBF"), 0);
    expect(
        &mut session,
        "COPY STRUCTURE TO PEOPLE",
        "Destination table is in use",
    );
    assert_eq!(dir.read("people.dbf"), original);
    run(&mut session, &["LABEL FORM MAIL RECORD 1 TO FILE MAIL"]);
    assert_eq!(dir.read("mail.txt"), b"ALPHA\r\n");
    replay(&mut session, "TEXT:CREATE LABEL MAIL\nENTER\nESC");
    assert_eq!(dir.read("mail.lbl"), label);
    let status = run(&mut session, &["DISPLAY STATUS"]);
    assert!(
        status
            .iter()
            .any(|line| line.trim_end() == "SET SAFETY: OFF")
    );
}

#[test]
fn pack_renumbers_an_active_index_and_can_reopen_it_after_packing_to_empty() {
    let dir = people();
    let mut session = dir.session();
    run(
        &mut session,
        &[
            "USE PEOPLE",
            "INDEX ON NAME TO BYNAME",
            "DELETE RECORD 1",
            "PACK",
        ],
    );
    assert_eq!(dir.record_count("people.dbf"), 3);
    expect(&mut session, "SEEK 'DELTA'", "Record: 2");
    expect(&mut session, "SEEK 'BRAVO'", "No record found");
    run(&mut session, &["USE", "USE PEOPLE INDEX BYNAME"]);
    expect(&mut session, "SEEK 'ECHO'", "Record: 3");

    run(
        &mut session,
        &["DELETE ALL", "PACK", "USE", "USE PEOPLE INDEX BYNAME"],
    );
    assert_eq!(dir.record_count("people.dbf"), 0);
    expect(&mut session, "SEEK 'DELTA'", "No record found");
    expect(&mut session, "? BOF() .AND. EOF()", ".T.");
}

use std::path::Path;
use std::process::Command;

use heritage_dbase::session::Session;
use heritage_dos_console::{COLS, HeadlessBackend, ROWS, ScreenBuffer, parse_scripted_keys};

fn fixtures() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures"))
}

fn session() -> Session {
    Session::new(fixtures().to_owned())
}

fn replay(session: &mut Session, script: &str) -> HeadlessBackend {
    let mut backend = HeadlessBackend::with_keys(parse_scripted_keys(script).unwrap());
    session.run(&mut backend).unwrap();
    backend
}

fn commands(session: &mut Session, lines: &[&str]) -> HeadlessBackend {
    let script = lines
        .iter()
        .map(|line| format!("TEXT:{line}\nENTER\n"))
        .collect::<String>();
    replay(session, &script)
}

fn text(frame: &ScreenBuffer) -> Vec<String> {
    frame
        .render_text_lines()
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

fn assert_prompt(frame: &ScreenBuffer) {
    let (row, col, visible) = frame.cursor();
    assert!(visible);
    assert_eq!(col, 2);
    assert_eq!(text(frame)[usize::from(row)], ".");
}

#[test]
fn starts_in_cp437_at_a_dot_prompt_with_status_off() {
    let session = session();
    let frame = session.buffer();
    let rows = frame.render_text_lines();
    assert_eq!(frame.code_page(), heritage_dos_console::CodePage::Cp437);
    assert_eq!(rows.len(), ROWS);
    assert!(rows.iter().all(|line| line.chars().count() == COLS));
    assert!(rows[0].starts_with("HeritageWare dBASE III 1.00"));
    assert!(rows[1].starts_with("Profile: dBASE III 1.00 (DOS)"));
    assert!(rows[2].starts_with("Directory: "));
    assert!(rows[24].trim().is_empty());
    assert_prompt(frame);
}

#[test]
fn lists_physical_rows_and_reports_the_table_structure() {
    let mut session = session();
    let listed = commands(&mut session, &["uSe DEMO", "LIST"]);
    let lines = text(listed.last_frame().unwrap());
    assert!(lines.iter().any(|line| line.starts_with("Record#  NAME")));
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("      1  ALPHA") && line.contains("1.25"))
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("      2* BETA") && line.contains("19850304"))
    );
    assert!(lines.iter().any(|line| line.starts_with("      3  CAFé")));

    let structure = commands(&mut session, &["CLEAR", "disp stru"]);
    let lines = text(structure.last_frame().unwrap());
    assert_eq!(lines[1], "Structure for database: demo.dbf");
    assert_eq!(lines[2], "Number of records: 3");
    assert_eq!(lines[3], "Field  Field Name  Type        Width  Dec");
    for (line, expected) in lines[4..8].iter().zip([
        ["1", "NAME", "Character", "8", "0"],
        ["2", "PRICE", "Numeric", "6", "2"],
        ["3", "ACTIVE", "Logical", "1", "0"],
        ["4", "STAMP", "Date", "8", "0"],
    ]) {
        assert!(line.split_ascii_whitespace().eq(expected));
    }
    assert_prompt(structure.last_frame().unwrap());
}

#[test]
fn navigates_with_verified_boundary_errors_and_status() {
    let mut session = session();
    commands(
        &mut session,
        &["SET DELE ON", "USE demo.dbf", "GO TOP", "SKIP"],
    );
    let status = commands(&mut session, &["SET STAT ON", "? RECNO()"]);
    let frame = status.last_frame().unwrap();
    assert!(text(frame).contains(&"3".to_owned()));
    assert_eq!(text(frame)[24], "DEMO  Rec: 3/3  DELETED ON");

    let status = commands(&mut session, &["GOTO 2", "DISP STAT"]);
    let lines = text(status.last_frame().unwrap());
    assert!(lines.contains(&"Work area: 1".to_owned()));
    assert!(lines.contains(&"Table: demo.dbf".to_owned()));
    assert!(lines.contains(&"RECNO(): 2  BOF(): .F.  EOF(): .F.".to_owned()));
    assert!(lines.contains(&"SET DELETED: ON".to_owned()));
    assert!(lines.contains(&"SET STATUS: ON".to_owned()));
    assert_eq!(lines[24], "DEMO  Rec: 2/3  Del  DELETED ON");

    let recovery = commands(
        &mut session,
        &["CLEAR", "GO 0", "SKIP -1", "? BOF()", "? RECNO()"],
    );
    let frame = recovery.last_frame().unwrap();
    assert_eq!(
        &text(frame)[..9],
        &[
            ". GO 0",
            "Record is out of range",
            ". SKIP -1",
            "Beginning of file encountered",
            ". ? BOF()",
            ".T.",
            ". ? RECNO()",
            "1",
            ".",
        ]
    );
    assert_prompt(frame);

    let eof = commands(&mut session, &["GO BOTT", "SKIP", "? EOF()"]);
    assert_eq!(
        text(eof.last_frame().unwrap())[24],
        "DEMO  Rec: EOF/3  DELETED ON"
    );
    let off = commands(
        &mut session,
        &[
            "SET DELE OFF",
            "GO TOP",
            "SKIP",
            "? DELETED()",
            "SET STATUS OFF",
        ],
    );
    let frame = off.last_frame().unwrap();
    assert!(text(frame).contains(&".T.".to_owned()));
    assert!(text(frame)[24].is_empty() || text(frame)[24] == ".");
    assert_prompt(frame);
}

#[test]
fn display_scopes_honor_heading_off_record_numbers_and_deletion_filter() {
    let mut session = session();
    commands(
        &mut session,
        &["USE demo", "SET DELE ON", "SET HEAD OFF", "GO TOP"],
    );
    let next = commands(&mut session, &["CLEAR", "DISPLAY NEXT 2 OFF", "? RECNO()"]);
    let lines = text(next.last_frame().unwrap());
    assert_eq!(lines[1], "  ALPHA      1.25 T      19850102");
    assert!(lines[2].starts_with("  CAFé"));
    assert_eq!(lines[4], "3");
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("BETA") || line.contains("Record#"))
    );

    let explicit = commands(&mut session, &["CLEAR", "DISPLAY RECOrd 2 OFF", "DISPLAY"]);
    let lines = text(explicit.last_frame().unwrap());
    assert!(lines[1].starts_with("* BETA"));
    assert!(lines[3].starts_with("      2* BETA"));

    let filtered = commands(
        &mut session,
        &["CLEAR", "SET HEADING ON", "LIST OFF FOR price > 1.25"],
    );
    let lines = text(filtered.last_frame().unwrap());
    assert!(lines[2].starts_with("  NAME"));
    assert!(lines[3].starts_with("  CAFé"));
    assert!(
        !lines.iter().any(|line| line.contains("Record#")
            || line.contains("ALPHA")
            || line.contains("BETA"))
    );
}

#[test]
fn locates_and_counts_visible_records_and_evaluates_actual_field_values() {
    let mut session = session();
    commands(&mut session, &["USE demo", "SET DELETED ON"]);
    let located = commands(
        &mut session,
        &[
            "CLEAR",
            "loca for PRICE >= 1.25 .and. .not. deleted()",
            "? RECNO()",
            "cont",
            "? LOWER(TRIM(name))",
            "count for price <= 3.75 .or. active",
            "? RECNO()",
            "continue",
            "? EOF()",
            "? RECCOUNT()",
        ],
    );
    let lines = text(located.last_frame().unwrap());
    assert_eq!(
        &lines[1..17],
        &[
            "Record: 1",
            ". ? RECNO()",
            "1",
            ". cont",
            "Record: 3",
            ". ? LOWER(TRIM(name))",
            "café",
            ". count for price <= 3.75 .or. active",
            "2 records",
            ". ? RECNO()",
            "3",
            ". continue",
            "No record found",
            ". ? EOF()",
            ".T.",
            ". ? RECCOUNT()",
        ]
    );
    assert_eq!(lines[17], "3");
    assert_prompt(located.last_frame().unwrap());

    let found = commands(
        &mut session,
        &[
            "CLEAR",
            "SET DELETED OFF",
            "LOCATE FOR NAME = 'BETA'",
            "COUNT",
        ],
    );
    let lines = text(found.last_frame().unwrap());
    assert!(lines.contains(&"Record: 2".to_owned()));
    assert!(lines.contains(&"3 records".to_owned()));
}

#[test]
fn command_and_expression_errors_do_not_discard_the_current_table_or_position() {
    let mut session = session();
    commands(&mut session, &["USE demo", "GO 2"]);
    let recovered = commands(
        &mut session,
        &[
            "CLEAR",
            "FOOBAR",
            "USE missing",
            "LOCATE FOR UNKNOWN = 1",
            "? 1/0",
            "? RECNO()",
            "USE",
            "LIST",
            "DIR",
        ],
    );
    let frame = recovered.last_frame().unwrap();
    let lines = text(frame);
    assert_eq!(lines[1], "Unrecognized command");
    assert!(lines[3].starts_with("Cannot USE missing:"));
    assert_eq!(lines[5], "Variable not found");
    assert_eq!(lines[7], "Division by zero");
    assert_eq!(lines[9], "2");
    assert_eq!(lines[12], "No database in use");
    assert!(lines[14].contains("Records") && lines[14].contains("Bytes"));
    assert!(lines[15].starts_with("demo.dbf") && lines[15].ends_with("3          234"));
    assert_prompt(frame);
}

#[test]
fn edits_a_command_and_recalls_history_then_resumes_the_draft() {
    let mut session = session();
    let edited = replay(
        &mut session,
        "TEXT:x? 9+3z\nHOME\nDELETE\nRIGHT\nRIGHT\nRIGHT\nLEFT\nDELETE\nTEXT:2\nEND\nBACKSPACE\nENTER",
    );
    let lines = text(edited.last_frame().unwrap());
    assert!(lines.windows(2).any(|lines| lines == [". ? 2+3", "5"]));
    let draft = replay(&mut session, "TEXT:? 40+2\nUP\nUP\nDOWN\nENTER");
    let lines = text(draft.last_frame().unwrap());
    assert!(lines.windows(2).any(|lines| lines == [". ? 40+2", "42"]));
    assert_prompt(draft.last_frame().unwrap());
}

#[test]
fn quit_and_control_c_leave_the_loop_immediately() {
    let mut session = session();
    let backend = commands(&mut session, &["QUIT", "? 2+2"]);
    let frame = backend.last_frame().unwrap();
    assert!(!frame.cursor().2);
    assert!(text(frame).contains(&". QUIT".to_owned()));
    assert!(!text(frame).iter().any(|line| line.contains("2+2")));

    let mut session = Session::new(fixtures().to_owned());
    let backend = replay(&mut session, "CTRL+C\nTEXT:HELP\nENTER");
    assert_eq!(backend.frames().len(), 2);
    assert!(!backend.last_frame().unwrap().cursor().2);
}

#[test]
fn cli_replays_keys_and_rejects_the_unimplemented_profile() {
    let exe = env!("CARGO_BIN_EXE_heritage-dbase");
    let output = Command::new(exe)
        .arg("--headless-keys")
        .arg(fixtures().join("dot-prompt.keys"))
        .args(["--profile", "dbase3", "--dir"])
        .arg(fixtures())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let snapshot = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = snapshot.lines().collect();
    assert_eq!(lines.len(), ROWS + 1);
    assert!(
        lines[..ROWS]
            .iter()
            .all(|line| line.chars().count() == COLS)
    );
    assert!(lines[ROWS].starts_with("cursor row="));
    assert!(lines[ROWS].ends_with("visible=false"));
    assert!(snapshot.contains("ALPHA"));
    assert!(snapshot.contains("CAFé"));
    assert!(lines[..ROWS].iter().any(|line| line.trim_end() == "3"));
    assert!(snapshot.contains(". QUIT"));

    let output = Command::new(exe)
        .args(["run", "--profile", "dbase2"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        output.stderr,
        b"heritage-dbase: The dBASE II DOS profile is not yet implemented.\n",
    );
}

#[test]
fn legacy_help_is_byte_for_byte_identical_for_both_flags() {
    for flag in ["--help", "-h"] {
        let output = Command::new(env!("CARGO_BIN_EXE_heritage-dbase"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(
            output.stdout,
            concat!(
                "Usage:\n  heritage-dbase dbf inspect <file.dbf>\n",
                "  heritage-dbase dbf rows <file.dbf> [--deleted on|off]\n",
                "  heritage-dbase dbf navigate <file.dbf> <commands.prg> [--cursor]\n\n",
                "Supported profile: DOS dBASE III, non-memo DBF (0x03).\n",
            )
            .as_bytes()
        );
    }
}

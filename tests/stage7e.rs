use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use heritage_dbase::dbf::dbase3::Table;
use heritage_dbase::session::{Profile, Session};
use heritage_dos_console::{HeadlessBackend, ScreenBuffer, parse_scripted_keys};

const DEMO: &[u8] = include_bytes!("../fixtures/demo.dbf");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        loop {
            let path = target.join(format!(
                "stage7e-{}-{}",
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

    fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.0.join(file), bytes).unwrap();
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

fn assert_rows(frame: &ScreenBuffer, wanted: &[&str]) {
    let lines = frame.render_text_lines();
    for expected in wanted {
        assert!(
            lines.iter().any(|line| line.trim_end() == *expected),
            "missing row {expected:?}\n{}",
            frame.render_snapshot()
        );
    }
}

#[test]
fn executes_nested_control_flow_and_nearest_loop_transfers() {
    let dir = Workspace::new();
    dir.write(
        "FLOW.PRG",
        r#"CLEAR
STORE 0 TO i
STORE '' TO trace
DO WHILE i < 8
  STORE i + 1 TO i
  IF i = 2
    LOOP
  ELSE
    DO CASE
      CASE i = 1
        STORE trace + 'A' TO trace
      CASE i = 3
        DO WHILE .T.
          DO CASE
            CASE .T.
              EXIT
          ENDCASE
        ENDDO
        STORE trace + 'B' TO trace
      CASE i = 4
        EXIT
      OTHERWISE
        STORE trace + 'WRONG' TO trace
    ENDCASE
  ENDIF
ENDDO
DO CASE
  CASE .F.
    STORE 'WRONG' TO trace
  OTHERWISE
    STORE trace + 'C' TO trace
ENDCASE
DO CASE
  CASE .T.
    STORE trace + '&&' TO trace && an inline comment
  CASE 1 / 0 = 1
    STORE 'WRONG' TO trace
ENDCASE
DO CASE
  CASE .F.
    STORE 'WRONG' TO trace
ENDCASE
? 'Trace=' + trace
? i
"#,
    );
    let mut session = dir.session();
    let frame = commands(&mut session, &["DO flow"]);
    assert_rows(&frame, &["Trace=ABC&&", "4"]);
    assert_rows(
        &commands(&mut session, &["? TYPE('trace') + TYPE('i')"]),
        &["UU"],
    );
}

#[test]
fn binds_parameters_and_resolves_local_and_library_procedures() {
    let dir = Workspace::new();
    dir.write(
        "main.prg",
        r#"CLEAR
PARAMETERS num, sentence, missing
PUBLIC persisted
STORE 25 TO persisted
PRIVATE shadow
STORE 20 TO shadow
DO worker WITH num, sentence
? 'Shadow=' + STR(shadow, 2)
? missing
? 'Worker local=' + TYPE('scratch')
DO libwork WITH (num), LEFT('xyz', 2)
? 'Number=' + STR(num, 2)
? 'Public=' + STR(shared, 2)
RETURN
? 'Unreachable'
PROCEDURE worker
PARAMETERS amount, label
? label
STORE amount + 1 TO amount
STORE 21 TO shadow
STORE 100 TO scratch
RETURN
"#,
    );
    dir.write(
        "LIBRARY.PRG",
        r#"PROCEDURE libwork
PARAMETERS value, label
STORE 90 TO value
? label
DO sibling
PROCEDURE sibling
STORE 32 TO shared
"#,
    );
    dir.write("worker.prg", "? 'Wrong worker'");
    let mut session = dir.session();
    let frame = commands(
        &mut session,
        &[
            "STORE 10 TO count, shadow",
            "PUBLIC shared",
            "SET PROCEDURE TO library",
            "DO main WITH M->count, 'one, two'",
        ],
    );
    assert_rows(
        &frame,
        &[
            "one, two",
            "Shadow=21",
            ".F.",
            "Worker local=U",
            "xy",
            "Number=11",
            "Public=32",
        ],
    );
    let snapshot = frame.render_snapshot();
    assert!(!snapshot.contains("Unreachable"));
    assert!(!snapshot.contains("Wrong worker"));
    assert_rows(
        &commands(&mut session, &["? count + shadow + persisted + shared"]),
        &["78"],
    );
}

#[test]
fn applies_private_and_release_patterns_only_to_the_intended_scope() {
    let dir = Workspace::new();
    dir.write(
        "scopes.prg",
        r#"CLEAR
PRIVATE ALL LIKE A?
? TYPE('AX') + TYPE('AY') + TYPE('ALPHA') + TYPE('BETA')
STORE 5 TO AX, temp
RELEASE AX
? TYPE('AX') + TYPE('temp')
PRIVATE ALL EXCEPT BE*
? TYPE('ALPHA') + TYPE('BETA') + TYPE('OTHER')
STORE 3 TO ALPHA, local
RELEASE ALL LIKE L*
? TYPE('local') + TYPE('ALPHA')
RELEASE ALL
? TYPE('temp') + TYPE('ALPHA') + TYPE('BETA')
RELEASE BETA
? TYPE('BETA')
"#,
    );
    let mut session = dir.session();
    let frame = commands(
        &mut session,
        &[
            "STORE 8 TO AX, AY, OTHER",
            "PUBLIC ALPHA, BETA",
            "STORE 12 TO ALPHA, BETA",
            "DO scopes",
        ],
    );
    assert_rows(&frame, &["UUNN", "UN", "UNU", "UUN", "U"]);
    assert_rows(
        &commands(
            &mut session,
            &["? AX + AY + ALPHA + OTHER", "? TYPE('BETA')"],
        ),
        &["36", "U"],
    );
}

#[test]
fn returns_to_the_master_and_removes_unwound_variables() {
    let dir = Workspace::new();
    dir.write(
        "master.prg",
        r#"CLEAR
STORE 'master' TO who
DO child WITH who
? who
? TYPE('payload')
RETURN TO MASTER
? 'master after return'
"#,
    );
    dir.write(
        "child.prg",
        r#"PARAMETERS label
PRIVATE who
STORE 'child' TO who
STORE 'child payload' TO payload
DO grandchild WITH label
? 'child after return'
"#,
    );
    dir.write(
        "grandchild.prg",
        r#"PARAMETERS value
? who + ' called by ' + value
RETURN TO MASTER
? 'grandchild after return'
"#,
    );
    let mut session = dir.session();
    let frame = commands(&mut session, &["DO master", "? TYPE('who')"]);
    assert_rows(&frame, &["child called by master", "master", "U"]);
    assert!(!frame.render_snapshot().contains("after return"));
}

#[test]
fn procedure_library_change_is_atomic_and_clearing_it_restores_file_lookup() {
    let dir = Workspace::new();
    dir.write("library.prg", "PROCEDURE action\n? 'library'");
    dir.write("broken.prg", "PROCEDURE action\nIF .T.");
    dir.write("action.prg", "? 'standalone'");
    let mut session = dir.session();
    let frame = commands(
        &mut session,
        &[
            "SET PROCEDURE TO library",
            "SET PROCEDURE TO broken",
            "DO action",
            "SET PROCEDURE TO",
            "DO action",
        ],
    );
    assert_rows(
        &frame,
        &[
            "broken.prg:2: Unclosed control block",
            "library",
            "standalone",
        ],
    );
}

#[test]
fn reports_nested_file_and_line_errors_and_cleans_scopes_after_input_failure() {
    let dir = Workspace::new();
    dir.write(
        "main.prg",
        "PRIVATE outer\nSTORE 5 TO outer\nDO child\n? 'not reached'",
    );
    dir.write("child.prg", "PRIVATE val\nINPUT 'Number' TO val\nRETURN");
    let mut session = dir.session();
    let frame = replay(
        &mut session,
        "TEXT:STORE 9 TO outer\nENTER\nTEXT:DO main\nENTER\nTEXT:1/0\nENTER",
    );
    assert_rows(&frame, &["Number", "child.prg:2: Division by zero"]);
    assert!(!frame.render_snapshot().contains("not reached"));
    assert_rows(
        &commands(&mut session, &["? outer", "? TYPE('val')"]),
        &["9", "U"],
    );
}

#[test]
fn rejects_invalid_blocks_before_execution_and_bounds_runtime() {
    let dir = Workspace::new();
    let mut session = dir.session();
    for (source, line, error) in [
        (
            "? 'executed'\nIF .T.\nENDCASE",
            3,
            "ENDCASE without matching DO CASE",
        ),
        (
            "DO WHILE .T.\nIF .T.\nENDDO",
            3,
            "ENDDO without matching DO WHILE",
        ),
        (
            "DO CASE\nCASE .T.\nOTHERWISE\nCASE .F.\nENDCASE",
            4,
            "CASE or OTHERWISE after OTHERWISE",
        ),
        (
            "DO CASE\n? 'executed'\nENDCASE",
            2,
            "DO CASE must begin with CASE",
        ),
        ("EXIT", 1, "LOOP or EXIT without matching DO WHILE"),
        ("IF .T.", 1, "Unclosed control block"),
        (
            "PROCEDURE clash\nPROCEDURE Clash",
            2,
            "Duplicate PROCEDURE name",
        ),
    ] {
        dir.write("bad.prg", source);
        let frame = commands(&mut session, &["CLEAR", "DO bad"]);
        assert_rows(&frame, &[&format!("bad.prg:{line}: {error}")]);
        assert!(!frame.render_snapshot().contains("executed"));
    }
    dir.write("spin.prg", "DO WHILE .T.\nENDDO");
    dir.write("recurse.prg", "DO recurse");
    let frame = commands(&mut session, &["CLEAR", "DO spin", "DO recurse", "? 99"]);
    assert_rows(
        &frame,
        &[
            "spin.prg:1: PRG instruction limit exceeded",
            "recurse.prg:1: PRG nesting limit exceeded",
            "99",
        ],
    );
}

#[test]
fn resolves_dos_paths_inside_the_session_directory() {
    let dir = Workspace::new();
    fs::create_dir_all(dir.0.join("work/SubFolder")).unwrap();
    dir.write("work/SubFolder/Report Of Day.PRG", b"? 'Inside'\r\n\x1a");
    dir.write("outside.prg", "? 'External file ran'");
    let mut session = Session::new(dir.0.join("work"));
    let frame = commands(
        &mut session,
        &[
            "DO 'subfolder\\Report of day'",
            "DO ../outside",
            "SET PROCEDURE TO ../outside",
            "DO 'C:\\outside.prg'",
        ],
    );
    assert_rows(&frame, &["Inside"]);
    let snapshot = frame.render_text_lines().concat();
    assert_eq!(snapshot.matches("inside the working directory").count(), 3);
    assert!(!snapshot.contains("External file ran"));
}

#[cfg(unix)]
#[test]
fn refuses_a_program_symlink_that_leaves_the_working_directory() {
    use std::os::unix::fs::symlink;

    let dir = Workspace::new();
    fs::create_dir(dir.0.join("work")).unwrap();
    dir.write("outside.prg", "? 'External file ran'");
    symlink("../outside.prg", dir.0.join("work/link.prg")).unwrap();
    symlink("..", dir.0.join("work/hop")).unwrap();
    let mut session = Session::new(dir.0.join("work"));
    let frame = commands(&mut session, &["DO link", "SET PROCEDURE TO hop/outside"]);
    let snapshot = frame.render_text_lines().concat();
    assert_eq!(snapshot.matches("inside the working directory").count(), 2);
    assert!(!snapshot.contains("External file ran"));
}

#[test]
fn positions_say_and_get_on_the_screen_and_resumes_after_read() {
    let dir = Workspace::new();
    dir.write(
        "form.prg",
        r#"CLEAR
PUBLIC name, code, amount, flag
STORE SPACE(5) TO name
STORE SPACE(4) TO code
STORE 0 TO amount
STORE .F. TO flag
@ 1,2 SAY 'Customer'
@ 4,3 SAY 'Name: ' GET name PICTURE '@!'
@ 5,3 SAY 'Code: ' GET code PICTURE '@R 99-99'
@ (3+3),3 SAY 'Amount: ' GET amount PICTURE '999.99'
@ 7,3 SAY 'Active: ' GET flag PICTURE 'Y'
@ 24,79 SAY '!'
READ
? 'Saved'
"#,
    );
    let mut session = dir.session();
    let frame = commands(&mut session, &["DO form"]);
    let rows = frame.render_text_lines();
    assert_eq!(rows.len(), 25);
    assert!(rows.iter().all(|row| row.chars().count() == 80));
    assert_eq!(&rows[1][2..10], "Customer");
    assert_eq!(&rows[4][3..9], "Name: ");
    assert_eq!(&rows[5][9..14], "  -  ");
    assert_eq!(&rows[6][11..17], "  0.00");
    assert_eq!(&rows[7][11..12], "N");
    assert_eq!(&rows[24][79..], "!");
    assert_eq!(frame.cursor(), (4, 9, true));

    let moved = replay(&mut session, "TEXT:alice\nTAB");
    assert_eq!(moved.cursor(), (5, 9, true));
    assert_eq!(&moved.render_text_lines()[4][9..14], "ALICE");
    let saved = replay(
        &mut session,
        "TEXT:12-34\nENTER\nTEXT:7.25\nDOWN\nTEXT:y\nENTER",
    );
    assert_rows(&saved, &["Saved"]);
    assert!(saved.render_snapshot().contains("Code: 12-34"));
    assert_rows(
        &commands(&mut session, &["? name + ':' + code", "? amount", "? flag"]),
        &["ALICE:1234", "7.25", ".T."],
    );
}

#[test]
fn read_updates_dbf_record_with_active_index_and_preserves_other_rows() {
    let dir = Workspace::new();
    dir.write("demo.dbf", DEMO);
    dir.write(
        "record.prg",
        r#"CLEAR
@ 2,2 SAY 'Name: ' GET NAME
@ 3,2 GET PRICE PICTURE '999.99'
@ 4,2 GET ACTIVE
@ 5,2 GET STAMP
READ
? 'Updated'
"#,
    );
    let mut session = dir.session();
    commands(
        &mut session,
        &["USE demo", "INDEX ON NAME TO by_name", "GO 1", "DO record"],
    );
    let result = replay(
        &mut session,
        "TEXT:ÉCLAIR\nENTER\nTEXT:14.50\nENTER\nTEXT:f\nENTER\nTEXT:12/31/86\nCTRL+W",
    );
    assert_rows(&result, &["Updated"]);
    let bytes = fs::read(dir.0.join("demo.dbf")).unwrap();
    let table = Table::parse(&bytes).unwrap();
    assert_eq!(
        table.record(1).unwrap().values().collect::<Vec<_>>(),
        [b"\x90CLAIR  ".as_slice(), b" 14.50", b"F", b"19861231"],
    );
    let original = Table::parse(DEMO).unwrap();
    for number in 2..=3 {
        let actual = table.record(number).unwrap();
        let prior = original.record(number).unwrap();
        assert_eq!(actual.deleted(), prior.deleted());
        assert!(actual.values().eq(prior.values()));
    }
    let mut reopened = dir.session();
    assert_rows(
        &commands(
            &mut reopened,
            &["USE demo INDEX by_name", "SEEK 'ÉCLAIR'", "? RECNO()"],
        ),
        &["Record: 1", "1"],
    );
}

#[test]
fn allows_read_correction_and_cancel_without_applying_pending_edits() {
    let dir = Workspace::new();
    dir.write("demo.dbf", DEMO);
    dir.write(
        "check.prg",
        r#"CLEAR
@ 1,1 GET NAME
@ 2,1 GET STAMP
READ
? 'Resumed'
"#,
    );
    let mut session = dir.session();
    commands(&mut session, &["USE demo", "DO check"]);
    let invalid = replay(&mut session, "TEXT:WRONG\nENTER\nTEXT:02/31/85\nENTER");
    assert_rows(&invalid, &["Invalid GET value"]);
    assert_eq!(invalid.cursor().0, 2);
    assert!(!invalid.render_snapshot().contains("Resumed"));
    assert_eq!(fs::read(dir.0.join("demo.dbf")).unwrap(), DEMO);
    let cancelled = replay(&mut session, "ESC");
    assert_rows(&cancelled, &[" ALPHA", " 01/02/85", "Resumed"]);
    assert_eq!(fs::read(dir.0.join("demo.dbf")).unwrap(), DEMO);
    commands(&mut session, &["DO check"]);
    let corrected = replay(
        &mut session,
        "DOWN\nTEXT:02/31/85\nENTER\nHOME\nTEXT:02/28/85\nENTER",
    );
    assert_rows(&corrected, &["Resumed"]);
    let bytes = fs::read(dir.0.join("demo.dbf")).unwrap();
    assert_eq!(
        Table::parse(&bytes)
            .unwrap()
            .record(1)
            .unwrap()
            .values()
            .last(),
        Some(b"19850228".as_slice())
    );
}

#[test]
fn stale_dbf_prevents_read_from_publishing_any_pending_values() {
    let dir = Workspace::new();
    dir.write("demo.dbf", DEMO);
    dir.write(
        "atomic.prg",
        "CLEAR\nPUBLIC entry\nSTORE 'OLD' TO entry\n@ 2,2 GET entry\n@ 3,2 GET NAME\nREAD\n? 'Unexpected'",
    );
    let mut session = dir.session();
    commands(&mut session, &["USE demo", "DO atomic"]);
    let mut changed = DEMO.to_vec();
    changed[1] = 86;
    dir.write("demo.dbf", &changed);
    let frame = replay(&mut session, "TEXT:NEW\nENTER\nTEXT:CHANGE\nCTRL+W");
    assert_rows(&frame, &["atomic.prg:6: File changed since it was opened"]);
    assert!(!frame.render_snapshot().contains("Unexpected"));
    assert_eq!(fs::read(dir.0.join("demo.dbf")).unwrap(), changed);
    assert_rows(&commands(&mut session, &["? entry"]), &["OLD"]);
}

#[test]
fn starts_a_program_with_arguments_and_form_keys_through_the_cli() {
    let dir = Workspace::new();
    dir.write(
        "entry.prg",
        "PARAMETERS header\nCLEAR\nSTORE '   ' TO input\n@ 2,4 SAY header GET input PICTURE '!!!'\nREAD\n? input\nQUIT",
    );
    dir.write("form.keys", "TEXT:abc\nENTER\n");
    let output = Command::new(env!("CARGO_BIN_EXE_heritage-dbase"))
        .args(["run", "entry.prg", "--with", "'Code: '", "--dir"])
        .arg(&dir.0)
        .arg("--headless-keys")
        .arg(dir.0.join("form.keys"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("    Code: ABC"));
    assert!(stdout.lines().any(|line| line.trim_end() == "ABC"));
}

#[test]
fn rejects_new_dbase3_commands_in_the_dbase2_profile() {
    let dir = Workspace::new();
    let mut session = Session::with_profile(dir.0.clone(), Profile::Dbase2);
    for command in [
        "DO main WITH 1",
        "SET PROCEDURE TO",
        "PARAMETERS value",
        "RETURN TO MASTER",
        "PRIVATE ALL",
        "PUBLIC value",
        "RELEASE ALL",
        "@ 1,1 SAY 'Row'",
        "READ",
    ] {
        assert_rows(
            &commands(&mut session, &["CLEAR", command]),
            &["Command unavailable in the dBASE II profile"],
        );
    }
}

# Testing

Run from the repository root with the pinned Rust toolchain.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests exercise byte preservation, ordered active and deleted records, malformed table data, and the command-line output. [Fixture provenance](fixtures/README.md)

The navigation cases cover physical record selection, filtering, boundary positions, invalid commands, and the checked-in script's trace. They provide implementation-only evidence for the [navigation profile](specs/dbase3-navigation.md).

## Dot-prompt replay

```sh
cargo test --locked --test session
cargo run --locked -- --headless-keys fixtures/dot-prompt.keys --dir fixtures
cargo run --locked -- run --profile dbase3 --dir fixtures
```

The scripted run opens `demo.dbf`, lists its physical rows, moves to the last record, prints `3`, and quits. The snapshot includes the final 80×25 screen and a cursor line with zero-based coordinates. The interactive command opens the same session in the terminal.

Session tests cover line editing and history, the optional status line, DBF descriptors and field values, deletion filtering, lookup and count, `GO 0` and EOF recovery, unknown commands, and exit by `QUIT` or Ctrl+C. They use the checked-in synthetic DBF and provide `implemented-unverified` evidence for the DOS dBASE III 1.00 prompt. [Fixture provenance](fixtures/README.md)

## DBF writes, NDX and PRGs

```sh
cargo test --locked --test writes
cargo test --locked --lib
mkdir -p target/write-demo
cargo run --locked -- run --profile dbase3 --dir target/write-demo
```

Follow the interactive walkthrough to create a table, write two records, mark and pack one record, create the index, and run a saved program. [Create, edit and index a table](README.md#create-edit-and-index-a-table)

The headless tests use the same 80×25 session as the terminal. They check `CREATE`, `APPEND`, `EDIT`, `BROWSE`, `DELETE`, `RECALL`, `REPLACE`, `PACK`, `INDEX ON`, `SEEK`, `MODIFY COMMAND`, `DO` and `QUIT`. A new session reopens the files and checks physical bytes, deletion flags, packed record numbers and indexed order. Unit tests cover CP437, numeric precision and dates, descriptor validation, numeric NDX branch pages, and corrupt or stale index files.

These synthetic runs provide `implemented-unverified` evidence for the DOS dBASE III 1.00 workflow. Reference verification of the interactive screens and NDX interoperability remains pending. [Conformance and CI plan](https://github.com/heritageware/foundation/blob/main/CONFORMANCE.md)

## Stage 2D

```sh
cargo test --locked --test stage2d
cargo test --locked --lib
```

| Target | Synthetic coverage |
| --- | --- |
| DOS dBASE III 1.00 memo tables | Create a DBF/DBT pair, append and edit CP437 memo text, insert a CRLF, replace and display memos, and compact and reopen the pair. Verify the little-endian DBT block header, a terminator spanning two blocks, blank and malformed pointers, stale and missing companions, and rollback after a failed DBF replacement. |
| DOS dBASE III 1.00 work areas | Open two tables, select by number, letter and alias, query across areas, resume an area's `LOCATE`, and exercise qualified columns, status and updates. |
| DOS dBASE III 1.00 ASSIST | Verify the 80×25 menu, choose a database file, run the real `LIST` command, and return to the dot prompt. Verify F2 entry and Quit ASSIST. |
| DOS dBASE II `0x02` | Exercise the real CLI with a headless create, append, edit, browse, list, structure, mark, recall, pack and reopen. Check the eight-byte header, 16-byte descriptors, record data at offset 520 and EOF bytes. Unit cases parse zero padding and a full 32-field region. |

For interactive testing, follow the [memo and work area walkthroughs](README.md#dbase-iii-memos-and-work-areas), the [ASSIST walkthrough](README.md#dbase-iii-assist), and the [DOS dBASE II walkthrough](README.md#dos-dbase-ii).

These cases provide `implemented-unverified` evidence. Original menu fidelity, bidirectional compatibility with DOS programs, and recovery after process termination between file replacements remain unverified. See the [remaining limits](README.md#remaining-limits).

## Stage 3E

```sh
cargo test --locked --test stage3e
cargo test --locked --lib session::command::tests
cargo test --locked --lib session::report::tests
cargo test --locked --test stage2d
```

| Target | Synthetic coverage |
| --- | --- |
| DOS dBASE III 1.00 relations | Builds a numeric NDX for a synthetic child DBF, attaches it with `USE CUSTOMERS INDEX BYID`, and verifies `LIST`, `DISPLAY`, `?`, navigation, `SEEK`, `LOCATE` and `CONTINUE`. Tests cover active status, unmatched keys and EOF, physical record numbers, chains, cycle rejection and clearing a relation. |
| DOS dBASE III 1.00 reports | Replays `CREATE REPORT` and `MODIFY REPORT` in the 80×25 editor, exercises Ctrl+W and Esc, and checks exact CP437 report bytes, headings, index order, deletion filtering, related columns, totals, `FOR`, `PLAIN` and `NOEJECT`. Checks screen page advancement and preservation of an existing export when a filter fails. |
| DOS dBASE III 1.00 ASSIST and DOS dBASE II | Runs both report menu actions through ASSIST. Verifies that the dBASE II command dispatcher rejects the dBASE III additions and that the existing dBASE II CLI round trip still passes. |

The tests generate independently authored order and customer records in temporary directories. They provide `implemented-unverified` evidence. Follow the interactive [relations and reports walkthrough](README.md#dbase-iii-relations-and-reports) to reproduce the workflow. The original DOS report definition format, screen behavior and printer output require separate verification. [Remaining limits](README.md#remaining-limits)

## Stage 4E

```sh
cargo test --locked --test stage4e
cargo test --locked --test stage3e
```

The Stage 4E suite exercises the live `dbase3` prompt with synthetic fixtures. It checks every added function, CP437 character positions, numeric and date errors, case-insensitive variables, input and PRG resumption, indexed literal searches, and filters in ordered scans and related work areas. Data tests check aggregate scopes and conditions, DBF projections and sorting, exact SDF and delimited bytes, rejection of malformed imports, and DBF, DBT and NDX state after `ZAP` and reopening.

These tests provide `implemented-unverified` evidence for the dBASE III Plus-style syntax added to the DOS dBASE III session. [Functions and data commands](README.md#dbase-iii-functions-and-data-commands)

## Stage 5H

```sh
cargo test --locked --lib session::label
cargo test --locked --test stage5h
```

The binary codec tests use independently authored `.LBL` bytes based on the published layout. The headless DOS dBASE III 1.00 tests exercise label editing and cancellation, CP437 multi-column output and sample repetition, scoped scans, empty DBF and DBT schema copies, atomic batch updates, session settings, and seeking through an active NDX after `PACK` and reopening. All test inputs are generated in the suite. This provides specification-derived layout evidence and implementation-only workflow evidence. [Published LBL layout](https://www.clicketyclick.dk/databases/xbase/format/lbl.html)

## Stage 7E

```sh
cargo test --locked --test stage7e
```

The headless suite exercises nested branches and loops, bounded calls, procedure lookup, parameter passing, variable scope and cleanup, file and line errors, and workspace path containment. Form tests check exact screen positions and cursor movement, picture input, invalid dates and cancellation, and DBF and NDX persistence after reopening. The CLI test starts a PRG with arguments and supplies `READ` input through a key script. The tests generate PRGs and copy the synthetic DBF fixture.

The suite provides `implemented-unverified` evidence for the dBASE III Plus-style programming workflow in the `dbase3` session. [Command files and forms](README.md#dbase-iii-command-files-and-forms) · [dBASE III Plus Advanced, lesson 13](https://archive.org/details/micro_IA41153304_0046)

## Stage 8E

```sh
cargo test --locked --test stage8e
cargo test --locked --lib session::command::tests
```

The scripted 80×25 sessions cover indexed `BROWSE` with field projection, filters, deletion visibility, paging, `NOAPPEND`, and `NOFOLLOW`. They verify typed character, numeric, logical and date values, scoped `EDIT` and `CHANGE`, repeated `APPEND`, deletion marks, cancellation, and index lookups after reopening. Invalid field data and a stale active NDX exercise save failures and retry. The tests generate their own tables and provide `implemented-unverified` workflow evidence for the `dbase3` session. [Create, edit and index a table](README.md#create-edit-and-index-a-table)

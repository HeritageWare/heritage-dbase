# HeritageWare dBASE

Native read-only DBF tooling and an 80×25 dot prompt targeting DOS dBASE III 1.00.

The executable reads non-memo, fixed-width DBF tables with file marker `0x03`. The interactive screen and commands are v0.1 and have `implemented-unverified` evidence from scripted sessions with synthetic tables. The DBF layout is specification-derived. [Format profile](specs/dbase3-dbf.md)

## Quick start

Install Rust 1.99.1 with rustup and place `heritage-dos-console` alongside this repository. Run the examples from this repository's root. [rustup](https://rustup.rs/)

### Interactive dot prompt

```sh
cargo run --locked --
cargo run --locked -- run --profile dbase3 --dir fixtures
cargo run --locked -- --profile dbase3 --dir fixtures
```

In the second or third example, enter these commands at the dot prompt.

```text
USE DEMO
LIST
DISPLAY STRUCTURE
SET STATUS ON
GO BOTTOM
? RECNO()
QUIT
```

Use Left, Right, Home, End, Backspace, and Delete to edit and Up or Down to recall recent commands. Enter runs the command. `QUIT` and Ctrl+C restore the terminal.

| Command | Behavior |
| --- | --- |
| `USE [table[.dbf]]` | Opens a table read-only or closes it when the name is omitted. Relative names start at `--dir` or the process working directory. Quote paths containing spaces. |
| `GO TOP`, `GO BOTTOM`, `GO n`, `GOTO n`, `SKIP [n]` | Uses the [navigation profile](specs/dbase3-navigation.md) for physical and relative movement. |
| `SET DELETED ON\|OFF` | Controls visibility during scans and relative navigation. The default is `OFF`. Physical record selection can still address a marked row. |
| `SET STATUS ON\|OFF`, `SET HEADING ON\|OFF` | Toggles the bottom status line and record column headings. Their defaults are `OFF` and `ON`, respectively. |
| `LIST [OFF] [FOR expr]` | Lists matching visible rows in physical order and ends at EOF. `OFF` suppresses record numbers. Asterisk markers identify deleted rows. |
| `DISPLAY [ALL\|NEXT n\|RECORD n] [OFF]` | Shows the current row by default. `ALL` scans the table, `NEXT n` starts at the cursor and shows up to `n` visible rows, and `RECORD n` selects one physical row. |
| `DISPLAY STRUCTURE`, `LIST STRUCTURE`, `DISPLAY STATUS` | Shows the DBF descriptors or the current work area, table, cursor flags, and session settings. |
| `LOCATE FOR expr`, `CONTINUE`, `COUNT [FOR expr]` | Searches visible records from the top, continues after the current record, or counts visible matches without moving the cursor. |
| `? expr` | Prints an expression result. |
| `DIR`, `CLEAR`, `HELP`, `QUIT` | Lists local DBF sizes and record counts, clears the screen, shows command help, or exits. |

Keywords are case-insensitive. Longer keywords accept familiar four-letter forms such as `DISP STRU`, `SET DELE ON`, and `CONT`. Expressions accept fields, quoted strings, decimal numbers, `.T.` and `.F.`, parentheses, arithmetic, comparisons, and `.AND.`, `.OR.`, and `.NOT.`. The supported functions are `RECNO()`, `RECCOUNT()`, `BOF()`, `EOF()`, `DELETED()`, `TRIM()`, `UPPER()`, and `LOWER()`. Text comparisons are case-sensitive and ignore right padding.

The headless mode replays UTF-8 keys through the same session and prints 25 rows of 80 characters plus the final cursor position and visibility. Each script line names a key or supplies text after `TEXT:`.

```sh
cargo run --locked -- --headless-keys fixtures/dot-prompt.keys --profile dbase3 --dir fixtures
```

The v0.1 prompt supports one work area and read-only DBF `0x03` tables in CP437. `CREATE`, `APPEND`, `EDIT`, `BROWSE`, `PACK`, `INDEX`, NDX indexes, DBT memos, pagination, and general PRG execution are outside this baseline. dBASE II DOS, dBASE II CP/M, and dBASE III Plus are separate profiles. Selecting `--profile dbase2` reports that the DOS profile is pending.

### Batch DBF tooling

```sh
cargo run --locked -- dbf inspect fixtures/demo.dbf
cargo run --locked -- dbf rows fixtures/demo.dbf
cargo run --locked -- dbf rows fixtures/demo.dbf --deleted on
cargo run --locked -- dbf navigate fixtures/demo.dbf fixtures/navigate.prg
cargo test --locked
```

`inspect` prints tab-separated file and field metadata. `rows` prints tab-separated records with one-based physical record numbers and a deletion flag. `--deleted on` hides marked rows while preserving physical record numbers. The default and `--deleted off` show every physical row. Field values retain padding. Backslashes are written as `\\`, and bytes outside printable ASCII are written as `\xNN`.

`navigate` runs a small command script against one open table and prints each resulting record position. Add `--cursor` to include the virtual record number at EOF and the BOF, EOF, and deletion flags. Its grammar is documented in the [navigation profile](specs/dbase3-navigation.md).

This project is independent of the original vendors. Product names identify historical compatibility targets. See the [Foundation roadmap](https://github.com/heritageware/foundation/blob/main/ROADMAP.md) and the [compatibility policy](https://github.com/heritageware/foundation/blob/main/COMPATIBILITY.md).

## License

Original source code, build configuration, and executable examples are licensed under [Apache-2.0](LICENSE). Original prose documentation is licensed under [CC BY 4.0](LICENSE-DOCS). Third-party material retains its own terms.

# HeritageWare dBASE

Native DBF tooling and an 80×25 dot prompt targeting DOS dBASE III 1.00.

The executable reads and writes non-memo, fixed-width DBF tables with file marker `0x03`. The interactive commands have `implemented-unverified` evidence from scripted CP437 sessions with synthetic tables. The DBF layout is specification-derived. [Format profile](specs/dbase3-dbf.md)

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
| `USE [table[.dbf] [INDEX file[.ndx]]]` | Opens a table and optionally attaches an existing index. Omit the table name to close the work area. Relative names start at `--dir` or the process working directory. Quote paths containing spaces. |
| `GO TOP`, `GO BOTTOM`, `GO n`, `GOTO n`, `SKIP [n]` | Moves by the active index for `TOP`, `BOTTOM` and `SKIP`. A record number always selects a physical row. See the [navigation profile](specs/dbase3-navigation.md) for unindexed movement. |
| `SET DELETED ON\|OFF` | Controls visibility during scans and relative navigation. The default is `OFF`. Physical record selection can still address a marked row. |
| `SET STATUS ON\|OFF`, `SET HEADING ON\|OFF` | Toggles the bottom status line and record column headings. Their defaults are `OFF` and `ON`, respectively. |
| `LIST [OFF] [FOR expr]` | Lists matching visible rows in the active order and ends at EOF. `OFF` suppresses record numbers. Asterisk markers identify deleted rows. |
| `DISPLAY [ALL\|NEXT n\|RECORD n] [OFF]` | Shows the current row by default. `ALL` scans the table, `NEXT n` starts at the cursor and shows up to `n` visible rows, and `RECORD n` selects one physical row. |
| `DISPLAY STRUCTURE`, `LIST STRUCTURE`, `DISPLAY STATUS` | Shows the DBF descriptors or the current work area, table, cursor flags, and session settings. |
| `LOCATE FOR expr`, `CONTINUE`, `COUNT [FOR expr]` | Searches visible records from the top, continues after the current record, or counts visible matches without moving the cursor. |
| `CREATE table` | Opens the structure editor. Enter a field name, type (`C`, `N`, `L` or `D`), width and decimal places. An empty field name or Ctrl+W creates and opens the DBF. Esc cancels. |
| `APPEND [BLANK]`, `EDIT [n]` | Opens a record form to add a row or edit the current or specified physical row. Enter, Tab and Up/Down select fields. PgUp/PgDn in `EDIT` select records. Ctrl+W saves and Esc discards the edits. `APPEND BLANK` writes a record of spaces immediately. |
| `BROWSE` | Shows a grid in the active order. Move with the arrows and PgUp/PgDn. Type to replace the selected field or use Shift+Left/Right to move within its value. Ctrl+T toggles the deletion mark. Ctrl+W saves and exits, and Esc discards pending edits. |
| `DELETE [RECORD n\|ALL\|FOR expr]`, `RECALL [RECORD n\|ALL\|FOR expr]` | Sets or clears a deletion mark. The default scope is the current record. `RECALL` can reach marked rows with `SET DELETED ON`. |
| `REPLACE field WITH expr [FOR expr]` | Writes the expression result to the current record or to visible records matching the filter. Enter dates as `YYYYMMDD` in a form or use a quoted date with `REPLACE`. |
| `PACK` | Removes marked records, renumbers surviving records and rebuilds the active index. |
| `INDEX ON expr TO file[.ndx]`, `SET INDEX TO [file[.ndx]]` | Creates and activates an NDX index or attaches an existing one. Omit the filename from `SET INDEX TO` to return to physical order. |
| `SEEK expr`, `? expr` | Seeks a numeric key or character prefix in the active index, or prints an expression result. `FOUND()` reports the result of the last `SEEK`, `LOCATE` or `CONTINUE`. |
| `MODIFY COMMAND file[.prg]`, `DO file[.prg]` | Edits and runs a PRG. Use arrows, Enter and Backspace to edit, Ctrl+W to save as CP437 with DOS line endings, or Esc to cancel. |
| `DIR`, `CLEAR`, `HELP`, `QUIT` | Lists local DBF sizes and record counts, clears the screen, shows command help, or exits. |

Keywords are case-insensitive. Longer keywords accept familiar four-letter forms such as `DISP STRU`, `SET DELE ON`, and `CONT`. Expressions accept fields, quoted strings, decimal numbers, `.T.` and `.F.`, parentheses, arithmetic, comparisons, and `.AND.`, `.OR.`, and `.NOT.`. The supported functions are `RECNO()`, `RECCOUNT()`, `BOF()`, `EOF()`, `DELETED()`, `FOUND()`, `TRIM()`, `UPPER()`, and `LOWER()`. Text comparisons are case-sensitive and ignore right padding. `+` concatenates two character values.

The headless mode replays UTF-8 keys through the same session and prints 25 rows of 80 characters plus the final cursor position and visibility. Each script line names a key or supplies text after `TEXT:`.

```sh
cargo run --locked -- --headless-keys fixtures/dot-prompt.keys --profile dbase3 --dir fixtures
```

### Create, edit and index a table

Start in a fresh directory inside the checkout.

```sh
mkdir -p target/write-demo
cargo run --locked -- run --profile dbase3 --dir target/write-demo
```

1. Enter `CREATE STOCK`. Type `NAME`, `C`, and `12`, pressing Enter after each value. Press Enter to accept the empty decimal count. Enter a second field with `PRICE`, `N`, `8`, and `2`, then press Ctrl+W to save.
2. Enter `APPEND`. Type `PENCIL`, press Tab, type `1.25`, and press Ctrl+W. Repeat `APPEND` for `ERASER` at `0.75`.
3. Enter `GO TOP`, then `BROWSE`. Press Ctrl+T to mark `PENCIL` and Ctrl+W to save. Enter `PACK` to remove that row.

Run these commands to create an index and find the remaining row.

```text
INDEX ON UPPER(NAME) TO BYNAME
SEEK 'ERASER'
? FOUND()
```

Enter `MODIFY COMMAND SHOWSTOCK`, type these lines, and press Ctrl+W.

```text
GO TOP
DO WHILE .NOT. EOF()
    IF PRICE < 1
        ? NAME
    ENDIF
    SKIP
ENDDO
```

Enter `DO SHOWSTOCK` to print `ERASER`. Enter `QUIT`, start another session in the same directory, and run `USE STOCK INDEX BYNAME` followed by `LIST` to see the persisted row in index order.

### B-P2 limits

The prompt supports one work area, one active non-unique NDX with character or numeric keys, and DBF `0x03` with CP437 character, numeric, logical, and date fields. Mutations rebuild the attached NDX. The two files are replaced individually. After an interruption between replacements, open the DBF and regenerate the index with `INDEX ON` if the saved index is stale. The NDX layout uses 512-byte pages and has synthetic byte-level tests. [Published NDX layout](https://www.clicketyclick.dk/databases/xbase/format/ndx.html)

PRGs use the dot-prompt command set with nested `IF` / `ELSE` / `ENDIF` and `DO WHILE` / `ENDDO`. Execution stops at the first error and reports the file and line. Limits are 1 MiB per PRG, 16 nested programs and 100,000 instructions per invocation.

DBT memos, `ASSIST`, general PRG language features, dBASE II DOS, dBASE II CP/M, and dBASE III Plus are outside this stage. Selecting `--profile dbase2` reports that the DOS profile is pending. Reference verification of the DOS dBASE III 1.00 editor screens and NDX interoperability remains pending.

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

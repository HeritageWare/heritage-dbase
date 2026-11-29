# HeritageWare dBASE

Native DBF tooling and an 80×25 dot prompt targeting DOS dBASE III 1.00 and DOS dBASE II.

The dBASE III profile reads and writes fixed-width DBF tables with marker `0x03` and memo tables with marker `0x83` and a `.dbt` sidecar. The dBASE II profile reads and writes fixed-width DBF tables with marker `0x02`. Stage 2D has `implemented-unverified` evidence from scripted CP437 sessions and synthetic byte-level tests. The original non-memo dBASE III layout is specification-derived. [Non-memo format profile](specs/dbase3-dbf.md)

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
| `SELECT n\|A..J\|alias` | Selects one of ten dBASE III work areas by number, work area letter or open table alias. |
| `USE [table[.dbf] [INDEX file[.ndx]]]` | Opens a table and optionally attaches an existing index. Omit the table name to close the work area. Relative names start at `--dir` or the process working directory. Quote paths containing spaces. |
| `GO TOP`, `GO BOTTOM`, `GO n`, `GOTO n`, `SKIP [n]` | Moves by the active index for `TOP`, `BOTTOM` and `SKIP`. A record number always selects a physical row. See the [navigation profile](specs/dbase3-navigation.md) for unindexed movement. |
| `SET DELETED ON\|OFF` | Controls visibility during scans and relative navigation. The default is `OFF`. Physical record selection can still address a marked row. |
| `SET STATUS ON\|OFF`, `SET HEADING ON\|OFF` | Toggles the bottom status line and record column headings. Their defaults are `OFF` and `ON`, respectively. |
| `LIST [columns] [OFF] [FOR expr]` | Lists matching visible rows in the active order and ends at EOF. `OFF` suppresses record numbers. Asterisks mark deleted rows. |
| `DISPLAY [ALL\|NEXT n\|RECORD n] [columns] [OFF] [FOR expr]` | Shows the current row by default. `ALL` scans the table, `NEXT n` starts at the cursor and shows up to `n` visible rows, and `RECORD n` selects one physical row. |
| `DISPLAY STRUCTURE`, `LIST STRUCTURE`, `DISPLAY STATUS [area]` | Shows the DBF descriptors or the table, alias, cursor flags and settings for the selected or named work area. |
| `LOCATE FOR expr`, `CONTINUE`, `COUNT [FOR expr]` | Searches visible records from the top, continues after the current record, or counts visible matches without moving the cursor. |
| `CREATE table` | Opens the structure editor. Enter a field name, type (`C`, `N`, `L`, `D` or `M`), width and decimal places. An empty field name or Ctrl+W creates and opens the DBF. Esc cancels. |
| `APPEND [BLANK]`, `EDIT [n]` | Opens a record form to add a row or edit the current or specified physical row. Enter, Tab and Up/Down select fields. PgUp/PgDn in `EDIT` select records. Ctrl+W saves and Esc discards the edits. `APPEND BLANK` writes a record of spaces immediately. |
| `BROWSE` | Shows a grid in the active order. Move with the arrows and PgUp/PgDn. Type to replace the selected field or use Shift+Left/Right to move within its value. Ctrl+T toggles the deletion mark. Ctrl+W saves and exits, and Esc discards pending edits. |
| `DELETE [RECORD n\|ALL\|FOR expr]`, `RECALL [RECORD n\|ALL\|FOR expr]` | Sets or clears a deletion mark. The default scope is the current record. `RECALL` can reach marked rows with `SET DELETED ON`. |
| `REPLACE field WITH expr [FOR expr]` | Writes the expression result to the current record or to visible records matching the filter. Enter dates as `YYYYMMDD` in a form or use a quoted date with `REPLACE`. |
| `PACK` | Removes marked records, renumbers surviving records, compacts DBT memo blocks and rebuilds the active index. |
| `INDEX ON expr TO file[.ndx]`, `SET INDEX TO [file[.ndx]]` | Creates and activates an NDX index or attaches an existing one. Omit the filename from `SET INDEX TO` to return to physical order. |
| `SEEK expr`, `? expr` | Seeks a numeric key or character prefix in the active index, or prints an expression result. `FOUND()` reports the result of the last `SEEK`, `LOCATE` or `CONTINUE`. |
| `MODIFY COMMAND file[.prg]`, `DO file[.prg]` | Edits and runs a PRG. Use arrows, Enter and Backspace to edit, Ctrl+W to save as CP437 with DOS line endings, or Esc to cancel. |
| `ASSIST` or F2 | Opens the dBASE III pull-down menu. Esc returns to the dot prompt. |
| `DIR`, `CLEAR`, `HELP`, `QUIT` | Lists local DBF sizes and record counts, clears the screen, shows command help, or exits. |

Keywords are case-insensitive. Longer keywords accept familiar four-letter forms such as `DISP STRU`, `SET DELE ON`, and `CONT`. Expressions accept fields, quoted strings, decimal numbers, `.T.` and `.F.`, parentheses, arithmetic, comparisons, and `.AND.`, `.OR.`, and `.NOT.`. The supported functions are `RECNO()`, `RECCOUNT()`, `BOF()`, `EOF()`, `DELETED()`, `FOUND()`, `ALIAS()`, `TRIM()`, `UPPER()`, and `LOWER()`. Text comparisons are case-sensitive and ignore right padding. `+` concatenates two character values.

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

### dBASE III memos and work areas

Use a fresh directory for write examples.

```sh
mkdir -p target/stage2d-demo
cargo run --locked -- --profile dbase3 --dir target/stage2d-demo
```

Enter `CREATE NOTES`. Define a field `NAME` with type `C` and width `12`, then define `NOTE` with type `M` and the default width of 10. Save with Ctrl+W. Enter `APPEND`, type a name, press Tab, and type the memo. Ctrl+N inserts a DOS line break in the selected memo field. Ctrl+W saves both files. Use `EDIT` to change the memo in the same form.

```text
? NOTE
REPLACE NOTE WITH 'Updated memo'
DISPLAY NOTE
LIST NOTE
DISPLAY STRUCTURE
PACK
USE
USE NOTES
? NOTE
```

The DBF stores right-aligned ASCII decimal block pointers in 10-byte memo fields. The companion DBT uses 512-byte blocks, a little-endian 32-bit next-free-block value at the start of block 0, and a pair of `0x1A` bytes after each memo. Memo text is CP437. Each DBT is limited to 64 MiB, and the inline editor accepts up to 65,535 characters per memo.

Each open work area keeps its own record cursor, `LOCATE` state and active index. `USE` without a name closes the selected area. `ALIAS()` returns the selected table's filename stem in uppercase, or an empty string for a closed area. The letters `A`–`J` refer to areas 1–10. Other alias selectors are case-insensitive. A table path or alias can be open in only one work area at a time.

After creating a second table named `ORDERS` with a `NAME` field and appending a record, try these commands.

```text
SELECT 1
USE NOTES
SELECT 2
USE ORDERS
? A->NAME
DISPLAY A->NAME, ORDERS->NAME
LOCATE FOR NAME = A->NAME
DISPLAY STATUS A
SELECT 1
? ALIAS()
```

`LIST` and `DISPLAY` accept comma-separated expressions as columns. A qualified field in the area being scanned uses the current scan record. A qualified field from another area uses that area's cursor. A qualified `REPLACE` target updates its named area and evaluates its expressions in that area.

### dBASE III ASSIST

```sh
cargo run --locked -- --profile dbase3 --dir fixtures
```

Enter `ASSIST` or press F2. Press Enter under **Set Up** → **Database file**, type `demo`, then press Enter. Press Right four times to reach **Retrieve**, then Enter to run **List**. Esc returns to the dot prompt with the same table and cursor. Left and Right select categories, Up and Down select items, and Enter runs the command or prompts for its operands.

The menu bar contains **Set Up**, **Create**, **Update**, **Position**, **Retrieve**, **Organize**, **Modify**, and **Tools**. It offers database open and create, Append, Edit, Browse, Locate, Go top, Go bottom, List, Display, Index, Pack, Command file, Directory and Quit ASSIST. Actions use the dot-prompt dispatcher and its normal editors.

### DOS dBASE II

```sh
mkdir -p target/dbase2-demo
cargo run --locked -- --profile dbase2 --dir target/dbase2-demo
```

Enter `CREATE PRODUCE`. Define `NAME` as a `C` field with width `12`, then press Ctrl+W. Enter `APPEND`, type `APPLE`, and press Ctrl+W. Try `LIST`, `DISPLAY STRUCTURE`, `GO TOP`, `DELETE`, `RECALL`, `DELETE` again, `PACK`, and `QUIT`. Use `USE PRODUCE` to reopen the table in a new session. The profile also supports `EDIT`, `BROWSE`, `DISPLAY`, `SKIP`, `?`, and `CLEAR`.

```sh
cargo run --locked -- dbf inspect --profile dbase2 target/dbase2-demo/produce.dbf
cargo run --locked -- --headless-keys path/to/commands.keys --profile dbase2 --dir target/dbase2-demo
```

The dBASE II header uses marker `0x02`, a 16-bit little-endian record count, update date bytes in month/day/year order, and a 16-bit little-endian record width. A 512-byte descriptor region follows the eight-byte header. It holds up to 32 descriptors of 16 bytes each for `C`, `N` and `L` fields. Physical records start at byte 520, and writes end with `0x1A`. The maximum record count is 65,535.

### Remaining limits

The DOS dBASE II profile uses a single work area with `C`, `N` and `L` fields. NDX, DBT, the command-file editor and ASSIST are available in the dBASE III profile. The dBASE III profile supports one active non-unique NDX per work area with character or numeric keys. DBF, DBT and active NDX writes stage and sync each file before replacing it. When a replacement fails, the session attempts to restore already replaced sidecars. A process or system interruption between file replacements can leave the files out of sync. [Published NDX layout](https://www.clicketyclick.dk/databases/xbase/format/ndx.html)

PRGs use the dot-prompt command set with nested `IF` / `ELSE` / `ENDIF` and `DO WHILE` / `ENDDO`. Execution stops at the first error and reports the file and line. Limits are 1 MiB per PRG, 16 nested programs and 100,000 instructions per invocation.

dBASE II CP/M, dBASE III Plus, other memo formats, and general PRG language features remain outside these profiles. Interactive screen fidelity and bidirectional file interoperability with the original DOS programs remain unverified.

### Batch DBF tooling

```sh
cargo run --locked -- dbf inspect fixtures/demo.dbf
cargo run --locked -- dbf rows fixtures/demo.dbf
cargo run --locked -- dbf rows fixtures/demo.dbf --deleted on
cargo run --locked -- dbf navigate fixtures/demo.dbf fixtures/navigate.prg
cargo test --locked
```

`inspect` prints tab-separated file and field metadata. The default targets dBASE III. Use `--profile dbase2` to inspect a dBASE II table. `rows` prints tab-separated records with one-based physical record numbers and a deletion flag. `--deleted on` hides marked rows while preserving physical record numbers. The default and `--deleted off` show every physical row. Field values retain padding. Rows from a dBASE III memo table show the stored block pointer. Backslashes are written as `\\`, and bytes outside printable ASCII are written as `\xNN`.

`navigate` runs a small command script against one open table and prints each resulting record position. Add `--cursor` to include the virtual record number at EOF and the BOF, EOF, and deletion flags. Its grammar is documented in the [navigation profile](specs/dbase3-navigation.md).

This project is independent of the original vendors. Product names identify historical compatibility targets. See the [Foundation roadmap](https://github.com/heritageware/foundation/blob/main/ROADMAP.md) and the [compatibility policy](https://github.com/heritageware/foundation/blob/main/COMPATIBILITY.md).

## License

Original source code, build configuration, and executable examples are licensed under [Apache-2.0](LICENSE). Original prose documentation is licensed under [CC BY 4.0](LICENSE-DOCS). Third-party material retains its own terms.

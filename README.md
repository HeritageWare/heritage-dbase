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
| `SET EXACT ON\|OFF`, `SET SAFETY ON\|OFF` | Controls character comparisons and protection of existing DBF transfer destinations, label definitions and label text exports. The defaults are `OFF` and `ON`, respectively. |
| `LIST [columns] [OFF] [FOR expr]` | Lists matching visible rows in the active order and ends at EOF. `OFF` suppresses record numbers. Asterisks mark deleted rows. |
| `DISPLAY [ALL\|NEXT n\|RECORD n] [columns] [OFF] [FOR expr]` | Shows the current row by default. `ALL` scans the table, `NEXT n` starts at the cursor and shows up to `n` visible rows, and `RECORD n` selects one physical row. |
| `DISPLAY STRUCTURE`, `LIST STRUCTURE`, `DISPLAY STATUS [area]` | Shows the DBF descriptors or the table, alias, cursor flags and settings for the selected or named work area. |
| `LOCATE FOR expr`, `CONTINUE`, `COUNT [FOR expr]` | Searches visible records from the top, continues after the current record, or counts visible matches without moving the cursor. |
| `CREATE table` | Opens the structure editor. Enter a field name, type (`C`, `N`, `L`, `D` or `M`), width and decimal places. An empty field name or Ctrl+W creates and opens the DBF. Esc cancels. |
| `APPEND [BLANK]` | Opens a blank record form. Enter on the last field saves the row and starts another. Ctrl+W saves and exits. Esc or submitting an empty form ends entry. `APPEND BLANK` writes a record of spaces immediately. |
| `EDIT [RECORD n or scope]`, `CHANGE [FIELDS names] [scope] [FOR condition]` | Opens a single-record form. Tab, Shift+Tab and Up/Down select fields. PgUp/PgDn move between eligible records. Ctrl+U toggles the deletion mark, Ctrl+W saves and Esc discards pending edits. |
| `BROWSE [FIELDS names] [NOAPPEND] [NOFOLLOW]` | Shows an 80×25 grid in the active order and honors `SET DELETED` and `SET FILTER`. Use the arrows, Tab, Shift+Tab and PgUp/PgDn to move. Type to replace a field. Shift+Left/Right moves within its value. Ctrl+U toggles the deletion mark, Ctrl+W or Ctrl+End saves and Esc discards pending edits. |
| `DELETE [RECORD n\|ALL\|FOR expr]`, `RECALL [RECORD n\|ALL\|FOR expr]` | Sets or clears a deletion mark. The default scope is the current record. `RECALL` can reach marked rows with `SET DELETED ON`. |
| `REPLACE field WITH expr [FOR expr]` | Writes the expression result to the current record or to visible records matching the filter. Enter dates as `YYYYMMDD` in a form or use a quoted date with `REPLACE`. |
| `UPDATE ON key FROM alias REPLACE field WITH expr [, ...]` | Updates matching rows in the current work area from another open work area. Qualify source fields with `alias->field`. |
| `PACK` | Removes marked records, renumbers surviving records, compacts DBT memo blocks and rebuilds the active index. |
| `INDEX ON expr TO file[.ndx]`, `SET INDEX TO [file[.ndx]]` | Creates and activates an NDX index or attaches an existing one. Omit the filename from `SET INDEX TO` to return to physical order. |
| `SET RELATION TO [expr INTO alias]` | Links the current work area to an open child area. Enter `SET RELATION TO` to clear the link. `DISPLAY STATUS [area]` shows the active relation. |
| `SEEK expr`, `? expr` | Seeks a numeric key or character prefix in the active index, or prints an expression result. `FOUND()` reports the result of the last `SEEK`, `LOCATE` or `CONTINUE`. |
| `CREATE REPORT name`, `MODIFY REPORT name` | Opens the 80×25 report definition editor. Ctrl+W saves the `.frm` and Esc cancels. |
| `REPORT FORM name [HEADING text] [FOR expr] [PLAIN] [NOEJECT] [TO FILE file]` | Runs a saved report in the active work area with optional row filtering, heading override and text export. |
| `CREATE LABEL name`, `MODIFY LABEL name` | Opens the 80×25 label editor. Tab selects dimensions, remarks and line expressions. Ctrl+W saves the `.lbl` and Esc cancels. |
| `LABEL FORM name [scope] [FOR expr] [WHILE expr] [SAMPLE] [TO FILE file]` | Renders mailing labels to the screen or exports CP437 text with DOS line endings. |
| `MODIFY COMMAND file[.prg]`, `DO file[.prg] [WITH expressions]` | Edits and runs a PRG. Use arrows, Enter and Backspace to edit, Ctrl+W to save as CP437 with DOS line endings, or Esc to cancel. |
| `ASSIST` or F2 | Opens the dBASE III pull-down menu. Esc returns to the dot prompt. |
| `DIR`, `CLEAR`, `HELP`, `QUIT` | Lists local DBF sizes and record counts, clears the screen, shows command help, or exits. |

Keywords are case-insensitive. Longer keywords accept familiar four-letter forms such as `DISP STRU`, `SET DELE ON`, and `CONT`. Expressions accept fields, quoted strings, decimal numbers, `.T.` and `.F.`, parentheses, arithmetic, comparisons, and `.AND.`, `.OR.`, and `.NOT.`. Expressions also accept session variables and standard functions. Text comparisons are case-sensitive. With `SET EXACT OFF`, the right operand can match a prefix of the left operand. `SET EXACT ON` compares both strings after removing trailing spaces. `+` concatenates two character values.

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
2. Enter `APPEND`. Type `PENCIL`, press Tab, type `1.25`, and press Enter. In the next form, type `ERASER`, press Tab, type `0.75`, and press Ctrl+W to save and exit.
3. Enter `GO TOP`, then `BROWSE`. Press Ctrl+U to mark `PENCIL` and Ctrl+W to save. Enter `PACK` to remove that row.

Run these commands to create an index and find the remaining row.

```text
INDEX ON UPPER(NAME) TO BYNAME
SEEK 'ERASER'
? FOUND()
```

`BROWSE FIELDS PRICE, NAME NOAPPEND` shows the two columns in that order and limits movement to existing records. With appending enabled, press Down at the last row to edit a new record. `NOFOLLOW` leaves related work-area cursors at their prior positions when the grid closes. A marked record shows `Del` in the status line, and the current grid retains its row selection until you reopen it.

Use `EDIT RECORD 1` for a single physical row. `EDIT` and the legacy `EDIT n` open at the current or specified row and allow paging through records. `EDIT` and `CHANGE` also accept `ALL`, `REST`, and `NEXT n`. `CHANGE FIELDS PRICE ALL FOR PRICE < 1` opens a form limited to the `PRICE` field for each match. Record editing saves the DBF and rebuilds the active NDX together. Stage 8E has synthetic workflow coverage for the `dbase3` session. [Stage 8E tests](TESTING.md#stage-8e)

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

### dBASE III relations and reports

```sh
mkdir -p target/stage3e-demo
cargo run --locked -- --profile dbase3 --dir target/stage3e-demo
```

In a fresh working directory, create `CUSTOMERS` with `ID` (`N`, width 2, decimal places 0) and `NAME` (`C`, width 8). Append the rows `2, BETA` and `1, ALPHA` in that order, then run `INDEX ON ID TO BYID` followed by `USE` to close the table. Create `ORDERS` with `ORDERNO` (`N`, width 3, decimal places 0), `CUSTID` (`N`, width 2, decimal places 0), and `AMOUNT` (`N`, width 6, decimal places 2). Append `101, 2, 5.50`, `102, 1, 10.25`, and `103, 9, 2.00`.

```text
SELECT 1
USE ORDERS
SELECT 2
USE CUSTOMERS INDEX BYID
SELECT 1
SET RELATION TO CUSTID INTO CUSTOMERS
DISPLAY STATUS
LIST ORDERNO, CUSTOMERS->NAME
GO 3
SELECT 2
? EOF()
SELECT 1
```

The list shows `BETA` for order 101, `ALPHA` for 102, and a blank name for 103. The EOF check prints `.T.`. An unmatched child supplies empty text, numeric zero or `.F.` according to field type when read from the parent. An indexed relation uses the same numeric equality or character prefix lookup as `SEEK`. With no child index, a positive whole number is a physical record number. Navigation and scans resolve the relation in the parent record's context. `SET RELATION TO` clears the selected area's relation. Closing or replacing either table removes its relation.

Enter `CREATE REPORT SALES`. Type `Sales by customer` in **Page title** and press Tab. Enter each heading, expression, width and total flag below, pressing Tab after each entry. Press Ctrl+W to save. Use `MODIFY REPORT SALES` to reopen the definition.

| Column heading | Column expression | Width | Total? |
| --- | --- | --- | --- |
| Order | `ORDERNO` | 5 | N |
| Customer | `CUSTOMERS->NAME` | 8 | N |
| Amount | `AMOUNT` | 7 | Y |

```text
REPORT FORM SALES
REPORT FORM SALES HEADING 'Selected sales' FOR AMOUNT >= 5 NOEJECT TO FILE SALES.TXT
```

The first command opens a full-screen preview. Press Enter, Space or PgDn to advance and Esc to close. The second writes `SALES.TXT` atomically in the working directory with a total of `15.75`. File output uses CP437 and DOS line endings. Paginated reports show page numbers, the saved title or `HEADING`, and repeated column headers. `NOEJECT` suppresses the final form feed. `PLAIN` writes one continuous table with its column headers and totals. Reports honor the active index, `SET DELETED`, and relations. A successful report leaves the parent and its related areas at EOF.

### dBASE III functions and data commands

The dot prompt and PRGs share these expression functions.

| Category | Functions |
| --- | --- |
| Character | `SUBSTR`, `AT`, `LEFT`, `RIGHT`, `STR`, `VAL`, `LTRIM`, `RTRIM`, `TRIM`, `UPPER`, `LOWER`, `LEN`, `ASC`, `CHR`, `SPACE`, `REPLICATE`, `STUFF`, `TRANSFORM` |
| Numeric | `ABS`, `INT`, `ROUND`, `MAX`, `MIN`, `SQRT`, `MOD`, `EXP`, `LOG` |
| Date | `DATE`, `DTOC`, `CTOD`, `YEAR`, `MONTH`, `DAY`, `DOW`, `CDOW`, `CMONTH` |
| Logical and status | `IIF`, `FOUND`, `EOF`, `BOF`, `DELETED`, `RECNO`, `RECCOUNT`, `ALIAS`, `DBF`, `TYPE`, `FILE`, `ISALPHA`, `ISLOWER`, `ISUPPER` |

Character positions start at 1. `ASC` and `CHR` use CP437. `TRANSFORM` formats character, numeric and logical pictures. `DTOC(date)` returns `MM/DD/YY`, and `CTOD(text)` accepts month/day/year with two-digit years in the 1900s or an explicit four-digit year. `DATE()` uses the UTC calendar date. `TYPE('expression')` returns a type code such as `N` for numeric or `U` for undefined. `DBF()` returns the open filename and `FILE()` resolves relative names against the session directory.

| Command | Behavior |
| --- | --- |
| `SET FILTER TO [condition]` | Sets or clears the selected area's filter for relative navigation, listings, aggregates, searches with `LOCATE`, and reports. Explicit `GO n` selects a physical record. |
| `SUM \| AVERAGE [expressions] [scope] [FOR condition] [WHILE condition] [TO variables]` | Computes one result per comma-separated expression, or per numeric field by default. Use `ALL`, `REST`, `NEXT n` or `RECORD n`. `WHILE` stops at its first false condition and defaults to starting at the current record. |
| `COPY TO file [FIELDS names] [scope] [FOR condition] [TYPE ...]` | Writes a new DBF or text file. A DBF copy preserves deletion marks and copies selected memo fields into a new DBT. |
| `APPEND FROM file [FOR condition] [TYPE ...]` | Imports matching DBF fields by name or text fields in table order. `FOR` evaluates the incoming values in the destination schema. |
| `SORT TO file ON field [/A\|/D] [FOR condition]`, `ZAP` | Writes a new DBF sorted on one field, or removes every record from the active table and resets its DBT and active NDX. |
| `STORE expression TO variables`, `FIND literal` | Assigns one value to one or more comma-separated memory variables, or searches the active index with a literal. Use `M->name` when a field has the same name as a variable. |
| `WAIT [prompt] [TO variable]`, `ACCEPT [prompt] TO variable`, `INPUT [prompt] TO variable` | Reads one key, a line of literal text, or an expression. Headless key scripts supply the same input as the terminal, including when a PRG pauses for input. |

Transfer commands default to DBF. `TYPE SDF` uses fixed-width fields. `TYPE DELIMITED` uses comma separators and double-quoted character fields. `WITH 'x'` selects a different quote character and `WITH BLANK` selects an unquoted space separator. Text transfers use CP437 and DOS line endings and omit memo fields. Text paths without an extension default to `.txt`.

Stage 4E adds dBASE III Plus-style commands and functions to the `dbase3` session. Its coverage comes from synthetic tests. [Stage 4E tests](TESTING.md#stage-4e)

### dBASE III labels and schema transfer

Set the width, height, left margin, vertical line gap, horizontal space gap and number of labels across in `CREATE LABEL MAIL`. Enter one expression for each label line, such as `TRIM(NAME)` or `TRIM(CITY) + ', ' + STATE`, then press Ctrl+W. `LABEL FORM MAIL FOR STATE = 'CA' TO FILE MAIL.TXT` prints matching records in the active order. Use `ALL`, `REST`, `NEXT n` or `RECORD n` to select a scope. `SAMPLE` shows a band of asterisks. Press Y to repeat, N to continue or Esc to cancel. Screen output shows the first 80 columns of a band, and text exports include its full width.

`COPY STRUCTURE TO file [FIELDS names]` creates an empty DBF and an empty DBT if the selected schema includes memo fields. `UPDATE ON` matches same-named keys of the same type in both tables. Character keys compare their complete values after trimming trailing spaces. If multiple visible source rows match, the first in source order supplies the replacement values. Replacement expressions see the target row before the update and can reference the matching source row by alias.

The label codec follows the published 1,034-byte `.LBL` layout with CP437 text slots and little-endian dimensions. Stage 5H command behavior and screen fidelity for DOS dBASE III 1.00 have synthetic test coverage. Original DOS execution and label round-trips remain unverified. [Published LBL layout](https://www.clicketyclick.dk/databases/xbase/format/lbl.html) · [Stage 5H tests](TESTING.md#stage-5h)

### dBASE III command files and forms

Save this as `greet.prg` in the session directory.

```text
PARAMETERS heading
CLEAR
STORE SPACE(12) TO person
@ 2,4 SAY heading
@ 4,4 SAY 'Name: ' GET person PICTURE '@!'
READ
? 'Hello, ' + TRIM(person)
RETURN
```

Enter `DO GREET WITH 'Welcome'` at the dot prompt or open the session with `cargo run --locked -- run greet.prg --with "'Welcome'"`. Use `--dir` to select the session directory and `--headless-keys` to replay form input. PRG paths are case-insensitive and resolve inside the session directory.

PRGs support nested `IF` / `ELSE` / `ENDIF`, `DO WHILE` / `ENDDO` with `LOOP` and `EXIT`, and `DO CASE` / `CASE` / `OTHERWISE` / `ENDCASE`. A named `DO` looks for a `PROCEDURE` in the current PRG, then in the library loaded by `SET PROCEDURE TO file`, then for a standalone PRG. `SET PROCEDURE TO` clears the library. `PARAMETERS` binds bare memory variables by reference and other expressions by value. `RETURN` resumes the caller and `RETURN TO MASTER` resumes the initial PRG after its active call.

New variables created with `STORE` inside a PRG belong to its invocation. `PRIVATE` hides inherited names, and `PUBLIC` creates session-wide names initialized to `.F.`. Use `PRIVATE ALL LIKE pattern` or `PRIVATE ALL EXCEPT pattern` with `*` and `?`. `RELEASE` removes named variables, and `RELEASE ALL` clears private variables at the current level. `WAIT`, `ACCEPT`, and `INPUT` still create session variables when the destination is undefined.

`@ row, column SAY` uses zero-based positions on the 80×25 console. `GET` queues an existing memory variable or a non-memo field in the current record. Pictures support character masks and uppercase conversion, numeric digit and decimal masks, logical choices, and month/day/year dates. During `READ`, use Enter or Tab to move forward, Up or Shift+Tab to move back, and arrows, Home, End, Backspace, and Delete to edit. Enter on the last field or Ctrl+W saves the edits and resumes the PRG. Esc discards the pending edits and resumes the PRG.

Stage 7E has `implemented-unverified` evidence for this dBASE III Plus-style workflow in the `dbase3` session. [dBASE III Plus Advanced, lesson 13](https://archive.org/details/micro_IA41153304_0046) · [Stage 7E tests](TESTING.md#stage-7e)

### dBASE III ASSIST

```sh
cargo run --locked -- --profile dbase3 --dir fixtures
```

Enter `ASSIST` or press F2. Press Enter under **Set Up** → **Database file**, type `demo`, then press Enter. Press Right four times to reach **Retrieve**, then Enter to run **List**. Esc returns to the dot prompt with the same table and cursor. Left and Right select categories, Up and Down select items, and Enter runs the command or prompts for its operands.

The menu bar contains **Set Up**, **Create**, **Update**, **Position**, **Retrieve**, **Organize**, **Modify**, and **Tools**. It offers database open and create, Append, Edit, Browse, Locate, Go top, Go bottom, List, Display, Index, Pack, Command file, Directory and Quit ASSIST. Choose **Report** under **Create** to define a report or under **Retrieve** to run one. Actions use the dot-prompt dispatcher and its normal editors.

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

PRG execution stops at the first error and reports the file and line. Limits are 1 MiB per PRG, 16 active calls, 256 nested control blocks, 100,000 instructions per invocation and 128 queued `GET` fields.

Each dBASE III work area can link to one child and relations can form acyclic chains. The report editor and `.frm` format provide `implemented-unverified` coverage for the DOS dBASE III 1.00 workflow. The reader accepts CP437 definitions with the `HERITAGE REPORT 1` signature. Original DOS `.frm` interoperability and editor fidelity remain unverified. Reports fit 80 columns with up to 27 columns, a 16 KiB definition, and 64 MiB output. The numeric flags produce grand totals. Grouped subtotals and printer routing remain outside this implementation. [Stage 3E tests](TESTING.md#stage-3e)

dBASE II CP/M, a dedicated dBASE III Plus profile, other memo formats, and general PRG language features remain outside these profiles. Interactive screen fidelity and bidirectional file interoperability with the original DOS programs remain unverified.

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

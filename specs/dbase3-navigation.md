# DOS dBASE III read-only navigation profile

This implementation targets a single open table in the [non-memo DOS dBASE III profile](dbase3-dbf.md), without an index. Each command is on its own line. Keywords are case-insensitive. The script accepts ASCII, LF or CRLF line endings, and `*` comments on their own lines. The CLI accepts up to 256 commands and 16 KiB of source.

| Command | Behavior in this implementation |
| --- | --- |
| `GO [TO] TOP` / `GO [TO] BOTTOM` | Select the first or last visible record in physical order. |
| `GO [TO] <record>` | Select a one-based physical record, including marked rows. An invalid number reports an error and leaves the position intact. |
| `SKIP [<signed integer>]` | Move by visible records from the current position. An omitted offset means one. Zero keeps the position unchanged. |
| `SET DELETED ON` / `SET DELETED OFF` | Hide or show marked records during relative and edge navigation. Changing the setting preserves the current position. |

A new work area starts with marked records visible and selects the first record if present. Crossing the upper edge produces `eof` with no current record. A negative skip can resume from EOF. Crossing the lower edge produces `bof` and retains the first visible record. The next nonzero skip moves relative to that record. Selecting an edge with no visible records produces `empty`. `SKIP` leaves that state unchanged until an explicit `GO` establishes a position. The trace contains one row per command with source line, state, physical record number, and deletion flag. It is emitted after the script completes successfully.

The command names and edge concepts have comparative references in the public Clipper 5.3 [SKIP](https://harbour.github.io/doc/clc53.html#skip-cmd) and [BOF](https://harbour.github.io/doc/clc53.html#bof) documentation. The behavior above has implementation-only evidence against independently authored inputs. A selected original DOS dBASE III build is needed to establish syntax, default visibility, movement across hidden records, and boundary behavior.

# DOS dBASE III read-only navigation profile

This implementation targets a single open table in the [non-memo DOS dBASE III profile](dbase3-dbf.md), without an index. Each command is on its own line. Keywords are case-insensitive. The script accepts ASCII, LF or CRLF line endings, and `*` comments on their own lines. The CLI accepts up to 256 commands and 16 KiB of source.

| Command | Behavior in this implementation |
| --- | --- |
| `GO TOP` / `GO BOTTOM` | Select the first or last visible record in physical order. `GOTO` is an alias for `GO`. |
| `GO <record>` | Select a one-based physical record, including marked rows. `GO TO <operand>` reports `Variable not found`. |
| `SKIP [<signed integer>]` | Move by visible records from the current position. An omitted offset means one. Zero keeps the position unchanged. A negative offset when BOF is already set or a positive offset when EOF is already set reports a boundary error. |
| `SET DELETED ON` / `SET DELETED OFF` | Hide or show marked records during relative and edge navigation. Changing the setting preserves the current position. |

A new work area starts with marked records visible and selects the first record if present. Crossing the upper edge produces `eof` with no current record. A negative skip can resume from EOF. Crossing the lower edge produces `bof` and retains the first visible record. A positive skip then moves relative to that record. When every record is hidden, `GO TOP` produces `eof` and `GO BOTTOM` produces `empty`. Both commands produce `empty` on a table with no physical records.

An out-of-range physical record number reports `Record is out of range` and moves the cursor. Zero or a negative number sets BOF on the first physical record, even if that record is marked deleted. A number greater than the physical record count sets EOF. On an empty table, both flags stay set.

The default trace contains one row per command with source line, state, physical record number, and deletion flag. With `--cursor`, it reports the source line and the values corresponding to `RECNO()`, `BOF()`, `EOF()`, and `DELETED()`. At EOF, the cursor trace reports the physical record count plus one and a false deletion flag. The `empty` state sets both BOF and EOF. Both trace formats are emitted after the script completes successfully.

The checked-in tests use independently authored inputs and provide implementation-only evidence. Selected cursor and diagnostic cases have independent reference comparisons for the initial DOS dBASE III navigation profile. DBF layout coverage is tracked separately. [Fixture provenance](../fixtures/README.md)

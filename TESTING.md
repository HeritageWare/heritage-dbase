# Testing

Run from the repository root with the pinned Rust toolchain.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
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

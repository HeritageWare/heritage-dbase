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

These synthetic runs provide `implemented-unverified` evidence for the DOS dBASE III 1.00 workflow. Reference verification of the interactive screens and NDX interoperability remains pending. The stage has one work area and one active non-unique NDX. DBT memos, `ASSIST`, general PRG language features, dBASE II and dBASE III Plus are outside the stage. [Conformance and CI plan](https://github.com/heritageware/foundation/blob/main/CONFORMANCE.md)

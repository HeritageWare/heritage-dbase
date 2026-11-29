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

The v0.1 tests cover read-only, non-memo DBF `0x03`. `CREATE`, `APPEND`, `EDIT`, `BROWSE`, `PACK`, `INDEX`, NDX indexes, DBT memos, and dBASE II are pending. The DOS dBASE III table layout is specification-derived. Reference verification of the interactive screen and commands remains pending. Follow the Foundation plan when adding reference runs. [Conformance and CI plan](https://github.com/heritageware/foundation/blob/main/CONFORMANCE.md)

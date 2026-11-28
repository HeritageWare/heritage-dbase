# HeritageWare dBASE

Native read-only DBF tooling and record navigation for an initial DOS dBASE III profile.

The first executable reads non-memo, fixed-width DBF tables with file marker `0x03`. It inspects descriptors and lists original field bytes in physical record order. The evidence is specification-derived and synthetic. Testing against an identified original executable remains pending. [Format profile](specs/dbase3-dbf.md)

## Quick start

Install [rustup](https://rustup.rs/), then run from the repository root. The toolchain is pinned to Rust 1.99.1.

```sh
cargo run --locked -- dbf inspect fixtures/demo.dbf
cargo run --locked -- dbf rows fixtures/demo.dbf
cargo run --locked -- dbf rows fixtures/demo.dbf --deleted on
cargo run --locked -- dbf navigate fixtures/demo.dbf fixtures/navigate.prg
cargo test --locked
```

`inspect` prints tab-separated file and field metadata. `rows` prints tab-separated records with one-based physical record numbers and a deletion flag. `--deleted on` hides marked rows while preserving physical record numbers. The default and `--deleted off` show every physical row. Field values retain padding. Backslashes are written as `\\`, and bytes outside printable ASCII are written as `\xNN`.

`navigate` runs a small command script against one open table and prints each resulting record position. Add `--cursor` to include the virtual record number at EOF and the BOF, EOF, and deletion flags. Its grammar is documented in the [navigation profile](specs/dbase3-navigation.md).

General dBASE III language execution, DBT memos, indexes, and writes remain pending. dBASE II DOS, dBASE II CP/M, and dBASE III Plus are separate compatibility profiles.

This project is independent of the original vendors. Product names identify historical compatibility targets. See the [Foundation roadmap](https://github.com/heritageware/foundation/blob/main/ROADMAP.md) and the [compatibility policy](https://github.com/heritageware/foundation/blob/main/COMPATIBILITY.md).

## License

Original source code, build configuration, and executable examples are licensed under [Apache-2.0](LICENSE). Original prose documentation is licensed under [CC BY 4.0](LICENSE-DOCS). Third-party material retains its own terms.

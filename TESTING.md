# Testing

Run from the repository root with the pinned Rust toolchain.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The tests exercise byte preservation, ordered active and deleted records, malformed table data, and the command-line output. [Fixture provenance](fixtures/README.md)

The navigation cases cover physical record selection, filtering, boundary positions, invalid commands, and the checked-in script's trace. They provide implementation-only evidence for the [navigation profile](specs/dbase3-navigation.md).

The CLI output and malformed-input handling have implementation-only evidence. The DOS dBASE III table layout is specification-derived. Verification against vendor software remains pending. Follow the [Foundation conformance and CI plan](https://github.com/heritageware/foundation/blob/main/CONFORMANCE.md) when adding reference runs.

use std::path::Path;
use std::process::Command;

use heritage_dbase::dbf::dbase3::{Error, Table, UpdateDate};

const DEMO: &[u8] = include_bytes!("../fixtures/demo.dbf");
const HEADER_WIDTH: usize = 32 + 4 * 32 + 1;
const RECORD_WIDTH: usize = 24;

#[test]
fn preserves_fields_and_physical_records() {
    let table = Table::parse(DEMO).unwrap();
    assert_eq!(table.update_date(), UpdateDate([85, 1, 2]));
    assert_eq!(table.record_width(), RECORD_WIDTH);
    assert_eq!(table.record_count(), 3);
    assert_eq!(
        table
            .fields()
            .iter()
            .map(|f| (f.name(), f.kind().marker(), f.width(), f.decimals()))
            .collect::<Vec<_>>(),
        [
            ("NAME", 'C', 8, 0),
            ("PRICE", 'N', 6, 2),
            ("ACTIVE", 'L', 1, 0),
            ("STAMP", 'D', 8, 0),
        ],
    );

    let mut records = table.records();
    let first = records.next().unwrap();
    assert_eq!(first.number(), 1);
    assert!(!first.deleted());
    assert_eq!(
        first.values().collect::<Vec<_>>(),
        [
            b"ALPHA   ".as_slice(),
            b"  1.25".as_slice(),
            b"T".as_slice(),
            b"19850102".as_slice(),
        ],
    );
    let deleted = records.next().unwrap();
    assert_eq!(deleted.number(), 2);
    assert!(deleted.deleted());
    let third = records.next().unwrap();
    assert_eq!(third.number(), 3);
    assert_eq!(third.values().next(), Some(b"CAF\x82    ".as_slice()));
    assert!(records.next().is_none());
}

#[test]
fn checks_bounds_and_keeps_variants_explicit() {
    for marker in [0x02, 0x83, 0x30] {
        let mut bytes = DEMO.to_vec();
        bytes[0] = marker;
        assert!(matches!(
            Table::parse(&bytes),
            Err(Error::UnsupportedMarker(value)) if value == marker
        ));
    }

    assert!(matches!(Table::parse(&DEMO[..20]), Err(Error::Header(_))));
    assert!(matches!(
        Table::parse(&DEMO[..DEMO.len() - 2]),
        Err(Error::Records(_)),
    ));
    assert!(Table::parse(&DEMO[..DEMO.len() - 1]).is_ok());

    let mut bytes = DEMO.to_vec();
    bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(Table::parse(&bytes), Err(Error::Records(_))));

    let mut bytes = DEMO.to_vec();
    bytes[HEADER_WIDTH + RECORD_WIDTH] = b'!';
    assert!(matches!(
        Table::parse(&bytes),
        Err(Error::DeletionFlag {
            record: 2,
            flag: b'!'
        }),
    ));

    let mut bytes = DEMO.to_vec();
    bytes[32 + 16] = 255;
    assert!(matches!(
        Table::parse(&bytes),
        Err(Error::Field { index: 1, .. })
    ));
}

#[test]
fn cli_inspects_and_filters_the_checked_in_table() {
    let exe = env!("CARGO_BIN_EXE_heritage-dbase");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/demo.dbf");

    let inspect = Command::new(exe)
        .args(["dbf", "inspect"])
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(inspect.status.success());
    assert_eq!(
        String::from_utf8(inspect.stdout).unwrap(),
        concat!(
            "marker\t03\nupdated-bytes\t85\t1\t2\nrecords\t3\nrecord-width\t24\n",
            "field\tNAME\tC\t8\t0\nfield\tPRICE\tN\t6\t2\n",
            "field\tACTIVE\tL\t1\t0\nfield\tSTAMP\tD\t8\t0\n",
        ),
    );

    let visible = Command::new(exe)
        .args(["dbf", "rows"])
        .arg(&fixture)
        .args(["--deleted", "on"])
        .output()
        .unwrap();
    assert!(visible.status.success());
    assert_eq!(
        String::from_utf8(visible.stdout).unwrap(),
        concat!(
            "recno\tdeleted\tNAME\tPRICE\tACTIVE\tSTAMP\n",
            "1\tfalse\tALPHA   \t  1.25\tT\t19850102\n",
            "3\tfalse\tCAF\\x82    \t  3.75\t?\t        \n",
        ),
    );

    let all = Command::new(exe)
        .args(["dbf", "rows"])
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(all.status.success());
    assert!(
        String::from_utf8(all.stdout)
            .unwrap()
            .contains("2\ttrue\tBETA")
    );
}

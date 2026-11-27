# DOS dBASE III fixed-width DBF profile

Target: the original DOS dBASE III family, with a first read-only, non-memo table profile. Evidence: published layout documentation and independently authored fixtures. The exact executable build and observed behavior in an original environment remain pending.

| Area | Accepted profile |
| --- | --- |
| Header | Marker `0x03`, three raw update-date bytes, little-endian record count, header length, and record width. |
| Fields | Up to 128 32-byte descriptors ending at the `0x0D` header terminator. Names use 1–10 ASCII letters, digits, or underscores and a zero terminator. Field offsets are derived in descriptor order. |
| Field types | Character (`C`, widths 1–254), Numeric (`N`, widths 1–20), Logical (`L`, width 1), and Date (`D`, width 8). Numeric precision must fit the declared width. Other types require separate profile work. |
| Records | Exact record width and count, with a leading space for active rows or `*` for deleted rows. A single trailing `0x1A` marker may follow the last record. Input is bounded to 64 MiB. |
| Values | Original bytes preserved, including padding and unknown values. Date payloads, logical markers, and numeric text are displayed as stored. |
| Encoding | The CLI escapes non-printable bytes and leaves code-page interpretation to later reference work. |

The header, descriptor, and record layout come from the published [xBase DBF format description](https://www.clicketyclick.dk/databases/xbase/format/dbf.html). Use documented provenance to identify the generating product because several DBF tools use the same marker and overlapping layouts. This profile covers the bytes shown above. dBASE III Plus, dBASE II, memo files, and alternate dialect features require their own evidence and parsers.

The dBASE profile owns header validation, descriptor interpretation, EOF handling, and deletion semantics. It uses the HeritageWare `xbase-core` record area to validate and traverse the already bounded fixed-width record payload.

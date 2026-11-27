"""Generate the independently authored DOS dBASE III demonstration table."""

from pathlib import Path
from struct import pack_into

fields = [
    (b"NAME", b"C", 8, 0),
    (b"PRICE", b"N", 6, 2),
    (b"ACTIVE", b"L", 1, 0),
    (b"STAMP", b"D", 8, 0),
]
records = [
    b" ALPHA     1.25T19850102",
    b"*BETA      2.50F19850304",
    b" CAF\x82      3.75?        ",
]

header_width = 32 + 32 * len(fields) + 1
record_width = 1 + sum(field[2] for field in fields)
header = bytearray(32)
header[:4] = bytes([0x03, 85, 1, 2])
pack_into("<IHH", header, 4, len(records), header_width, record_width)
table = header
for name, kind, width, decimals in fields:
    descriptor = bytearray(32)
    descriptor[:len(name)] = name
    descriptor[11:12] = kind
    descriptor[16:18] = bytes([width, decimals])
    table.extend(descriptor)

table.append(0x0D)
for record in records:
    assert len(record) == record_width
    table.extend(record)
table.append(0x1A)

Path(__file__).with_name("demo.dbf").write_bytes(table)

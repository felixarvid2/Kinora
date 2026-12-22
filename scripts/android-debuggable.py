#!/usr/bin/env python3
"""Make a copy of an Android package that may be debugged, for the test.

    scripts/android-debuggable.py <unsigned.apk> <copy.apk>

Televisions' emulators are locked like a television in a shop: the test only
reaches the page of an app that says it is debuggable. Everything else in the
copy is the package itself. In the manifest `android:allowBackup="false"`
becomes `android:debuggable="true"`, which keeps its size. Never release it.
"""
import struct
import sys
import zipfile

ALLOW_BACKUP, DEBUGGABLE = 0x01010280, 0x0101000F
RESOURCES, ELEMENT = 0x0180, 0x0102


def debuggable(xml: bytes) -> bytes:
    xml = bytearray(xml)
    at, ids, name = 8, [], None
    while at < len(xml):
        kind, _, size = struct.unpack_from("<HHI", xml, at)
        if kind == RESOURCES:
            ids = [struct.unpack_from("<I", xml, at + 8 + 4 * i)[0] for i in range((size - 8) // 4)]
            assert DEBUGGABLE not in ids, "it is debuggable or says that it is not"
            name = ids.index(ALLOW_BACKUP)
            struct.pack_into("<I", xml, at + 8 + 4 * name, DEBUGGABLE)
            ids[name] = DEBUGGABLE
        elif kind == ELEMENT:
            start, each, count = struct.unpack_from("<HHH", xml, at + 24)
            first = at + 16 + start
            rows = [bytes(xml[first + i * each : first + (i + 1) * each]) for i in range(count)]
            names = [struct.unpack_from("<I", r, 4)[0] for r in rows]
            if name is not None and name in names:
                i = names.index(name)
                # Its value: a boolean, true.
                rows[i] = rows[i][:16] + struct.pack("<I", 0xFFFFFFFF)
                # Android looks attributes up in the order of their numbers.
                rows.sort(key=lambda r: ids[n] if (n := struct.unpack_from("<I", r, 4)[0]) < len(ids) else 1 << 32)
                xml[first : first + count * each] = b"".join(rows)
                return bytes(xml)
        at += size
    raise SystemExit("no android:allowBackup in the manifest")


def main(source: str, copy: str) -> None:
    with zipfile.ZipFile(source) as a, zipfile.ZipFile(copy, "w") as b:
        for entry in a.infolist():
            data = a.read(entry)
            if entry.filename == "AndroidManifest.xml":
                data = debuggable(data)
            b.writestr(entry, data)


main(*sys.argv[1:])

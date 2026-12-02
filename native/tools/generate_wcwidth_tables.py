#!/usr/bin/env python3
"""Generates wcwidth_tables.rs from the Java WcWidth.java source.

The tables are extracted verbatim from the Java source so the Rust port keeps
exactly the same character width behavior.

Usage:
    python3 native/tools/generate_wcwidth_tables.py \\
        terminal-emulator/src/main/java/com/termux/terminal/WcWidth.java \\
        native/crates/termux-core/src/wcwidth_tables.rs
"""

import re
import sys


def extract_ints(java_path):
    with open(java_path, encoding="utf-8") as source:
        src = source.read()

    tables = {}
    for name in ("ZERO_WIDTH", "WIDE_EASTASIAN"):
        match = re.search(
            rf"int\[\]\[\]\s+{name}\s*=\s*\{{(.*?)\n\s*\}};", src, re.S
        )
        if match is None:
            raise SystemExit(f"could not find table {name} in {java_path}")
        pairs = re.findall(
            r"\{\s*(0x[0-9a-fA-F]+)\s*,\s*(0x[0-9a-fA-F]+)\s*\}", match.group(1)
        )
        tables[name] = [(int(lo, 16), int(hi, 16)) for lo, hi in pairs]

    return tables


def main():
    java_path, out_path = sys.argv[1], sys.argv[2]
    tables = extract_ints(java_path)

    with open(out_path, "w", encoding="utf-8") as out:
        out.write(
            "// Generated from WcWidth.java by native/tools/generate_wcwidth_tables.py.\n"
        )
        out.write("// Do not edit by hand; regenerate when WcWidth.java changes.\n")
        out.write("// Tables from jquast/wcwidth (Unicode 15), commit 1b9b658.\n\n")
        for name, pairs in tables.items():
            out.write(f"pub(crate) const {name}: &[(u32, u32)] = &[\n")
            for lo, hi in pairs:
                out.write(f"    (0x{lo:x}, 0x{hi:x}),\n")
            out.write("];\n\n")

    print(
        f"wrote {out_path}: {len(tables['ZERO_WIDTH'])} zero-width ranges, "
        f"{len(tables['WIDE_EASTASIAN'])} wide ranges"
    )


if __name__ == "__main__":
    main()

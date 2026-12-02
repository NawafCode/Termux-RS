#!/usr/bin/env python3
"""Generates color_scheme_defaults.rs from the Java TerminalColorScheme.java.

The default 256-color table is extracted verbatim so the Rust port keeps
exactly the same colors.

Usage:
    python3 native/tools/generate_color_scheme.py \\
        terminal-emulator/src/main/java/com/termux/terminal/TerminalColorScheme.java \\
        native/crates/termux-core/src/emulator/color_scheme_defaults.rs
"""

import re
import sys


def main():
    java_path, out_path = sys.argv[1], sys.argv[2]
    with open(java_path, encoding="utf-8") as source:
        src = source.read()

    match = re.search(
        r"int\[\]\s+DEFAULT_COLORSCHEME\s*=\s*\{(.*?)\};", src, re.S
    )
    if match is None:
        raise SystemExit(f"could not find DEFAULT_COLORSCHEME in {java_path}")

    values = re.findall(r"(0x[0-9a-fA-F]+)", match.group(1))
    if len(values) != 259:
        raise SystemExit(
            f"expected 259 color entries, found {len(values)} in {java_path}"
        )

    with open(out_path, "w", encoding="utf-8") as out:
        out.write(
            "// Generated from TerminalColorScheme.java by "
            "native/tools/generate_color_scheme.py.\n"
        )
        out.write("// Do not edit by hand; regenerate when "
                  "TerminalColorScheme.java changes.\n")
        out.write("// xterm 256-color chart with a brighter blue.\n\n")
        out.write("pub(crate) const DEFAULT_COLORSCHEME: [i32; 259] = [\n")
        for value in values:
            out.write(f"    0x{int(value, 16):08x}u32 as i32,\n")
        out.write("];\n")

    print(f"wrote {out_path} with {len(values)} colors")


if __name__ == "__main__":
    main()

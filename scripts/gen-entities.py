"""Writes crates/sprig-dom/src/entities.rs: HTML's named character references, from the WHATWG's list.

    curl -sSL https://html.spec.whatwg.org/entities.json -o entities.json
    python scripts/gen-entities.py entities.json
"""

import json
import pathlib
import sys

HEADER = """//! HTML's named character references, as the WHATWG lists them (written by `scripts/gen-entities.py`).
//!
//! Each name, without its `&` and `;`, with what it stands for: one code point, or two for a few.

/// Every named character reference, sorted by name (byte order) for a binary search.
pub(crate) static ENTITIES: &[(&str, &str)] = &[
"""


BACKSLASH = chr(92)


def escape(s):
    out = []
    for ch in s:
        c = ord(ch)
        if 0x20 <= c < 0x7F and ch not in (BACKSLASH, '"'):
            out.append(ch)
        else:
            out.append(BACKSLASH + "u{%x}" % c)
    return "".join(out)


def main():
    data = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
    names = sorted(
        ((k[1:-1], v["characters"]) for k, v in data.items() if k.endswith(";")),
        key=lambda kv: kv[0].encode(),
    )
    body = "".join('    ("%s", "%s"),\n' % (n, escape(c)) for n, c in names)
    root = pathlib.Path(__file__).resolve().parent.parent
    out = root / "crates" / "sprig-dom" / "src" / "entities.rs"
    out.write_text(HEADER + body + "];\n", encoding="utf-8", newline="\n")
    print(f"{len(names)} names to {out}")


main()

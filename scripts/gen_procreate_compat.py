#!/usr/bin/env python3
"""Rewrites the measured tables of docs/procreate-compatibility.md.

The tables are made from what the code and the probe say, never typed by hand:

    PROCRAFT_COMPAT_PROBE_OUT=/tmp/probe.json \
      cargo test -p procraft-core --test procreate_compat writes_the_probe
    python3 scripts/gen_procreate_compat.py /tmp/probe.json

The probe is `crates/core/tests/procreate_compat.rs`: it draws strokes with each setting at five
places along its range, from three baseline brushes, under a finger, a pen (as the S Pen gives
it, without barrel roll) and a pen that gives its barrel roll, and compares the stamps (and the
stroke's style, as the renderer is handed it). The groups come from the comments of the `PLAIN`
table in `crates/engine/src/brushfile.rs`; "tests naming it" counts the tests of the repository
whose text names the control or the file's key in quotes.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOC = ROOT / "docs" / "procreate-compatibility.md"


def groups():
    """control -> group, from the comments of the PLAIN table."""
    src = (ROOT / "crates/engine/src/brushfile.rs").read_text()
    block = re.search(r"const PLAIN: &\[\(&str, &str, Kept\)\] = &\[(.*?)\n\];", src, re.S).group(1)
    group, out = "", {}
    for line in block.splitlines():
        line = line.strip()
        if line.startswith("//"):
            group = line[2:].strip()
        else:
            m = re.match(r'\("([a-z0-9_]+)",\s*"([A-Za-z0-9]+)"', line)
            if m:
                out[m.group(1)] = group
    return out


def tests():
    """(test name, text) of every test of the repository."""
    found = []
    for path in list((ROOT / "crates").rglob("*.rs")):
        if "target" in path.parts:
            continue
        text = path.read_text()
        parts = re.split(r"\n\s*#\[test\]", text)
        for part in parts[1:]:
            m = re.search(r"fn\s+(\w+)", part)
            if m and path.name != "procreate_compat.rs":
                # the test and what follows it up to the next test
                found.append((m.group(1), part))
    return found


def number(v):
    s = f"{v:.3f}".rstrip("0").rstrip(".")
    return s or "0"


def main():
    probe = json.load(open(sys.argv[1]))
    names = groups()
    all_tests = tests()
    order = []
    for row in probe["settings"]:
        g = names.get(row["control"], "")
        if g not in order:
            order.append(g)
    out = []
    for g in order:
        out.append(f"#### {g[:1].upper() + g[1:]}\n")
        out.append("| Procreate key | Control here | File holds | Control range | Drawn differently | Tests naming it |")
        out.append("| --- | --- | --- | --- | --- | --- |")
        for row in probe["settings"]:
            if names.get(row["control"], "") != g:
                continue
            drawn = [w for w in ("finger", "pen", "roll", "style") if row[w]]
            rng = "any" if row["least"] is None else f"{number(row['least'])} to {number(row['most'])}"
            if row["choice"]:
                rng = "a choice, " + rng
            hit = sorted(
                (n for n, body in all_tests if f'"{row["control"]}"' in body or f'"{row["key"]}"' in body),
                key=lambda n: (len(n), n),
            )
            named = f"{len(hit)}, e.g. `{hit[0]}`" if hit else "none by name"
            out.append(
                f"| `{row['key']}` | `{row['control']}` | {row['kept']} | {rng} | "
                f"{', '.join(drawn) if drawn else 'none seen'} | {named} |"
            )
        out.append("")
    measured = "\n".join(out)
    curves = ["| Key | Curve |", "| --- | --- |"]
    for c in probe["curves"]:
        curves.append(f"| `{c['key']}` | {c['kind']} |")
    text = DOC.read_text()
    for name, body in (("MEASURED", measured), ("CURVES", "\n".join(curves) + "\n")):
        pat = re.compile(rf"(<!-- BEGIN {name} -->\n).*?(<!-- END {name} -->)", re.S)
        if not pat.search(text):
            sys.exit(f"no BEGIN/END {name} markers in {DOC}")
        text = pat.sub(lambda m: m.group(1) + body + "\n" + m.group(2), text)
    DOC.write_text(text)
    drawn = sum(1 for r in probe["settings"] if any(r[w] for w in ("finger", "pen", "roll", "style")))
    print(f"{len(probe['settings'])} settings, {drawn} with an effect seen, {len(probe['curves'])} curves")


main()

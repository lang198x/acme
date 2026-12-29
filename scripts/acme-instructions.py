#!/usr/bin/env python3
"""Make the table of instructions from ACME.

    python3 scripts/acme-instructions.py ACME MNEMO_C > crates/acme/src/instructions/table.rs

ACME is the program itself. MNEMO_C is `src/mnemo.c` from the same version's source, which
is GPL 2.0 or later. The names and the kinds of operand come from the source. Which ways to
address memory each instruction has, and in which sizes, comes from the program: this
assembles every form for every processor.
"""

import re
import subprocess
import sys
import tempfile
from pathlib import Path

# The order in which ACME looks for a name. The first tree that has it decides.
CPUS = {
    "6502": ["6502"],
    "nmos6502": ["6502undoc1", "6502undoc2a", "6502"],
    "c64dtv2": ["c64dtv2", "6502undoc1", "6502"],
    "65c02": ["65c02", "6502"],
    "r65c02": ["65c02", "6502", "bitmanips"],
    "w65c02": ["65c02", "6502", "bitmanips", "stp_wai"],
    "65816": ["65816", "65c02", "6502", "stp_wai"],
    "65ce02": ["65ce02", "65c02", "6502", "bitmanips", "aug"],
    "4502": ["65ce02", "65c02", "6502", "bitmanips", "map_eom"],
    "m65": ["m65", "65ce02", "65c02", "6502", "bitmanips", "map_eom"],
}
SHAPES = {
    "ACCU": "Memory",
    "MISC": "Memory",
    "ALLJUMPS": "Memory",
    "IMMEDIATEONLY": "Memory",
    "IMPLIEDONLY": "Nothing",
    "RELATIVE8": "Target",
    "REL16_2": "Target",
    "REL16_3": "Target",
    "ZPONLY": "Target",
    "BITBRANCH": "BitBranch",
    "BOTHMOVES": "Move",
    "PREFIX": "Reserved",
}
# In the order of `Mode`.
MODES = ["", "#{}", "{}", "{},x", "{},y", "{},z", "{},s", "({})", "({},x)", "({}),y", "({}),z",
         "({},s),y", "[{}]", "[{}],y", "[{}],z"]
VALUES = {1: "$12", 2: "$1234", 3: "$123456"}


def names(source: str) -> dict[str, dict[str, str]]:
    trees = {}
    for tree, body in re.findall(r"mnemo_(\w+)_tree\[\]\s*=\s*\{(.*?)\n\};", source, re.S):
        body = re.sub(r"/\*.*?\*/", "", body, flags=re.S)
        body = re.sub(r"^\s*//.*$", "", body, flags=re.M)
        trees[tree] = dict(re.findall(r'PREDEF\w+\("(\w+)",\s*MERGE\(GROUP_(\w+)', body))
    return trees


def refused(acme: str, cpu: str, lines: list[str]) -> set[int]:
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder, "forms.a")
        path.write_text(f"!cpu {cpu}\n*=$1000\n" + "\n".join(lines) + "\n")
        run = subprocess.run(
            [acme, "--maxerrors", "1000000", "-f", "plain", "-o", str(Path(folder, "out")), str(path)],
            capture_output=True, text=True, check=False)
    found = re.findall(r"^(Error|Serious error) - File \S+, line (\d+)", run.stderr + run.stdout, re.M)
    if any(kind != "Error" for kind, _ in found):
        sys.exit(f"ACME stopped early for {cpu}")
    return {int(line) - 3 for _, line in found}


def main() -> None:
    acme, source = sys.argv[1:]
    trees = names(Path(source).read_text())
    rows: dict[tuple[str, str, int], int] = {}
    for number, (cpu, order) in enumerate(CPUS.items()):
        shapes: dict[str, str] = {}
        for tree in order:
            for name, group in trees[tree].items():
                shapes.setdefault(name, SHAPES[group])
        forms = []
        for name, shape in shapes.items():
            if shape != "Memory":
                continue
            for mode, text in enumerate(MODES):
                if not text:
                    forms.append((name, mode * 3, name))
                    continue
                for size, value in VALUES.items():
                    forms.append((name, mode * 3 + size - 1, f" {name}+{size} {text.format(value)}"))
        bad = refused(acme, cpu, [text for _, _, text in forms])
        bits = dict.fromkeys(shapes, 0)
        for at, (name, bit, _) in enumerate(forms):
            if at not in bad:
                bits[name] |= 1 << bit
        for name, shape in shapes.items():
            key = (name, shape, bits[name])
            rows[key] = rows.get(key, 0) | 1 << number
    print("// Made by scripts/acme-instructions.py. Do not edit.")
    print("//")
    print("// The names and kinds of operand come from ACME 0.97's src/mnemo.c, which is")
    print("// Copyright (C) 1998-2025 Marco Baye, and is GPL 2.0 or later.")
    print()
    print("use super::{Row, Shape::*};")
    print()
    print("/// Each name, its kind of operand, its modes and sizes, and its processors.")
    print("#[rustfmt::skip]")
    print("pub(super) const TABLE: &[Row] = &[")
    for (name, shape, bits), cpus in sorted(rows.items()):
        print(f'    Row {{ name: "{name}", shape: {shape}, forms: 0x{bits:x}, cpus: 0x{cpus:x} }},')
    print("];")


main()

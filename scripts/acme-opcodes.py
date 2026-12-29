#!/usr/bin/env python3
"""Asks ACME for the opcode of every form of every instruction.

    acme-opcodes.py > crates/acme/tests/opcodes.txt

`acme` must be ACME 0.97. The forms come from the table in `src/instructions/table.rs`. The
tests use the result to turn whole programs into bytes; the library itself has no opcodes.
"""

import collections
import os
import re
import subprocess
import tempfile

TABLE = os.path.join(
    os.path.dirname(__file__), "../crates/acme/src/instructions/table.rs"
)
CPUS = "6502 nmos6502 c64dtv2 65c02 r65c02 w65c02 65816 65ce02 4502 m65".split()
MODES = {
    "Implied": "",
    "Immediate": "#1",
    "Absolute": "1",
    "AbsoluteX": "1,x",
    "AbsoluteY": "1,y",
    "AbsoluteZ": "1,z",
    "Stack": "1,s",
    "Indirect": "(1)",
    "IndirectX": "(1,x)",
    "IndirectY": "(1),y",
    "IndirectZ": "(1),z",
    "StackIndirectY": "(1,s),y",
    "Long": "[1]",
    "LongY": "[1],y",
    "LongZ": "[1],z",
}
SHAPES = {
    "Nothing": ("", 0),
    "ZeroPage": (" 1", 1),
    "Near": (" *", 1),
    "Far": (" *", 2),
    "Farther": (" *", 2),
    "BitBranch": (" 1,*", 2),
    "Move": (" 1,2", 2),
}


def forms(cpu):
    """Yields the text, the mode and the operand size of each form."""
    row = r'name: "(\w+)", shape: (\w+), forms: (\w+), cpus: (\w+)'
    with open(TABLE, encoding="utf-8") as file:
        rows = re.findall(row, file.read())
    for name, shape, modes, cpus in rows:
        if not int(cpus, 0) >> cpu & 1 or shape == "Reserved":
            continue
        if shape != "Memory":
            operand, size = SHAPES[shape]
            yield name + operand, name, "-", size
            continue
        for number, (mode, operand) in enumerate(MODES.items()):
            sizes = int(modes, 0) >> number * 3 & 7
            if mode == "Implied" and sizes:
                yield name, name, mode, 0
                continue
            for size in (1, 2, 3):
                if sizes >> size - 1 & 1:
                    yield f"{name}+{size} {operand}", name, mode, size


def main():
    found = collections.defaultdict(list)
    for number, cpu in enumerate(CPUS):
        lines = list(forms(number))
        with tempfile.TemporaryDirectory() as folder:
            with open(os.path.join(folder, "a.a"), "w", encoding="ascii") as file:
                file.write(f"!cpu {cpu}\n*=$1000\n")
                file.writelines(f" {text}\n" for text, *_ in lines)
            command = ["acme", "-r", "report", "-f", "plain", "-o", "o", "a.a"]
            subprocess.run(command, cwd=folder, check=True, capture_output=True)
            with open(os.path.join(folder, "report"), encoding="latin-1") as file:
                report = re.findall(r"^ *(\d+)  \w{4} (\w+)", file.read(), re.M)
        opcodes = {int(line): code for line, code in report}
        for line, (_, name, mode, size) in enumerate(lines, 3):
            code = opcodes[line]
            code = code[: len(code) - 2 * size]
            found[name, mode, size, code].append(cpu)
    print("# Made by scripts/acme-opcodes.py from ACME 0.97. Do not edit.")
    print("# name, mode, bytes in the operand, opcode, processors")
    for (name, mode, size, code), cpus in sorted(found.items()):
        print(name, mode, size, code, ",".join(cpus))


if __name__ == "__main__":
    main()

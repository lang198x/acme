#!/usr/bin/env python3
"""Compares what `cargo run --example run` makes of programs with what ACME makes of them.

    acme-runs.py lines FILE...      each line is a program, with ` / ` for the end of a line
    acme-runs.py programs FILE      each line names a program
    acme-runs.py random COUNT [SEED]
    acme-runs.py record FILE COUNT  writes ACME's answers, for `tests/runs.rs`: for the programs
                                    of a file, and for COUNT made ones that ACME accepts

`acme` must be ACME 0.97. This compares whether ACME accepts a program, its address, its bytes,
its symbols, and the lines that get an error or a warning.
"""

import concurrent.futures
import os
import random
import re
import subprocess
import sys
import tempfile

RUN = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../target/debug/examples/run")
FILES = {
    "bin": b"abcd",
    "inc.a": b" nop\n",
    "tab": bytes(255 - number for number in range(256)),
    "set.a": b"q = 7\n.r = 8\nin !by q\n",
    "eof.a": b" nop\n!eof\n junk junk\n",
    "sub/one.a": b'!src "two.a"\n',
    "sub/two.a": b"!by 2\n",
    "open.a": b"!if 1 {\n nop\n",
}


def call(command, folder):
    try:
        run = subprocess.run(command, cwd=folder, capture_output=True, timeout=60)
    except subprocess.TimeoutExpired:
        return None, "refuse", ""
    return run.returncode, run.stdout.decode("latin-1"), run.stderr.decode("latin-1")


def acme(name, folder, out):
    symbols, output = os.path.join(out, "symbols"), os.path.join(out, "output")
    command = ["acme", "-f", "cbm", "-l", symbols, "-o", output, name]
    with open(os.path.join(folder, name), "rb") as file:
        source = file.read()
    if b'!to "x"' in source or b'!sl "x"' in source:
        # The options would win. Only what ACME says matters here.
        command, output = ["acme", name], os.path.join(folder, "none")
    code, text, problems = call(command, folder)
    lines = {"rror": set(), "arning": set()}
    problem = r"^(?:E|Serious e|W)(rror|arning) - File (.*?), line (\d+)"
    for kind, file, line in re.findall(problem, problems, re.M):
        lines[kind].add((file, int(line)))
    data = b""
    if code == 0 and os.path.exists(output):
        with open(output, "rb") as file:
            data = file.read()
    values = {}
    if code == 0 and os.path.exists(symbols):
        with open(symbols, encoding="latin-1") as file:
            for symbol, value in re.findall(r"^\s*(\S+)\s*= (.*?)(?:\s*;.*)?$", file.read(), re.M):
                # A size follows the name, as in `lab+2`.
                values[symbol.split("+")[0]] = value.strip()
    place = data[0] | data[1] << 8 if len(data) > 1 else 0
    return code, place, data[2:].hex(), values, lines, problems


def ours(name, folder):
    code, text, problems = call([RUN, name], folder)
    lines = {"rror": set(), "arning": set()}
    for kind, file, line in re.findall(r"^(\w+): (.*?):(\d+): ", text, re.M):
        if kind != "Note":
            lines["arning" if kind == "Warning" else "rror"].add((file, int(line)))
    place, data = 0, ""
    found = re.search(r"^bytes (\w+) (\w*)$", text, re.M)
    if found and found[2]:
        place, data = int(found[1], 16) & 0xFFFF, found[2]
    values = dict(re.findall(r"^symbol (\S+) = (.*)$", text, re.M))
    return code, place, data, values, lines, text + problems


def number(value):
    value = re.sub(r" \(0x\w+\)$", "", value.strip())
    if re.fullmatch(r"\$[0-9a-f]+", value):
        number = int(value[1:], 16)
        return number - (number >> 31 << 32)
    return int(value) if re.fullmatch(r"-?\d+", value) else value


def name_of(name, folder):
    """Returns the pseudo opcodes that choose a file."""
    with open(os.path.join(folder, name), "rb") as file:
        return " ".join(re.findall(r'!(?:to|sl) "x"', file.read().decode("latin-1")))


def compare(name, folder, out):
    """Returns the kind of the first difference, and what to print about it."""
    theirs, mine = acme(name, folder, out), ours(name, folder)
    if theirs[0] is None:
        return "acme never ends", mine[5][:200]
    if mine[0] not in (0, 1):
        return "crash", mine[5][-300:]
    says = f"\n   acme {theirs[2][:60]} {theirs[5][:300]!r}\n   ours {mine[2][:60]} {mine[5][:300]!r}"
    if (theirs[0] == 0) != (mine[0] == 0):
        kind = "unsupported" if "Unsupported" in mine[5] else "accepted"
        return kind, says
    if theirs[0] == 0:
        if theirs[1:3] != mine[1:3] and '"x"' not in name_of(name, folder):
            return "bytes", says
        for symbol, value in theirs[3].items():
            other = mine[3].get(symbol, "missing")
            if isinstance(number(value), int) and number(value) != number(other):
                return "symbol", f"{symbol} {value} {other}"
    # ACME stops at a serious error, and at ten others. It says only once that a symbol has no
    # value. This library goes on. It also says where a block starts if it has no end.
    stops = "Serious error" in theirs[5] or theirs[5].count("Error - ") >= 10
    if stops and all(theirs[4][kind] <= mine[4][kind] for kind in theirs[4]):
        return None, "refuse"
    if theirs[4]["rror"] < mine[4]["rror"] and "has no value yet" in mine[5]:
        return None, "refuse"
    if "Expected '}', found EOF" in theirs[5] and "This `{` has no `}`" in mine[5]:
        return None, "refuse"
    for kind in ("rror", "arning"):
        if theirs[4][kind] != mine[4][kind]:
            return kind + " lines", says
    return None, "accept" if theirs[0] == 0 else "refuse"


NAMES = "a b c .a .b @a lab lab2 d e f g h .c .d @b @c".split()
CODES = "lda lda sta ldx adc cmp inc asl jmp jsr bne rep lax bra nop".split()
CPUS = "6502 nmos6502 65c02 65816 r65c02 65ce02 m65".split()


def value(pick, depth=0):
    kind = pick.random()
    if pick.random() < 0.6:
        return pick.choice(["1", "2", "$12", "$34", "a", "b", "c", "later", "<later", "*"])
    if kind < 0.4:
        number = pick.choice([0, 1, 2, 3, 5, 127, 128, 255, 256, 0x1000, 0x1010, 0x12345, -1])
        return pick.choice([str(number), f"${number & 0xFFFFFF:x}", f"${number & 0xFFFF:04x}"])
    if kind < 0.7:
        return pick.choice(NAMES)
    if kind < 0.76:
        return "*"
    if kind < 0.8:
        return pick.choice(["+", "-", "++", "&", "&&a", "&later"])
    if kind < 0.83:
        return pick.choice(['"x"', '"nop"', "2.5", "[1, 2]", '"3"'])
    if kind < 0.86:
        return "undef"
    if depth > 2:
        return "later"
    left, right = value(pick, depth + 1), value(pick, depth + 1)
    if kind < 0.9:
        return pick.choice("<>") + left
    return f"({left} {pick.choice('+ - * = < > & != XOR'.split())} {right})"


def block(pick, depth):
    if pick.random() < 0.3:
        return "{ " + statement(pick, depth + 1) + " }"
    lines = [statement(pick, depth + 1) for _ in range(pick.randint(0, 3))]
    return "{ / " + "".join(line + " / " for line in lines) + "}"


def small(pick):
    return pick.choice(["0", "1", "2", "3", "a", "b", "c", value(pick)])


def simple(pick):
    """Returns a statement without a block."""
    name, number = pick.choice(NAMES), value(pick)
    code = pick.choice(CODES)
    operand = pick.choice(
        ["", number, "#" + number, number + ",x", f"({number}),y", f"({number},x)", f"({number})"]
    )
    choices = [
        (9, pick.choice(["nop", "rts", "asl", f"lda {number}", f"bne {pick.choice(['*', 'later'])}"])),
        (6, f"{code} {operand}".strip()),
        (2, f"{code}+{pick.randint(1, 3)} {number}"),
        (4, name),
        (2, pick.choice(["+", "-", "++", "--"])),
        (4, f"{name} = {number}"),
        (1, f"{name}+{pick.randint(1, 3)} = {number}"),
        (4, f"!set {name} = {number}"),
        (4, f"!by {number}, {value(pick)}"),
        (2, f"!wo {number}"),
        (1, f"!tx {number}"),
        (1, f"!fill {small(pick)}, {small(pick)}"),
        (1, f"!align {pick.choice('1 3 7 15'.split())}, 0"),
        (1, f"!skip {small(pick)}"),
        (2, f"* = {pick.choice(['$1000', '$1010', '* + 2', '$fff', '$2000', number])}"),
        (1, "!zone"),
        (1, f"!cpu {pick.choice(CPUS)}"),
        (1, pick.choice(["!al", "!as", "!rl", "!rs"])),
        (1, f"!xor {small(pick)}"),
        (1, pick.choice(["!break", "!continue", "!return"])),
        (1, pick.choice(['!src "inc.a"', '!src "set.a"', '!bin "bin"', '!bin "bin", 6, 1'])),
        (1, pick.choice(['!ct "tab"', "!ct pet", "!ct raw", "!ct scr"])),
        (1, f"!addr {name} = {number}"),
        (1, f"!warn {number}"),
        (3, pick.choice([f"+m {number}", "+m", f"+n ~{name}", f"+m {number}, {small(pick)}"])),
        (1, pick.choice([f"lab?{name} nop", f"x?{name} = {number}", f"!by ?{name}", f"?{name}"])),
        (1, f"!ifdef {name} {code}"),
        (1, f"!if {number} {code}"),
    ]
    weights, texts = zip(*choices)
    return pick.choices(texts, weights)[0]


def statement(pick, depth=0):
    kind = pick.random()
    if depth > 3 or kind < 0.72:
        first = simple(pick)
        if pick.random() < 0.08:
            first += " : " + simple(pick)
        if pick.random() < 0.05:
            first = pick.choice(NAMES) + " " + first
        return first
    inside = block(pick, depth)
    name = pick.choice(NAMES)
    choices = [
        f"!if {value(pick)} {inside}",
        f"!if {value(pick)} {inside} else {block(pick, depth)}",
        f"!if {small(pick)} = {small(pick)} {inside} else if {value(pick)} {block(pick, depth)}"
        f" else {block(pick, depth)}",
        f"!ifdef {name} {inside} else {block(pick, depth)}",
        f"!ifndef {name} {inside}",
        f"!for {name}, {small(pick)}, {small(pick)} {inside}",
        f"!for {name}, {small(pick)} {inside}",
        f"!for {name} in [1, {value(pick)}, 2] {inside}",
        f"!set c = 0 / !do while c < 3 {{ / !set c = c + 1 / {statement(pick, depth + 1)} / }}",
        f"!set c = 0 / !do {{ / !set c = c + 1 / {statement(pick, depth + 1)} / }} until c > 2",
        f"!macro m {inside}",
        f"!macro m .a {inside}",
        f"!macro m {name}, .b {inside}",
        f"!macro n ~.a {inside}",
        f"!zone z {inside}",
        f"!pseudopc {pick.choice(['$2000', '$1000', value(pick)])} {inside}",
        f"!cpu {pick.choice(CPUS)} {inside}",
        f"!xor 255 {inside}",
        f"!addr {inside}",
        f"!nowarn {inside}",
        f"!ct pet {inside}",
        f"!al {inside}",
    ]
    return pick.choice(choices)


def random_program(pick):
    """Makes a program that ACME has a chance to accept."""
    lines = ["*=$1000"] if pick.random() < 0.97 else []
    lines += ["!macro m .n { !by .n, <* }", "!macro n ~.n { / !set .n = * / nop / }"][
        : pick.choice([0, 1, 2, 2])
    ]
    if pick.random() < 0.6:
        lines += ["a = 1", "!set b = 2", "c = 3"][: pick.randint(1, 3)]
    lines += [statement(pick) for _ in range(pick.randint(1, 5))]
    lines += ["later", pick.choice(["", "+"])]
    return " / ".join(line for line in lines if line)


def write(text, folder):
    """Writes a program, and the files that it can use."""
    for name, data in FILES.items():
        os.makedirs(os.path.dirname(os.path.join(folder, name)), exist_ok=True)
        with open(os.path.join(folder, name), "wb") as file:
            file.write(data)
    with open(os.path.join(folder, "p.a"), "w", encoding="latin-1") as file:
        file.write(text.replace(" / ", "\n") + "\n")


def line_program(text):
    with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as out:
        write(text, folder)
        return compare("p.a", folder, out)


def file_program(path):
    with tempfile.TemporaryDirectory() as out:
        return compare(os.path.basename(path), os.path.dirname(path) or ".", out)


def answer(text):
    """Returns what ACME says to a program, in the form that `tests/runs.rs` reads."""
    with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as out:
        write(text, folder)
        code, place, data, _, lines, _ = acme("p.a", folder, out)
    if code != 0:
        return "> refused " + ",".join(sorted({str(line) for _, line in lines["rror"]}, key=int))
    warnings = ",".join(sorted({str(line) for _, line in lines["arning"]}, key=int))
    return f"> {place:04x} {data or '-'} {warnings}".rstrip()


def record(path, count):
    with open(path, encoding="utf-8") as file:
        programs = [line.rstrip("\n") for line in file if line.strip() and line[0] not in "#>"]
    pick = random.Random(97)
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        found = list(zip(programs, pool.map(answer, programs)))
        while count > 0:
            made = [random_program(pick) for _ in range(100)]
            made = [one for one in zip(made, pool.map(answer, made)) if "refused" not in one[1]]
            found += made[:count]
            count -= len(made)
    print("# Made by scripts/acme-runs.py from ACME 0.97. ` / ` stands for the end of a line.")
    print("# After `>`: the address, the bytes and the lines with a warning, or the lines with an")
    print("# error.")
    for program, says in found:
        print(program)
        print(says)


def main():
    kind, *paths = sys.argv[1:]
    if kind == "record":
        return record(paths[0], int(paths[1]))
    programs = []
    if kind == "random":
        pick = random.Random(int(paths[1]) if len(paths) > 1 else 0)
        programs = [random_program(pick) for _ in range(int(paths[0]))]
        paths = []
    for path in paths:
        with open(path, encoding="latin-1") as file:
            lines = (line.rstrip("\n") for line in file)
            programs += [line for line in lines if line.strip() and not line.startswith("##")]
    check = file_program if kind == "programs" else line_program
    counts = {}
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for program, (difference, says) in zip(programs, pool.map(check, programs)):
            count = difference or f"both {says}"
            counts[count] = counts.get(count, 0) + 1
            if difference:
                print(f"{difference}: {program} {says}")
    print(len(programs), "programs:", counts)
    return any(not count.startswith("both") for count in counts)


if __name__ == "__main__":
    sys.exit(main())

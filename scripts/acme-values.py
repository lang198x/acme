#!/usr/bin/env python3
"""Compares the values of `cargo run --example evaluate` with ACME's.

    acme-values.py cases FILE            compares the expressions of a file, one on each line
    acme-values.py random COUNT [SEED]   makes expressions and compares them
    acme-values.py record FILE COUNT     writes ACME's answers, for `tests/values.rs`: for the
                                         expressions of a file and COUNT made ones, and for
                                         the bytes that `!byte` and its relatives write

`acme` must be ACME 0.97. For each expression, this compares whether ACME refuses it, how often
it gives each warning, the value, and for a number the length of the address that it makes and
whether it is an address.
"""

import concurrent.futures
import os
import random
import re
import subprocess
import sys
import tempfile

SYMBOLS = """* = $1000
!cpu 65816
five = 5
half = 2.5
word = "abc"
list = [1, "x", 2.5]
here
wide = $0007
"""
WARNINGS = (
    "Binary literal with strange number of digits.",
    "Converted to integer for binary logic operator.",
    '"EOR" is deprecated',
)
LINE = SYMBOLS.count("\n") + 1


def acme(program, *options):
    with tempfile.TemporaryDirectory() as folder:
        source = os.path.join(folder, "a.a")
        with open(source, "wb") as file:
            file.write(program)
        run = subprocess.run(
            ["acme", *options, "-f", "plain", "-o", os.path.join(folder, "o"), source],
            capture_output=True,
            timeout=30,
        )
        text = (run.stdout + run.stderr).decode("latin-1")
        try:
            with open(os.path.join(folder, "o"), "rb") as file:
                output = file.read()
        except FileNotFoundError:
            output = b""
        return run.returncode == 0, text, output


def ask(expression):
    """Returns what ACME makes of an expression, in the form that the example prints."""
    # Not through a symbol: "not a number" differs from itself, so ACME would say in its
    # second pass that the symbol is already defined.
    is_ok, text, _ = acme(f"{SYMBOLS}!warn {expression}\n".encode())
    here = f"line {LINE} "
    lines = [line for line in text.splitlines() if here in line]
    values = [line.split("!warn: ", 1)[1] for line in lines if "!warn: " in line]
    counts = " ".join(str(sum(one in line for line in lines)) for one in WARNINGS)
    length, is_address, is_plain = "-", None, None
    if is_ok:
        # The opcode shows whether ACME took one, two or three bytes for the address. The
        # option makes it say when the number is not an address.
        head = f"{SYMBOLS}v = {expression}\n".encode()
        worked, text, output = acme(head + b"lda v\n", "-Wtype-mismatch")
        if worked and output:
            length = {0xA5: "1", 0xAD: "2", 0xAF: "3"}.get(output[0], "?")
            is_address = f"line {LINE + 1} " not in text
        worked, text, output = acme(head + b"lda #v\n", "-Wtype-mismatch")
        if worked and output:
            is_plain = f"line {LINE + 1} " not in text
    value = values[-1].replace("\t", "\\t") if values else ""
    return "ok" if is_ok else "refused", counts, length, value, is_address, is_plain


def expected_length(size, value):
    found = re.fullmatch(r"(-?\d+)(?: \(0x[0-9a-f]+\)|\.\d+|)", value)
    if not found or size == "-":
        return None
    number = int(found[1])
    if not 0 <= number < 1 << 24:
        return None
    needed = 1 if number < 256 else 2 if number < 65536 else 3
    return str(max(int(size), needed))


def compare(expressions):
    with tempfile.NamedTemporaryFile("w", suffix=".txt", encoding="utf-8") as file:
        file.write("\n".join(expressions) + "\n")
        file.flush()
        run = subprocess.run(
            ["cargo", "run", "-q", "--example", "evaluate", "--", file.name],
            capture_output=True,
            text=True,
            check=True,
        )
    ours = [line.split("\t") for line in run.stdout.split("\n")[:-1]]
    assert len(ours) == len(expressions), "one answer for each expression"
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        theirs = list(pool.map(ask, expressions))
    wrong = refused = lengths = 0
    for expression, (state, counts, number, value), theirs in zip(
        expressions, ours, theirs
    ):
        their_state, their_counts, length, their_value, is_address, is_plain = theirs
        same = state == their_state
        if state == "ok" and same:
            same = (counts, value) == (their_counts, their_value)
            size, addresses = number.split()
            wanted = expected_length(size, value)
            if wanted and length != "-":
                lengths += 1
                same &= wanted == length
                same &= is_address == (addresses == "1")
                same &= is_plain is None or is_plain == (addresses == "0")
        refused += their_state == "refused"
        if not same:
            wrong += 1
            print(f"{expression}\n  ours {state, counts, number, value}\n  ACME {theirs}")
    print(
        f"{len(expressions)} expressions, {refused} refused by ACME, "
        f"{lengths} address lengths compared, {wrong} different"
    )
    return wrong == 0


NUMBERS = (
    "0 1 2 3 7 8 31 32 33 255 256 4096 65535 65536 2147483647 2147483648 4294967295 "
    "$12 $0012 $1234 $001234 $ffffffff %1010 %..## %101 %0000000000000001 &17 &0017 &777777 "
    "0x1f 0b1111 0.5 .25 1.5 2.0 3. 100.75 2147483648.5 123456.789 1000000000.0 "
    "'a' 'Z' '\\n' '\\x41' five half here wide *"
).split()
TEXTS = ['"a"', '"abc"', '""', '"a\\tb"', '"\\x41"', "word"]
LISTS = ["[]", "[1]", "[1, 2.5]", '["a", [2, 3]]', "list"]
OPERATORS = (
    "+ - * / % ^ << >> >>> = == != <> >< < <= > >= & | "
    "AND OR XOR eor DIV mod ASL lsl ASR LSR"
).split()
FUNCTIONS = (
    "addr address int float sin cos tan arcsin arccos arctan len is_number is_list "
    "is_string dec hex"
).split()


def make(random, depth):
    roll = random.random()
    if depth == 0 or roll < 0.15:
        kinds = random.choices((NUMBERS, TEXTS, LISTS, ["later"]), (88, 6, 5, 1))[0]
        return random.choice(kinds)
    if roll < 0.62:
        left, right = make(random, depth - 1), make(random, depth - 1)
        return f"{left} {random.choice(OPERATORS)} {right}"
    if roll < 0.74:
        return f"({make(random, depth - 1)})"
    if roll < 0.84:
        return f"{random.choice(['-', '!', '<', '>', '^', 'NOT ', '--'])}{make(random, depth - 1)}"
    if roll < 0.94:
        return f"{random.choice(FUNCTIONS)}({make(random, depth - 1)})"
    if roll < 0.97:
        return f"[{make(random, depth - 1)}, {make(random, depth - 1)}]"
    base = random.choice(TEXTS + LISTS)
    return f"{base}[{make(random, depth - 1)}]"


DIRECTIVES = (
    "!byte|!16|!be16|!24|!be24|!32|!be32|!text|!raw|!pet|!scr|!scrxor $80,|"
    "!convtab pet : !byte|!convtab scr : !text|!convtab scr : !raw|!convtab pet : !16"
).split("|")
DATA = (
    "0|255|256|-128|-129|65535|65536|-32768|-32769|$ffffff|$1000000|-$800000|-$800001|"
    "$12345678|-1|1.9|-1.9|300.5|\"\"|\"a\"|\"aZ@[^_`{\"|'a'|'Z'|'`'|[1, 2, [3]]|[]|"
    "[\"a\", 'b', 2.5]|[\"ab\"]|\"ab\"[1]|\"aB\" + \"c\"|\"\\0\\xff\\n\"|word|list|here|"
    "\"a\", 5, [6]|256, 1"
).split("|")


def record(file, count):
    with open(file, encoding="utf-8") as lines:
        expressions = [line.rstrip("\n") for line in lines if line.strip()]
    source = random.Random(3)
    expressions += [make(source, source.choice((1, 2, 2, 3))) for _ in range(count)]
    data = [(directive, value) for directive in DIRECTIVES for value in DATA]
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for expression, answer in zip(expressions, pool.map(ask, expressions)):
            state, counts, length, value, is_address, is_plain = answer
            rest = (counts, length, is_address, is_plain, value) if state == "ok" else ()
            print("value", expression, state, *rest, sep="\t")
        programs = [f"{SYMBOLS}{one} {value}\n".encode() for one, value in data]
        for (directive, value), answer in zip(data, pool.map(acme, programs)):
            is_ok, _, output = answer
            print("data", directive, value, output.hex() if is_ok else "refused", sep="\t")


def main():
    if sys.argv[1] == "record":
        record(sys.argv[2], int(sys.argv[3]))
        return
    if sys.argv[1] == "cases":
        with open(sys.argv[2], encoding="utf-8") as file:
            expressions = [line.rstrip("\n") for line in file if line.strip()]
    else:
        source = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
        expressions = [
            make(source, source.choice((1, 2, 2, 3))) for _ in range(int(sys.argv[2]))
        ]
    sys.exit(not compare(expressions))


if __name__ == "__main__":
    main()

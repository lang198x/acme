#!/usr/bin/env python3
"""Asks ACME about each program in the crate's trials, and writes down its answers.

    python3 scripts/acme-trials.py ACME < crates/acme/tests/trials.txt > new.txt

Each line has an answer, a program and ACME's first message, with tabs between them. In a
program, " / " is a new line. The answers are:

accepted  ACME assembles the program.
refused   ACME refuses it because of how it is written, and so must the parser.
later     ACME refuses it for a reason that shows only when it assembles.
strict    ACME accepts it only because it never reads that part.

Someone has to choose between the last three. This script checks the choice only against
what ACME does.
"""

import concurrent.futures
import pathlib
import re
import subprocess
import sys
import tempfile

ACME = sys.argv[1]


def ask(line):
    old, program, *_ = line.rstrip("\n").split("\t") + [""]
    with tempfile.TemporaryDirectory() as folder:
        folder = pathlib.Path(folder)
        (folder / "bin").write_bytes(b"abcd")
        (folder / "tab").write_bytes(bytes(range(256)))
        (folder / "inc.a").write_text(" nop\n")
        (folder / "p.a").write_text(program.replace(" / ", "\n") + "\n")
        done = subprocess.run(
            [ACME, "--setpc", "4096", "p.a"],
            cwd=folder,
            capture_output=True,
            text=True,
            errors="replace",
            timeout=30,
        )
    found = re.search(r"[Ee]rror - .*?\): (.*)", done.stderr)
    if done.returncode == 0:
        return f"{old if old == 'strict' else 'accepted'}\t{program}\t"
    answer = old if old == "later" else "refused"
    return f"{answer}\t{program}\t{found[1] if found else ''}".rstrip("\t")


with concurrent.futures.ThreadPoolExecutor(6) as pool:
    for answer in pool.map(ask, sys.stdin):
        print(answer.rstrip("\t"))

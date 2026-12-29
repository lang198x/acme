# lang198x-acme

[![CI](https://github.com/lang198x/acme/actions/workflows/ci.yml/badge.svg)](https://github.com/lang198x/acme/actions/workflows/ci.yml)

Reads source for the [ACME](https://sourceforge.net/projects/acme-crossass/)
cross-assembler, for [Lang198x](https://github.com/lang198x). It is for command-line tools
and editors.

```rust
use lang198x_acme::{Profile, parse};

let found = parse("start lda #%..##..## : bra start\n", Profile::ACME_0_97)?;
for one in found.diagnostics() {
    println!("{}", one.message()); // The 6502 does not have `bra`
}
```

`parse` reads a program into a syntax tree that holds every character of it, with what is
wrong. `ast` has a typed view of each part.

`evaluate` works out what an expression in the tree is worth, as ACME does. A value is a
number, a string or a list, and `Context` tells it what the symbols are. `value::Layout`
turns a value into the bytes that `!byte`, `!text` and their relatives write.

`run::Runner` runs a whole program: its conditions, loops, macros and other files, as often as
ACME would, until every symbol has a value. The result has the bytes and what wrote each of
them, the symbols, and the messages. It asks a `run::Host` for the opcodes and the files,
because this crate has neither.

From the command line, the first of these checks how programs are written, and the second
runs them:

```sh
cargo run --example check -- program.a
cargo run --example run -- program.a
```

To use it in a Rust project, run `cargo add lang198x-acme`.

## What it knows

It follows ACME 0.97 at revision 448, with its default options, and all ten of its
processors. It finds:

- mistakes in how a program is written, such as a missing bracket or an unknown pseudo
  opcode
- instructions, and forms of them, that the processor does not have. It follows `!cpu`.

For `parse`, what depends on a value, a macro or another file is *unknown*, not wrong. After
a `!source`, for example, another file may have chosen the processor. A `Runner` finds the
rest, such as a missing symbol, a number that is too big or a branch that is too far.

## What it does not do

- It has no opcodes. `scripts/acme-opcodes.py` gets them from ACME, for the tests.
- It writes no files. The result says which ones the program asks for.
- `parse` checks blocks that ACME skips. ACME does not read what is in `!if 0 { … }`, and a
  `Runner` says nothing about it.
- A `Runner` stops after ten million steps, unless told otherwise. ACME would go on until its
  memory is full, or for ever.
- A `?` cannot put a bracket or a quote into the program.
- Brackets, and blocks, can nest only 100 deep. While a program runs, its blocks, macros
  and files can nest 250 deep together.

The [design](https://github.com/lang198x/lang198x/blob/main/docs/plans/acme-front-end.md)
says what comes next.

## How it is tested

- `tests/trials.txt` has over 900 short programs with ACME's own answers. The parser agrees
  with each, apart from mistakes that show only when ACME works out a value.
- `scripts/acme-instructions.py` made the table of instructions. It assembled every form of
  each one in ACME, for each processor.
- The order of operators was compared with ACME on 2,400 random expressions. Each gave the
  same result with brackets around every part, as the tree groups it.
- `tests/values.txt` has over 700 expressions, and over 500 values that `!byte` and its
  relatives write, with ACME's own answers. `scripts/acme-values.py` also compared 10,000
  random expressions with ACME: what it refuses, its warnings, the value, the length of an
  address, and whether the number is an address. All were the same.
- Some results depend on the computer that ACME was built for, such as a shift by 32 or more.
  This crate gives those of ACME on a 64-bit ARM Mac. The last digits of a sine can differ
  between computers.
- `tests/runs.txt` has over 500 whole programs with ACME's bytes, warnings and errors.
  `scripts/acme-runs.py` makes random ones too, and compares them with ACME. After a mistake,
  a `Runner` can report more lines than ACME, or fewer.
- The 876 ACME programs of the [Code198x](https://code198x.com) courses read without a
  complaint. Run, each one gives ACME's bytes and symbols, or is refused as ACME refuses it.
- Fuzzers look for text that makes it panic, lose a character or never end.

## Licence

GPL-2.0-or-later. See [`LICENSE`](LICENSE). The names of the instructions and pseudo opcodes
come from ACME, copyright 1998-2025 Marco Baye, under the same licence.

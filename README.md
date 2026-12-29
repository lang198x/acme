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

To check programs from the command line:

```sh
cargo run --example check -- program.a
```

To use it in a Rust project, run `cargo add lang198x-acme`.

## What it knows

It follows ACME 0.97 at revision 448, with its default options, and all ten of its
processors. It finds:

- mistakes in how a program is written, such as a missing bracket or an unknown pseudo
  opcode
- instructions, and forms of them, that the processor does not have. It follows `!cpu`.

What depends on a value, a macro or another file is *unknown*, not wrong. After a
`!source`, for example, another file may have chosen the processor.

## What it does not do

- It does not run a program, so it gives symbols no values. A program that uses this crate
  must say what they are.
- `parse` cannot say that a symbol is missing, that a number is too big or that a branch is
  too far.
- It does not follow macros, loops or `!source`.
- It checks blocks that ACME skips. ACME does not read what is in `!if 0 { … }`.
- Brackets, and blocks, can nest only 100 deep.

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
- The 876 ACME programs of the [Code198x](https://code198x.com) courses read without a
  complaint.
- A fuzzer looks for text that makes it panic or lose a character.

## Licence

GPL-2.0-or-later. See [`LICENSE`](LICENSE). The names of the instructions and pseudo opcodes
come from ACME, copyright 1998-2025 Marco Baye, under the same licence.

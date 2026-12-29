# Changelog

All notable changes to `lang198x-acme` are recorded here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.4](https://github.com/lang198x/acme/compare/lang198x-acme-v0.1.3...lang198x-acme-v0.1.4) - 2026-12-29

### Fixed

- **Extra text after `!eof` is an error**, as in ACME 0.97. The runner used to stop there without
  saying anything ([#9](https://github.com/lang198x/acme/pull/9)).

## [0.1.3](https://github.com/lang198x/acme/compare/lang198x-acme-v0.1.2...lang198x-acme-v0.1.3) - 2026-12-29

### Added

- **See what a program does, step by step.** `Program::events` lists the bytes a program writes,
  the memory it skips and the names it gives a value, in order. Each has its address and its place
  in the source, and an instruction also has its form. A debugger, a listing or a map of memory
  can be made from it ([#7](https://github.com/lang198x/acme/pull/7)).
- **Know which macro a place is in.** `Location::macro_use` gives the macro's name, and where it
  is made and used ([#7](https://github.com/lang198x/acme/pull/7)).
- **Know what asks for a file.** A `FileRequest` now says where it is in the source, and whether
  the file is source or data ([#7](https://github.com/lang198x/acme/pull/7)).

## [0.1.2](https://github.com/lang198x/acme/compare/lang198x-acme-v0.1.1...lang198x-acme-v0.1.2) - 2026-12-29

### Added

- **Runs whole ACME programs.** `run::Runner` follows conditions, loops, macros, `!source` and
  `?`, and reads the program again until every symbol has a value, as ACME does. The result has
  the bytes and what wrote each of them, the symbols, and ACME's errors and warnings. The caller
  supplies the opcodes and the files through `run::Host`
  ([#5](https://github.com/lang198x/acme/pull/5)).

## [0.1.1](https://github.com/lang198x/acme/compare/lang198x-acme-v0.1.0...lang198x-acme-v0.1.1) - 2026-12-29

### Added

- **Works out ACME's values.** `evaluate` gives what an expression is worth: a number, a string
  or a list, with ACME's mistakes and warnings. `value::Layout` gives the bytes that `!byte`,
  `!text` and their relatives write ([#3](https://github.com/lang198x/acme/pull/3)).

## [0.1.0](https://github.com/lang198x/acme/releases/tag/lang198x-acme-v0.1.0) - 2026-12-29

### Added

- **A parser for ACME 0.97.** It reads a program into a syntax tree that holds every
  character, with a typed view of each part. It reports mistakes in how the program is
  written, and instructions that the processor does not have, for all ten of ACME's
  processors ([#1](https://github.com/lang198x/acme/pull/1)).

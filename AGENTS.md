# lang198x-acme

Read [PRINCIPLES.md](PRINCIPLES.md) first; [MANIFESTO.md](MANIFESTO.md) explains
why and [PRACTICE.md](PRACTICE.md) explains the shared method.

This crate is the ACME assembler family: one parser, with a profile for each version.
Two records bind it:

- Lang198x's [shared syntax layer decision](https://github.com/lang198x/lang198x/blob/main/decisions/shared-syntax-layer.md):
  families, profiles, the tree, testing.
- The [design](https://github.com/lang198x/lang198x/blob/main/docs/plans/acme-front-end.md):
  the order of work, and what is not included.

## Rules that are easy to break

- **ACME decides, faults included.** Its source tells us where to look. A rule that the
  parser relies on also needs a trial in ACME, or a note that it has had none.
- **Profiles name the exact version they describe.** The first is ACME 0.97, at revision
  448 of its repository. The processor is an axis of the profile, because `!cpu` changes it
  in the middle of a file.
- **ACME's tables may be copied,** because it is GPL 2.0 or later. Say so where you do.
- **The tree holds one file, exactly as written.** Macros, loops and `!source` are not
  followed there, and no value is worked out. `evaluate` does that for one expression, and
  `run` for a whole program.
- **The library has no opcodes and opens no files.** A `run::Host` gives it both.
- **For `parse`, unknown is not an error.** What depends on a value, a macro or another file is reported
  as unknown.
- **Parsing never fails and no input panics.**
- **Documentation is plain English,** and every public item is documented.

## Working here

- `scripts/acme-instructions.py` makes `src/instructions/table.rs`, and
  `scripts/acme-trials.py` asks ACME again about `tests/trials.txt`.
  `scripts/acme-opcodes.py` makes `tests/opcodes.txt`. `scripts/acme-runs.py` compares whole
  programs with ACME, and makes `tests/runs.txt`. All need ACME 0.97.
- Rust is pinned in `rust-toolchain.toml`. In sessions that set `RUSTUP_TOOLCHAIN`, run
  cargo with `env -u RUSTUP_TOOLCHAIN` so the pin applies.
- Before pushing: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo llvm-cov --workspace`. CI fails below 95% line coverage.
- Land work through pull requests, rebase-merged. Every commit subject and PR title is a
  conventional commit. A pull request that releases adds a fragment to
  `crates/acme/changelog.d/`.

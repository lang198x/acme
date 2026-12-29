- **Runs whole ACME programs.** `run::Runner` follows conditions, loops, macros, `!source` and
  `?`, and reads the program again until every symbol has a value, as ACME does. The result has
  the bytes and what wrote each of them, the symbols, and ACME's errors and warnings. The caller
  supplies the opcodes and the files through `run::Host`
  ([#5](https://github.com/lang198x/acme/pull/5)).

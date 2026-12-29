- **See what a program does, step by step.** `Program::events` lists the bytes a program writes,
  the memory it skips and the names it gives a value, in order. Each has its address and its place
  in the source, and an instruction also has its form. A debugger, a listing or a map of memory
  can be made from it ([#7](https://github.com/lang198x/acme/pull/7)).
- **Know which macro a place is in.** `Location::macro_use` gives the macro's name, and where it
  is made and used ([#7](https://github.com/lang198x/acme/pull/7)).
- **Know what asks for a file.** A `FileRequest` now says where it is in the source, and whether
  the file is source or data ([#7](https://github.com/lang198x/acme/pull/7)).

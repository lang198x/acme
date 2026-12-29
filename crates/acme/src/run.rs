//! Running a program: what each of its statements does, in order, until every symbol has a
//! value.
//!
//! [`parse`](crate::parse) reads one file as it is written. ACME decides what most of it means
//! only as it goes: which branch of an `!if` counts, how often a loop repeats, what a macro
//! stands for, and what a `?` puts into the text. A [`Runner`] does that. It leaves two things
//! to its [`Host`]: finding files, and knowing the opcodes of the instructions.
//!
//! ```
//! use lang198x_acme::run::{File, FileRequest, Host, Instruction, Runner};
//! use lang198x_acme::Profile;
//!
//! struct Assembler;
//!
//! impl Host for Assembler {
//!     fn opcode(&mut self, instruction: &Instruction) -> Option<Vec<u8>> {
//!         (instruction.name() == "nop").then(|| vec![0xea])
//!     }
//!
//!     fn read(&mut self, _: &FileRequest) -> Option<File> {
//!         None
//!     }
//! }
//!
//! let source = b"*= $c000\n!for i, 1, 3 { !byte i }\nnop\n";
//! let program = Runner::new(Profile::ACME_0_97).run("main.a", source, &mut Assembler);
//! assert!(program.is_accepted());
//! assert_eq!(program.bytes(), (0xc000, vec![1, 2, 3, 0xea]));
//! ```
//!
//! The rules come from ACME's source, mostly `acme.c`, `flow.c`, `global.c`, `macro.c`,
//! `output.c`, `pseudoopcodes.c` and `symbol.c`.

use std::sync::Arc;

use lang198x_syntax::TextRange;

use crate::{Cpu, Mode, Profile, Value};

mod directive;
mod instruction;
mod machine;
mod output;
mod source;
mod symbols;

/// What a program needs from outside.
pub trait Host {
    /// Returns the opcode of an instruction, with any prefix. The runner adds the operand.
    fn opcode(&mut self, instruction: &Instruction<'_>) -> Option<Vec<u8>>;

    /// Finds a file for `!source`, `!binary` or `!convtab`. The runner keeps it for later
    /// passes, so it asks once.
    fn read(&mut self, request: &FileRequest<'_>) -> Option<File>;
}

/// An instruction that needs an opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instruction<'a> {
    name: &'a str,
    cpu: Cpu,
    mode: Option<Mode>,
    operand_size: usize,
}

impl Instruction<'_> {
    /// Returns the name, in small letters.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name
    }

    /// Returns the processor in use.
    #[must_use]
    pub fn cpu(&self) -> Cpu {
        self.cpu
    }

    /// Returns how it says where its value is. A branch, or an instruction such as `mvn` or
    /// `rmb0` that has only one form, has no mode.
    #[must_use]
    pub fn mode(&self) -> Option<Mode> {
        self.mode
    }

    /// Returns how many bytes follow the opcode.
    #[must_use]
    pub fn operand_size(&self) -> usize {
        self.operand_size
    }
}

/// A file that a program asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileRequest<'a> {
    name: &'a str,
    is_library: bool,
    is_source: bool,
    from: &'a str,
    range: TextRange,
}

impl FileRequest<'_> {
    /// Returns the name in the program, with `/` between folders.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name
    }

    /// Whether the name is between `<` and `>`, for a file in ACME's library.
    #[must_use]
    pub fn is_library(&self) -> bool {
        self.is_library
    }

    /// Whether the file is part of the program, as with `!source`. The other files are data.
    #[must_use]
    pub fn is_source(&self) -> bool {
        self.is_source
    }

    /// Returns the statement that asks, in the text of the file [`from`](Self::from).
    #[must_use]
    pub fn range(&self) -> TextRange {
        self.range
    }

    /// Returns the name of the file that asks. ACME 0.97 does not look beside it, but only in
    /// the current folder and in the ones that its `-I` option gives.
    #[must_use]
    pub fn from(&self) -> &str {
        self.from
    }
}

/// A file that a [`Host`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    name: String,
    bytes: Vec<u8>,
}

impl File {
    /// Makes a file. The name says where it was found, for messages and for the files that it
    /// asks for itself.
    #[must_use]
    pub fn new(name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.into(),
            bytes: bytes.into(),
        }
    }
}

/// A place in a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    file: Arc<str>,
    range: TextRange,
    macro_use: Option<Arc<MacroUse>>,
}

/// The use of a macro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroUse {
    name: String,
    definition: Location,
    location: Location,
}

impl MacroUse {
    /// Returns the macro's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns where the macro is made.
    #[must_use]
    pub fn definition(&self) -> &Location {
        &self.definition
    }

    /// Returns where it is used. That can be in another macro.
    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }
}

impl Location {
    /// Returns the name of the file.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// Returns the part of the file's text. If a `?` made the text, this is where the `?` is.
    ///
    /// A file that is not UTF-8 is read as Latin-1, and the range is in the text that this
    /// gives.
    #[must_use]
    pub fn range(&self) -> TextRange {
        self.range
    }

    /// Returns the use of the macro, if the place is in one.
    #[must_use]
    pub fn called_from(&self) -> Option<&Self> {
        self.macro_use().map(MacroUse::location)
    }

    /// Returns the use of the macro with its name, if the place is in one.
    #[must_use]
    pub fn macro_use(&self) -> Option<&MacroUse> {
        self.macro_use.as_deref()
    }
}

/// How much a message matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// Something that the program prints with `!info` or `!debug`.
    Note,
    /// ACME assembles the program, but warns about this.
    Warning,
    /// ACME refuses this.
    Invalid,
    /// This runner cannot do this, though ACME may.
    Unsupported,
}

/// Something that a program or the runner says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    severity: Severity,
    text: String,
    location: Option<Location>,
}

impl Message {
    /// Returns how much it matters.
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// Returns what it says.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns where it is, unless it is about the whole program.
    #[must_use]
    pub fn location(&self) -> Option<&Location> {
        self.location.as_ref()
    }
}

/// Bytes that one statement, or part of one, writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    address: u32,
    program_counter: i32,
    bytes: Vec<u8>,
    instruction: Option<Instruction<'static>>,
    location: Location,
}

impl Chunk {
    /// Returns where the bytes go in memory.
    #[must_use]
    pub fn address(&self) -> u32 {
        self.address
    }

    /// Returns the address that the program sees. Inside `!pseudopc` it is another one.
    #[must_use]
    pub fn program_counter(&self) -> i32 {
        self.program_counter
    }

    /// Returns the bytes, after any `!xor`.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns the instruction, if the bytes are one.
    #[must_use]
    pub fn instruction(&self) -> Option<&Instruction<'static>> {
        self.instruction.as_ref()
    }

    /// Returns the statement that writes them.
    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }
}

/// Memory that `!skip` leaves as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    address: u32,
    program_counter: i32,
    size: u32,
    location: Location,
}

impl Skip {
    /// Returns where it starts in memory.
    #[must_use]
    pub fn address(&self) -> u32 {
        self.address
    }

    /// Returns the address that the program sees.
    #[must_use]
    pub fn program_counter(&self) -> i32 {
        self.program_counter
    }

    /// Returns how many bytes it skips.
    #[must_use]
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Returns the statement.
    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }
}

/// The part of a program that a name with a `.` or `@` belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    number: u32,
    title: Option<Arc<str>>,
}

impl Zone {
    /// Returns its number. The program starts in 0. Zones and uses of macros count together,
    /// and the parts between labels, where a name with an `@` is, count on their own.
    #[must_use]
    pub fn number(&self) -> u32 {
        self.number
    }

    /// Returns the title of the zone, the name of the macro, or the label before the `@`.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
}

/// A label, or a symbol that gets its value from `=`.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    name: String,
    zone: Option<Zone>,
    value: Value,
    address: Option<u32>,
    location: Location,
}

impl Definition {
    /// Returns the name, with its `.` or `@`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns where the name counts, if it starts with a `.` or `@`.
    #[must_use]
    pub fn zone(&self) -> Option<&Zone> {
        self.zone.as_ref()
    }

    /// Returns the value.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// Returns where a label is in memory. Inside `!pseudopc`, its value is another address.
    /// A symbol that gets its value from `=` is nowhere.
    #[must_use]
    pub fn address(&self) -> Option<u32> {
        self.address
    }

    /// Returns the label, or the `=` and what is around it.
    #[must_use]
    pub fn location(&self) -> &Location {
        &self.location
    }
}

/// Something that a program does, for [`Program::events`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Event<'p> {
    /// It writes bytes.
    Write(&'p Chunk),
    /// It leaves out some memory.
    Skip(&'p Skip),
    /// It gives a name its value.
    Define(&'p Definition),
}

/// The place of an [`Event`] in its own list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventIndex {
    Write(usize),
    Skip(usize),
    Define(usize),
}

/// Everything that the last pass does.
#[derive(Debug, Clone, Default, PartialEq)]
struct Record {
    chunks: Vec<Chunk>,
    skips: Vec<Skip>,
    definitions: Vec<Definition>,
    order: Vec<EventIndex>,
}

impl Record {
    fn write(&mut self, chunk: Chunk) {
        self.order.push(EventIndex::Write(self.chunks.len()));
        self.chunks.push(chunk);
    }

    fn skip(&mut self, skip: Skip) {
        self.order.push(EventIndex::Skip(self.skips.len()));
        self.skips.push(skip);
    }

    fn define(&mut self, definition: Definition) {
        self.order.push(EventIndex::Define(self.definitions.len()));
        self.definitions.push(definition);
    }
}

/// A symbol without a `.` or `@`, at the end of a program.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    name: String,
    value: Value,
    is_used: bool,
}

impl Symbol {
    /// Returns the name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the last value.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// Whether the program reads it.
    #[must_use]
    pub fn is_used(&self) -> bool {
        self.is_used
    }
}

/// How ACME starts the file that it writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Format {
    /// With the first byte of the program.
    Plain,
    /// With the address in two bytes, as Commodore's machines want.
    Cbm,
    /// With the address and the size, for the Apple II.
    Apple,
}

/// The file that a program asks for with `!to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    name: String,
    format: Format,
}

impl OutputFile {
    /// Returns the name in the program.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the format.
    #[must_use]
    pub fn format(&self) -> Format {
        self.format
    }
}

/// What a program does.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    is_accepted: bool,
    messages: Vec<Message>,
    record: Record,
    range: std::ops::Range<u32>,
    empty_byte: u8,
    symbols: Vec<Symbol>,
    output_file: Option<OutputFile>,
    symbol_list: Option<String>,
}

impl Program {
    /// Whether the program assembles.
    #[must_use]
    pub fn is_accepted(&self) -> bool {
        self.is_accepted
    }

    /// Returns what there is to say, once for each place.
    #[must_use]
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Returns the bytes in the order that the program writes them. A later one can replace
    /// an earlier one.
    #[must_use]
    pub fn chunks(&self) -> &[Chunk] {
        &self.record.chunks
    }

    /// Returns what the program does, in order: the bytes it writes, the memory it skips, and
    /// the names it gives a value. A debugger or a listing needs them.
    ///
    /// Labels of `+` or `-` are not here, and nor is what can change, such as a symbol of
    /// `!set`. A name that gets the same value twice is here once.
    ///
    /// ```
    /// # use lang198x_acme::run::{File, FileRequest, Host, Instruction, Runner};
    /// # struct Nothing;
    /// # impl Host for Nothing {
    /// #     fn opcode(&mut self, _: &Instruction) -> Option<Vec<u8>> { None }
    /// #     fn read(&mut self, _: &FileRequest) -> Option<File> { None }
    /// # }
    /// use lang198x_acme::Profile;
    /// use lang198x_acme::run::Event;
    ///
    /// let source = b"*= $c000\n!byte 1\nspace !skip 4\n";
    /// let program = Runner::new(Profile::ACME_0_97).run("main.a", source, &mut Nothing);
    /// let label = program.events().find_map(|event| match event {
    ///     Event::Define(one) => Some((one.name(), one.address())),
    ///     _ => None,
    /// });
    /// assert_eq!(label, Some(("space", Some(0xc001))));
    /// ```
    pub fn events(&self) -> impl Iterator<Item = Event<'_>> {
        let record = &self.record;
        record.order.iter().map(|&index| match index {
            EventIndex::Write(at) => Event::Write(&record.chunks[at]),
            EventIndex::Skip(at) => Event::Skip(&record.skips[at]),
            EventIndex::Define(at) => Event::Define(&record.definitions[at]),
        })
    }

    /// Returns the addresses that go into the file. The end is not one of them.
    #[must_use]
    pub fn range(&self) -> std::ops::Range<u32> {
        self.range.clone()
    }

    /// Returns the value of memory that the program does not write, which `!initmem` chooses.
    #[must_use]
    pub fn empty_byte(&self) -> u8 {
        self.empty_byte
    }

    /// Returns the first address, and the bytes from there to the last one.
    #[must_use]
    pub fn bytes(&self) -> (u32, Vec<u8>) {
        let mut memory = vec![self.empty_byte; self.range.len()];
        for chunk in &self.record.chunks {
            for (address, &byte) in (chunk.address..).zip(&chunk.bytes) {
                let place = address.checked_sub(self.range.start);
                if let Some(cell) = place.and_then(|at| memory.get_mut(at as usize)) {
                    *cell = byte;
                }
            }
        }
        (self.range.start, memory)
    }

    /// Returns the symbols without a `.` or `@`, by name.
    #[must_use]
    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }

    /// Returns the file that `!to` asks for.
    #[must_use]
    pub fn output_file(&self) -> Option<&OutputFile> {
        self.output_file.as_ref()
    }

    /// Returns the name of the file that `!symbollist` asks for.
    #[must_use]
    pub fn symbol_list(&self) -> Option<&str> {
        self.symbol_list.as_deref()
    }
}

/// How to run a program.
#[derive(Debug, Clone)]
pub struct Runner {
    profile: Profile,
    symbols: Vec<(String, Value)>,
    max_steps: u64,
}

impl Runner {
    /// How many steps a program can take, unless [`with_max_steps`](Self::with_max_steps) says
    /// otherwise.
    pub const MAX_STEPS: u64 = 10_000_000;

    /// Makes a runner with ACME's default options.
    #[must_use]
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            symbols: Vec::new(),
            max_steps: Self::MAX_STEPS,
        }
    }

    /// Gives a symbol a value before the program starts, as ACME's `-D` option does.
    #[must_use]
    pub fn with_symbol(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.symbols.push((name.into(), value.into()));
        self
    }

    /// Limits the steps that a program can take, over all its passes. Each statement, value
    /// and byte is about one. ACME has no such limit, so `!while 1 { }` never ends there.
    #[must_use]
    pub fn with_max_steps(mut self, steps: u64) -> Self {
        self.max_steps = steps;
        self
    }

    /// Runs a program. `name` is the name of its file.
    ///
    /// ```
    /// # use lang198x_acme::run::{File, FileRequest, Host, Instruction, Runner};
    /// # struct Nothing;
    /// # impl Host for Nothing {
    /// #     fn opcode(&mut self, _: &Instruction) -> Option<Vec<u8>> { None }
    /// #     fn read(&mut self, _: &FileRequest) -> Option<File> { None }
    /// # }
    /// use lang198x_acme::Profile;
    ///
    /// let runner = Runner::new(Profile::ACME_0_97).with_max_steps(1_000);
    /// let program = runner.run("main.a", b"!while 1 { }\n", &mut Nothing);
    /// assert!(!program.is_accepted());
    /// ```
    pub fn run(&self, name: &str, source: &[u8], host: &mut dyn Host) -> Program {
        machine::run(self, name, source, host)
    }
}

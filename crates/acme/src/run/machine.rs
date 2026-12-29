//! The passes, and what each statement does. From ACME's `acme.c`, `flow.c`, `global.c` and
//! `macro.c`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use lang198x_syntax::{Diagnostic, DiagnosticKind, TextRange, TextSize};

use super::output::{Output, Trouble};
use super::source::{Source, Spliced, has_splice};
use super::symbols::{Change, NotSet, SymbolId, Symbols, address, offset};
use super::{
    Definition, File, FileRequest, Host, Instruction, Location, MacroUse, Message, OutputFile,
    Program, Record, Runner, Severity, Symbol,
};
use crate::ast::{
    Assignment, Block, Branch, Do, Expr, For, If, Item, Label, MacroCall, MacroDefinition, Name,
    PseudoOp, Reference, Statement, View, While,
};
use crate::parser::State;
use crate::value::{Encoding, Number};
use crate::{Context, Cpu, NoPseudopc, Value, evaluate, kinds};

/// How often macros, files and passes can nest or repeat, as in ACME.
const MAX_REPEATS: usize = 64;

/// How deeply blocks, macros and files can nest here, all together.
const MAX_DEPTH: usize = 250;

/// How many messages there can be.
const MAX_MESSAGES: usize = 1_000;

/// The run cannot go on. A message says why.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stop;

pub(super) type Step<T = ()> = Result<T, Stop>;

/// What is left of a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    /// The next part has its turn.
    Next,
    /// ACME skips the rest.
    Skip,
}

/// A statement that leaves the blocks around it. ACME finds out only after the next statement,
/// even an empty one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    Break,
    Continue,
    Return,
}

/// Where a statement is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    /// Whether ACME reads it from a copy in memory, as in loops and macros.
    pub(super) is_copy: bool,
    /// Whether it is in a block.
    pub(super) in_block: bool,
}

/// What the start of a statement says about the rest.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Prefixes {
    has_symbol: bool,
    is_indented: bool,
    pub(super) is_address: bool,
    pub(super) no_warnings: bool,
}

#[derive(Debug)]
struct Macro {
    source: Rc<Source>,
    definition: MacroDefinition,
}

/// What a macro has been given.
enum Argument {
    Value(Value),
    Symbol(SymbolId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    First,
    Middle,
    /// The one that writes.
    Last,
    /// The one that only finds what is wrong.
    Errors,
}

/// A message, and its place in a file.
type Said = (Severity, String, Option<(Arc<str>, usize)>);

/// The name, whether it is in the library, whether it is source, and what asks for it.
type FileKey = (String, bool, bool, Arc<str>);

pub(super) struct Machine<'h> {
    pub(super) host: &'h mut dyn Host,
    files: HashMap<FileKey, Option<Rc<File>>>,
    sources: HashMap<Arc<str>, Rc<Source>>,
    next_id: usize,
    /// Statements that are read again for another processor.
    again: HashMap<(usize, usize, Cpu), Rc<Source>>,
    pub(super) symbols: Symbols,
    macros: HashMap<(u32, String), Rc<Macro>>,
    pub(super) output: Output,
    pub(super) encoding: Encoding,
    pub(super) cpu: Cpu,
    pub(super) is_a_long: bool,
    pub(super) is_xy_long: bool,
    pub(super) in_address_block: bool,
    pub(super) in_quiet_block: bool,
    pub(super) prefixes: Prefixes,
    exit: Option<Exit>,
    pub(super) at_end_of_file: bool,
    pass: Pass,
    undefined: usize,
    has_errors: bool,
    messages: Vec<Message>,
    said: HashSet<Said>,
    macro_use: Option<Arc<MacroUse>>,
    macro_depth: usize,
    file_depth: usize,
    depth: usize,
    steps_left: u64,
    pub(super) empty_byte: Option<u8>,
    pub(super) output_file: Option<OutputFile>,
    pub(super) symbol_list: Option<String>,
    runner: &'h Runner,
}

pub(super) fn run(runner: &Runner, name: &str, source: &[u8], host: &mut dyn Host) -> Program {
    let mut machine = Machine {
        host,
        files: HashMap::new(),
        sources: HashMap::new(),
        next_id: 0,
        again: HashMap::new(),
        symbols: Symbols::new(),
        macros: HashMap::new(),
        output: Output::new(None),
        encoding: Encoding::Raw,
        cpu: runner.profile.cpu(),
        is_a_long: false,
        is_xy_long: false,
        in_address_block: false,
        in_quiet_block: false,
        prefixes: Prefixes::default(),
        exit: None,
        at_end_of_file: false,
        pass: Pass::First,
        undefined: 0,
        has_errors: false,
        messages: Vec::new(),
        said: HashSet::new(),
        macro_use: None,
        macro_depth: 0,
        file_depth: 0,
        depth: 0,
        steps_left: runner.max_steps,
        empty_byte: None,
        output_file: None,
        symbol_list: None,
        runner,
    };
    let is_accepted = machine.all_passes(name, source).is_ok() && !machine.has_errors;
    let range = machine.output.file_range();
    let size = |at: i64| u32::try_from(at).unwrap_or(0);
    let record = if is_accepted {
        std::mem::take(&mut machine.output.record)
    } else {
        Record::default()
    };
    Program {
        is_accepted,
        messages: machine.messages,
        range: if is_accepted {
            size(range.start)..size(range.end)
        } else {
            0..0
        },
        record,
        empty_byte: machine.empty_byte.unwrap_or(0),
        symbols: machine
            .symbols
            .globals()
            .into_iter()
            .map(|(name, value, is_used)| Symbol {
                name,
                value,
                is_used,
            })
            .collect(),
        output_file: machine.output_file,
        symbol_list: machine.symbol_list,
    }
}

/// What an expression sees.
struct Values<'m> {
    symbols: &'m mut Symbols,
    output: &'m Output,
    encoding: &'m Encoding,
    source: &'m Source,
}

impl Context for Values<'_> {
    fn symbol(&mut self, name: &str) -> Option<Value> {
        Some(self.symbols.read(name))
    }

    fn anonymous(&mut self, name: &str) -> Option<Value> {
        Some(self.symbols.read_anonymous(name))
    }

    fn program_counter(&mut self) -> Option<Number> {
        Some(address(self.output.program_counter()))
    }

    fn pseudopc(&mut self, name: Option<&str>, levels: usize) -> Result<i32, NoPseudopc> {
        let context = match name {
            Some(name) => self.symbols.pseudopc(name),
            None => Some(Rc::clone(&self.output.pseudopc)),
        };
        offset(context, levels)
    }

    fn encoding(&self) -> &Encoding {
        self.encoding
    }

    fn char_set(&self) -> Option<lang198x_syntax::CharSet> {
        self.source.char_set
    }
}

fn range_of(view: &impl View) -> TextRange {
    view.syntax().text_range()
}

fn text_range(from: usize, to: usize) -> TextRange {
    let size = |at| TextSize::new(u32::try_from(at).unwrap_or(u32::MAX));
    TextRange::new(size(from), size(to)).unwrap_or_default()
}

impl Machine<'_> {
    // Passes.

    fn all_passes(&mut self, name: &str, bytes: &[u8]) -> Step {
        for (name, value) in &self.runner.symbols {
            let id = self.symbols.find(name);
            self.symbols.overwrite(id, Some(value.clone()));
        }
        let main = self.source(name, bytes)?;
        let mut size = None;
        let mut changed = self.pass(Pass::First, &main, &mut size)?;
        let mut before = self.undefined + 1;
        while changed || (self.undefined > 0 && self.undefined < before) {
            before = self.undefined;
            changed = self.pass(Pass::Middle, &main, &mut size)?;
            if self.symbols.pass >= MAX_REPEATS {
                let message = format!("ACME reads a program only {MAX_REPEATS} times");
                return self.stop(None, message);
            }
        }
        if self.undefined == 0 {
            self.pass(Pass::Last, &main, &mut size)?;
        } else {
            self.pass(Pass::Errors, &main, &mut size)?;
            let message = "ACME writes nothing, because it never learned some of the values";
            return self.stop(None, message);
        }
        Ok(())
    }

    /// Goes through the program once. Returns whether its size changed.
    fn pass(&mut self, pass: Pass, main: &Rc<Source>, size: &mut Option<i64>) -> Step<bool> {
        self.pass = pass;
        self.undefined = 0;
        self.symbols.start_pass();
        // ACME makes room for a few bytes even if there were none.
        self.output = Output::new((pass == Pass::Last).then(|| size.unwrap_or(16)));
        self.encoding = Encoding::Raw;
        self.cpu = self.runner.profile.cpu();
        (self.is_a_long, self.is_xy_long) = (false, false);
        self.file(main)?;
        if self.has_errors {
            return Err(Stop);
        }
        let old = std::mem::replace(size, self.output.size());
        Ok(old != *size)
    }

    pub(super) fn is_first_pass(&self) -> bool {
        self.pass == Pass::First
    }

    /// Whether the bytes of this pass count.
    pub(super) fn is_writing(&self) -> bool {
        self.pass == Pass::Last
    }

    // Messages.

    pub(super) fn location(&self, source: &Source, range: TextRange) -> Location {
        Location {
            file: Arc::clone(&source.file),
            range: source.range_in_file(range),
            macro_use: self.macro_use.clone(),
        }
    }

    pub(super) fn say(
        &mut self,
        severity: Severity,
        location: Option<Location>,
        text: impl Into<String>,
    ) {
        let is_error = matches!(severity, Severity::Invalid | Severity::Unsupported);
        self.has_errors |= is_error;
        let text = text.into();
        let place = location
            .as_ref()
            .map(|one| (Arc::clone(&one.file), one.range.start().to_usize()));
        if self.messages.len() < MAX_MESSAGES && self.said.insert((severity, text.clone(), place)) {
            self.messages.push(Message {
                severity,
                text,
                location,
            });
        }
    }

    pub(super) fn invalid(&mut self, source: &Source, range: TextRange, text: impl Into<String>) {
        let location = self.location(source, range);
        self.say(Severity::Invalid, Some(location), text);
    }

    pub(super) fn unsupported(
        &mut self,
        source: &Source,
        range: TextRange,
        text: impl Into<String>,
    ) {
        let location = self.location(source, range);
        self.say(Severity::Unsupported, Some(location), text);
    }

    /// Warns, unless `!nowarn` is in force.
    pub(super) fn warn(&mut self, source: &Source, range: TextRange, text: impl Into<String>) {
        if !self.in_quiet_block && !self.prefixes.no_warnings {
            let location = self.location(source, range);
            self.say(Severity::Warning, Some(location), text);
        }
    }

    /// Warns only in the last pass, when the values are right.
    pub(super) fn warn_last(&mut self, source: &Source, range: TextRange, text: impl Into<String>) {
        if matches!(self.pass, Pass::Last | Pass::Errors) {
            self.warn(source, range, text);
        }
    }

    /// Says something that makes ACME stop at once.
    pub(super) fn stop<T>(
        &mut self,
        location: Option<Location>,
        text: impl Into<String>,
    ) -> Step<T> {
        self.say(Severity::Invalid, location, text);
        Err(Stop)
    }

    pub(super) fn stop_at<T>(
        &mut self,
        source: &Source,
        range: TextRange,
        text: impl Into<String>,
    ) -> Step<T> {
        let location = self.location(source, range);
        self.stop(Some(location), text)
    }

    /// Counts some work, and stops if there is too much of it.
    pub(super) fn work(&mut self, steps: usize) -> Step {
        let steps = u64::try_from(steps).unwrap_or(u64::MAX);
        match self.steps_left.checked_sub(steps) {
            Some(left) => {
                self.steps_left = left;
                Ok(())
            }
            None => {
                let text = "This program takes too many steps. Does a loop ever end?";
                self.say(Severity::Unsupported, None, text);
                Err(Stop)
            }
        }
    }

    pub(super) fn troubles(
        &mut self,
        source: &Source,
        range: TextRange,
        troubles: Vec<Trouble>,
    ) -> Step {
        for trouble in troubles {
            match trouble {
                Trouble::NoAddress => {
                    let text = "The program has not said where this goes. Start it with `*=`";
                    self.invalid(source, range, text);
                }
                Trouble::StartsInside => {
                    self.warn_last(
                        source,
                        range,
                        "This starts inside another part and replaces it",
                    );
                }
                Trouble::Reaches => {
                    self.warn_last(source, range, "This reaches another part and replaces it");
                }
                Trouble::Negative => {
                    return self.stop_at(source, range, "This goes to an address below 0");
                }
                Trouble::Grown => {
                    let text = "ACME fails here, because this is new since its last reading";
                    return self.stop_at(source, range, text);
                }
                Trouble::Full => {
                    return self.stop_at(source, range, "This goes past the end of ACME's memory");
                }
            }
        }
        Ok(())
    }

    /// Passes on what the parser found from one place to another, but not what it found inside
    /// the blocks. Returns whether the text is right.
    pub(super) fn check(
        &mut self,
        source: &Source,
        from: usize,
        to: usize,
        blocks: &[TextRange],
    ) -> bool {
        let found: Vec<Diagnostic> = source
            .diagnostics(from, to)
            .iter()
            .filter(|one| {
                let at = one.range().start();
                one.kind() != DiagnosticKind::Unknown
                    && !blocks
                        .iter()
                        .any(|block| block.start() < at && at < block.end())
            })
            .cloned()
            .collect();
        for one in &found {
            let location = self.location(source, one.range());
            let severity = match one.kind() {
                DiagnosticKind::Unsupported => Severity::Unsupported,
                _ => Severity::Invalid,
            };
            self.say(severity, Some(location), one.message());
        }
        found.is_empty()
    }

    // Files.

    fn new_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    /// Reads a source file, or finds it if an earlier pass has read it.
    fn source(&mut self, name: &str, bytes: &[u8]) -> Step<Rc<Source>> {
        if let Some(source) = self.sources.get(name) {
            return Ok(Rc::clone(source));
        }
        let id = self.new_id();
        self.work(bytes.len() / 16)?;
        match Source::from_file(id, name, bytes, self.runner.profile) {
            Ok(source) => {
                let source = Rc::new(source);
                self.sources
                    .insert(Arc::clone(&source.file), Rc::clone(&source));
                Ok(source)
            }
            Err(error) => {
                self.say(Severity::Unsupported, None, error.to_string());
                Err(Stop)
            }
        }
    }

    /// Asks the host for a file, once.
    pub(super) fn find_file(
        &mut self,
        source: &Source,
        range: TextRange,
        name: String,
        is_library: bool,
        is_source: bool,
    ) -> Option<Rc<File>> {
        let key = (name, is_library, is_source, Arc::clone(&source.file));
        if let Some(found) = self.files.get(&key) {
            return found.clone();
        }
        let found = self
            .host
            .read(&FileRequest {
                name: &key.0,
                is_library,
                is_source,
                from: &source.file,
                range: source.range_in_file(range),
            })
            .map(Rc::new);
        self.files.insert(key, found.clone());
        found
    }

    pub(super) fn include(&mut self, source: &Source, range: TextRange, file: &File) -> Step {
        if self.file_depth == MAX_REPEATS {
            let text = format!("Only {MAX_REPEATS} files can be inside each other");
            return self.stop_at(source, range, text);
        }
        let inner = self.source(&file.name, &file.bytes)?;
        self.file_depth += 1;
        self.enter(source, range)?;
        let prefixes = std::mem::take(&mut self.prefixes);
        self.file(&inner)?;
        self.prefixes = prefixes;
        self.depth -= 1;
        self.file_depth -= 1;
        Ok(())
    }

    fn file(&mut self, source: &Rc<Source>) -> Step {
        let Some(root) = source.root() else {
            return Ok(());
        };
        let frame = Frame {
            is_copy: false,
            in_block: false,
        };
        self.statements(source, root.statements(), frame)?;
        self.at_end_of_file = false;
        // What the parser says about a `}` that is too much is in no statement.
        let ranges: Vec<_> = root.statements().map(|one| range_of(&one)).collect();
        let lost: Vec<Diagnostic> = source
            .diagnostics(0, source.text.len() + 1)
            .iter()
            .filter(|one| one.kind() == DiagnosticKind::Invalid)
            .filter(|one| {
                let at = one.range().start();
                let before = ranges.partition_point(|range| range.start() <= at);
                before == 0 || ranges[before - 1].end() < at
            })
            .cloned()
            .collect();
        for one in lost {
            self.invalid(source, one.range(), one.message());
        }
        Ok(())
    }

    /// Goes one level deeper.
    fn enter(&mut self, source: &Source, range: TextRange) -> Step {
        if self.depth == MAX_DEPTH {
            let text = format!("Blocks, macros and files can nest only {MAX_DEPTH} deep here");
            self.unsupported(source, range, text);
            return Err(Stop);
        }
        self.depth += 1;
        Ok(())
    }

    // Blocks.

    fn statements(
        &mut self,
        source: &Rc<Source>,
        statements: impl Iterator<Item = Statement>,
        frame: Frame,
    ) -> Step {
        for statement in statements {
            self.statement(source, &statement, frame)?;
            self.output.end_statement();
            if self.exit.is_some() || self.at_end_of_file {
                break;
            }
        }
        Ok(())
    }

    /// Runs a block once.
    pub(super) fn block(&mut self, source: &Rc<Source>, block: &Block, frame: Frame) -> Step {
        let range = range_of(block);
        self.work(1)?;
        let inside = &source.text[range.start().to_usize() + 1..];
        let starts_empty = inside
            .trim_start_matches(crate::parser::is_blank)
            .starts_with(['\r', '\n', ':', ';', '/']);
        // ACME is still leaving another block, and an empty statement is a statement.
        if self.exit.is_some() && starts_empty {
            return Ok(());
        }
        self.enter(source, range)?;
        let prefixes = std::mem::take(&mut self.prefixes);
        let frame = Frame {
            in_block: true,
            ..frame
        };
        self.statements(source, block.statements(), frame)?;
        self.prefixes = prefixes;
        self.depth -= 1;
        Ok(())
    }

    /// Runs a block that a loop or a macro has copied.
    fn copied_block(&mut self, source: &Rc<Source>, block: &Block) -> Step {
        let frame = Frame {
            is_copy: true,
            in_block: true,
        };
        self.block(source, block, frame)
    }

    pub(super) fn leave(&mut self, source: &Source, range: TextRange, exit: Exit) -> Step {
        if self.exit.is_some() {
            let text = "ACME fails here, because it is still leaving another block";
            return self.stop_at(source, range, text);
        }
        self.exit = Some(exit);
        Ok(())
    }

    /// Returns whether a loop goes on after its block.
    fn goes_on(&mut self) -> bool {
        match self.exit {
            Some(Exit::Break) => {
                self.exit = None;
                false
            }
            Some(Exit::Continue) => {
                self.exit = None;
                true
            }
            // ACME does not leave the loop, but every round ends after its first statement.
            Some(Exit::Return) | None => true,
        }
    }

    // Statements.

    fn statement(&mut self, source: &Rc<Source>, statement: &Statement, frame: Frame) -> Step {
        self.work(1)?;
        let range = range_of(statement);
        let (start, end) = (range.start().to_usize(), range.end().to_usize());
        self.prefixes = Prefixes {
            is_indented: source.text[..start].ends_with(crate::parser::is_blank),
            ..Prefixes::default()
        };
        let Some(state) = source.state(start) else {
            return Ok(());
        };
        if source.has_question && has_splice(&source.text[start..end], false) {
            let is_if = matches!(statement.items().next(), Some(Item::If(_)));
            if !is_if || has_splice(&source.text[start..end], true) {
                return self.spliced(source, (start, end), "", state, frame);
            }
        }
        if state.cpu_is_sure && state.cpu == self.cpu {
            return self.items(source, statement, frame).map(|_| ());
        }
        let key = (source.id, start, self.cpu);
        let again = match self.again.get(&key) {
            Some(again) => Rc::clone(again),
            None => {
                let again = self.read_again(source, source.copy(start, end), state)?;
                self.again.insert(key, Rc::clone(&again));
                again
            }
        };
        match again.root().and_then(|root| root.statements().next()) {
            Some(statement) => self.items(&again, &statement, frame).map(|_| ()),
            None => Ok(()),
        }
    }

    fn read_again(&mut self, source: &Source, text: Spliced, state: State) -> Step<Rc<Source>> {
        let id = self.new_id();
        let state = State {
            cpu: self.cpu,
            ..state
        };
        self.work(text.len() / 16)?;
        match source.again(id, text, state) {
            Ok(source) => Ok(source),
            Err(error) => {
                self.say(Severity::Unsupported, None, error.to_string());
                Err(Stop)
            }
        }
    }

    /// Runs a statement with a `?` in it. A label at its start can change what the `?` means,
    /// so each part has its turn before the next one is read.
    fn spliced(
        &mut self,
        source: &Rc<Source>,
        (mut from, to): (usize, usize),
        prefix: &str,
        state: State,
        frame: Frame,
    ) -> Step {
        loop {
            let symbols = &mut self.symbols;
            // An `!if` reads its later conditions only after its blocks.
            let only_first = prefix == "!" || source.text[from..to].trim_start().starts_with("!if");
            let text = source.splice(from, to, prefix, only_first, &mut |name| {
                symbols.peek(name).cloned()
            });
            let problems = text.problems.clone();
            let new = self.read_again(source, text, state)?;
            let first = new.root().and_then(|root| root.statements().next());
            let next = first
                .as_ref()
                .and_then(|statement| statement.items().next())
                .filter(|item| {
                    matches!(item, Item::Label(_))
                        || matches!(item, Item::PseudoOp(op) if op.block().is_none())
                        || matches!(item, Item::If(one)
                            if one.branches().all(|branch| branch.block().is_none()))
                })
                .and_then(|item| {
                    let end = range_of(&item).end().to_usize();
                    let is_last = new.text[end..].trim().is_empty();
                    let next = new.place_after(end).filter(|_| !is_last)?;
                    Some((item, end, next))
                });
            let end = next.as_ref().map_or(usize::MAX, |next| next.1);
            for one in problems.iter().filter(|one| one.at <= end) {
                let range = text_range(one.raw.0, one.raw.1);
                if one.problem.is_unsupported() {
                    self.unsupported(source, range, one.problem.message());
                } else {
                    self.invalid(source, range, one.problem.message());
                }
            }
            if problems.iter().any(|one| one.at <= end) {
                return Ok(());
            }
            let Some((item, end, next)) = next else {
                return match first {
                    Some(statement) => self.items(&new, &statement, frame).map(|_| ()),
                    None => Ok(()),
                };
            };
            if !self.check(&new, 0, end, &[]) || self.item(&new, &item, frame)? == Flow::Skip {
                return Ok(());
            }
            from = next;
        }
    }

    fn items(&mut self, source: &Rc<Source>, statement: &Statement, frame: Frame) -> Step<Flow> {
        let range = range_of(statement);
        let mut at = range.start().to_usize();
        for item in statement.items() {
            let end = item.syntax().text_range().end().to_usize();
            // An `!if` checks its own branches, because ACME does not read all of them.
            let is_right = matches!(item, Item::If(_))
                || self.check(source, at, end, &blocks_in(item.syntax()));
            at = end;
            let goes_on = match &item {
                Item::Label(_) | Item::Assignment(_) => true,
                // ACME refuses `!al` for most processors, but goes on with its block.
                Item::PseudoOp(op) => is_register_size(op),
                _ => false,
            };
            if (is_right || goes_on) && self.item(source, &item, frame)? == Flow::Skip {
                return Ok(Flow::Skip);
            }
        }
        self.check(
            source,
            at,
            range.end().to_usize() + 1,
            &blocks_in(statement.syntax()),
        );
        Ok(Flow::Next)
    }

    fn item(&mut self, source: &Rc<Source>, item: &Item, frame: Frame) -> Step<Flow> {
        match item {
            Item::Label(label) => self.label(source, label)?,
            Item::Assignment(assignment) => {
                if self.first_symbol(source, range_of(assignment)) {
                    self.assign(source, assignment, Change::Nothing)?;
                }
            }
            Item::SetPc(set) => self.set_address(source, set)?,
            Item::Instruction(instruction) => self.instruction(source, instruction)?,
            Item::MacroCall(call) => self.call(source, call)?,
            Item::MacroDefinition(definition) => self.define_macro(source, definition)?,
            Item::PseudoOp(op) => return self.directive(source, op, frame),
            Item::If(one) => return self.choose(source, one, frame),
            Item::For(one) => self.count(source, one)?,
            Item::Do(one) => self.repeat(source, one)?,
            Item::While(one) => self.repeat_while(source, one)?,
        }
        Ok(Flow::Next)
    }

    // Values.

    /// Works out an expression. `must_know` is for the places where ACME needs the value now.
    fn evaluate(&mut self, source: &Source, expression: &Expr, must_know: bool) -> Step<Value> {
        let found = evaluate(
            expression,
            &mut Values {
                symbols: &mut self.symbols,
                output: &self.output,
                encoding: &self.encoding,
                source,
            },
        );
        self.work(1 + found.weight())?;
        self.undefined += found.undefined_count();
        let needs_symbols = must_know || self.pass == Pass::Errors;
        for one in found.diagnostics() {
            match one.kind() {
                DiagnosticKind::Unknown if !needs_symbols => {}
                DiagnosticKind::Unsupported => {
                    self.unsupported(source, one.range(), one.message());
                }
                _ => self.invalid(source, one.range(), one.message()),
            }
        }
        for one in found.warnings() {
            self.warn_last(source, one.range(), one.message());
        }
        Ok(found.into_value())
    }

    pub(super) fn any(&mut self, source: &Source, expression: &Expr) -> Step<Value> {
        self.evaluate(source, expression, false)
    }

    /// Works out a whole number, which may not be known yet.
    pub(super) fn whole(&mut self, source: &Source, expression: &Expr) -> Step<Number> {
        let value = self.evaluate(source, expression, false)?;
        Ok(match value.to_whole(&self.encoding) {
            Ok(number) => number,
            Err(error) => {
                self.invalid(source, range_of(expression), error.to_string());
                0.into()
            }
        })
    }

    /// Works out a whole number that has to be known now.
    pub(super) fn known(&mut self, source: &Source, expression: &Expr) -> Step<Number> {
        let range = range_of(expression);
        let value = self.evaluate(source, expression, true)?;
        match value.to_whole(&self.encoding) {
            Ok(number) if number.is_defined() => Ok(number),
            Ok(_) => self.stop_at(source, range, "ACME has to know this value here"),
            Err(error) => self.stop_at(source, range, error.to_string()),
        }
    }

    // Symbols.

    /// Checks that a statement has only one symbol in front.
    fn first_symbol(&mut self, source: &Source, range: TextRange) -> bool {
        if self.prefixes.has_symbol {
            self.invalid(
                source,
                range,
                "This is no instruction, and a statement can have only one label",
            );
        }
        !std::mem::replace(&mut self.prefixes.has_symbol, true)
    }

    fn set(
        &mut self,
        source: &Source,
        range: TextRange,
        id: SymbolId,
        value: Value,
        change: Change,
    ) {
        let location = self.location(source, range);
        let pseudopc = Rc::clone(&self.output.pseudopc);
        let result = self
            .symbols
            .set(id, value, change, &pseudopc, Some(location));
        self.not_set(source, range, result);
    }

    /// Keeps a name that has its value for good, the first time that the last pass has it.
    fn define(
        &mut self,
        source: &Source,
        range: TextRange,
        name: &str,
        id: SymbolId,
        address: Option<u32>,
        is_new: bool,
    ) {
        if !is_new || !self.output.is_kept {
            return;
        }
        let Some(value) = self.symbols.value(id).cloned() else {
            return;
        };
        let definition = Definition {
            name: name.to_owned(),
            zone: self.symbols.zone(name),
            value,
            address,
            location: self.location(source, range),
        };
        self.output.record.define(definition);
    }

    fn set_size(&mut self, source: &Source, range: TextRange, id: SymbolId, size: Option<u8>) {
        if let Some(size) = size {
            let result = self.symbols.set_size(id, size);
            self.not_set(source, range, result);
        }
    }

    fn not_set(&mut self, source: &Source, range: TextRange, result: Result<(), NotSet>) {
        let text = match result {
            Ok(()) => return,
            Err(NotSet::Defined(Some(before))) => {
                self.invalid(source, range, "This symbol already has another value");
                let text = "The symbol got its other value here";
                return self.say(Severity::Note, Some(before), text);
            }
            Err(NotSet::Defined(None)) => "This symbol already has another value",
            Err(NotSet::TooLate) => "This size comes too late, because the symbol is in use",
            Err(NotSet::SizeOfOther) => "Only a number can have a size",
            Err(NotSet::TooDeep) => {
                return self.unsupported(source, range, "The lists here nest too deeply");
            }
        };
        self.invalid(source, range, text);
    }

    fn label(&mut self, source: &Source, label: &Label) -> Step {
        let range = range_of(label);
        if !self.first_symbol(source, range) {
            return Ok(());
        }
        if self.prefixes.is_indented {
            self.warn_last(source, range, "This label is not at the start of its line");
        }
        let Some(name) = label.name() else {
            return Ok(());
        };
        let value = address(self.output.program_counter());
        if !value.is_defined() {
            if self.pass == Pass::Errors {
                self.invalid(
                    source,
                    range,
                    "This label has no address, because `*` has none",
                );
            }
            self.undefined += 1;
        }
        let (id, change) = match name.text().as_bytes() {
            [b'-', ..] => (self.symbols.find(name.text()), Change::Value),
            [b'+', ..] => {
                let name = self.symbols.make_forward(name.text());
                (self.symbols.find(&name), Change::Nothing)
            }
            _ => (self.symbols.find(name.text()), Change::Nothing),
        };
        let is_new = !self.symbols.is_set_in_pass(id);
        self.set(source, range, id, value.into(), change);
        self.set_size(source, range, id, label.size());
        if !name.text().starts_with(['+', '-']) {
            let address = self.output.real_address();
            self.define(source, range, name.text(), id, address, is_new);
        }
        if self.symbols.is_global(name.text()) {
            self.symbols.start_cheap(name.text());
        }
        Ok(())
    }

    pub(super) fn assign(
        &mut self,
        source: &Source,
        assignment: &Assignment,
        change: Change,
    ) -> Step {
        let (Some(name), Some(expression)) =
            (assignment.target().and_then(name_of), assignment.value())
        else {
            return Ok(());
        };
        let range = range_of(assignment);
        let id = self.symbols.find(&name);
        let mut value = self.any(source, &expression)?;
        self.work(value.weight().0)?;
        if let Value::Number(number) = &mut value
            && (self.in_address_block || self.prefixes.is_address)
        {
            *number = number.as_address();
        }
        let is_new = change == Change::Nothing && !self.symbols.is_set_in_pass(id);
        self.set(source, range, id, value, change);
        self.set_size(source, range, id, assignment.size());
        self.define(source, range, &name, id, None, is_new);
        Ok(())
    }

    // Conditions and loops.

    fn choose(&mut self, source: &Rc<Source>, one: &If, frame: Frame) -> Step<Flow> {
        let end = range_of(one).end().to_usize();
        let mut has_run = false;
        for (number, branch) in one.branches().enumerate() {
            let range = range_of(&branch);
            let start = range.start().to_usize();
            let words = branch.words();
            let has_condition = words.last().is_some_and(|word| word != "else");
            // ACME does not read the condition once a block has run.
            if has_run && has_condition {
                if source.has_question && has_splice(&source.text[start..], true) {
                    self.check_splices(source, start, end);
                }
                continue;
            }
            if number > 0 && source.has_question && has_splice(&source.text[start..end], true) {
                return self.else_spliced(source, &branch, end, frame);
            }
            // What follows a condition without a block is a part of it if ACME cannot read it.
            let len = range.end().to_usize() + usize::from(branch.block().is_none());
            if !self.check(source, start, len, &blocks_in(branch.syntax())) {
                return Ok(Flow::Skip);
            }
            let block = branch.block();
            let condition = match (words.last().map(String::as_str), branch.condition()) {
                (Some("if" | "elif"), Some(value)) => self.known(source, &value)?.to_integer() != 0,
                (Some("ifdef"), Some(name)) => {
                    name_of(name).is_some_and(|name| self.symbols.is_defined(&name))
                }
                (Some("ifndef"), Some(name)) => {
                    !name_of(name).is_some_and(|name| self.symbols.is_defined(&name))
                }
                _ => true,
            };
            let Some(block) = block else {
                // It is only for the rest of the statement.
                return Ok(if condition { Flow::Next } else { Flow::Skip });
            };
            if condition && !has_run {
                has_run = true;
                self.block(source, &block, frame)?;
                if self.at_end_of_file {
                    return Ok(Flow::Skip);
                }
            }
        }
        Ok(Flow::Next)
    }

    /// Reports each `?` that has no value, in a condition that does not count.
    fn check_splices(&mut self, source: &Rc<Source>, from: usize, to: usize) {
        let symbols = &mut self.symbols;
        let text = source.splice(from, to, "", true, &mut |name| symbols.peek(name).cloned());
        for one in text.problems {
            let range = text_range(one.raw.0, one.raw.1);
            self.invalid(source, range, one.problem.message());
        }
    }

    /// Goes on with an `else if` whose condition has a `?` in it, as a new `!if`.
    fn else_spliced(
        &mut self,
        source: &Rc<Source>,
        branch: &Branch,
        end: usize,
        frame: Frame,
    ) -> Step<Flow> {
        let last = crate::ast::keywords(branch.syntax()).last();
        let (Some(word), Some(state)) = (last, self.state_of(source, branch)) else {
            return Ok(Flow::Skip);
        };
        let range = word.text_range();
        let is_elif = word.text().eq_ignore_ascii_case("elif");
        let (from, prefix) = if is_elif {
            (range.end().to_usize(), "!if")
        } else {
            (range.start().to_usize(), "!")
        };
        self.spliced(source, (from, end), prefix, state, frame)?;
        Ok(Flow::Skip)
    }

    /// Returns what the parser knew at the statement of a branch.
    fn state_of(&self, source: &Source, branch: &Branch) -> Option<State> {
        let statement = branch.syntax().ancestors().find_map(Statement::cast)?;
        source.state(range_of(&statement).start().to_usize())
    }

    fn count(&mut self, source: &Rc<Source>, one: &For) -> Step {
        let (Some(name), Some(block)) = (one.counter().and_then(name_of), one.block()) else {
            return Ok(());
        };
        let range = one
            .counter()
            .map_or_else(|| range_of(one), |counter| range_of(&counter));
        let id = self.symbols.find(&name);
        let values: Vec<Expr> = one.values().collect();
        let is_list = crate::ast::keywords(one.syntax()).next().is_some();
        if is_list {
            let Some(values) = values.first() else {
                return Ok(());
            };
            return self.go_through(source, range, id, values, &block);
        }
        let Some(first) = values.first() else {
            return Ok(());
        };
        let argument = self.known(source, first)?;
        let (from, to) = if let Some(last) = values.get(1) {
            (
                argument.to_integer(),
                self.known(source, last)?.to_integer(),
            )
        } else {
            self.warn_last(source, range, "This is the old form of `!for`");
            if argument.to_integer() < 0 {
                return self.stop_at(
                    source,
                    range_of(first),
                    "A loop cannot run less than 0 times",
                );
            }
            (1, argument.to_integer())
        };
        let start = Number::counter(0, argument.address_count());
        self.set(source, range, id, start.into(), Change::Value);
        self.set_size(source, range, id, one.size());
        self.symbols.mark_read(id);
        let Some(Value::Number(counter)) = self.symbols.value(id).cloned() else {
            return Ok(());
        };
        let is_old = values.len() == 1;
        let step = if is_old || from <= to { 1 } else { -1 };
        let mut rounds = if is_old {
            i64::from(to)
        } else {
            1 + (i64::from(to) - i64::from(from)).abs()
        };
        let mut now = from;
        while rounds > 0 {
            rounds -= 1;
            self.symbols
                .overwrite(id, Some(counter.with_integer(now).into()));
            self.copied_block(source, &block)?;
            now = now.wrapping_add(step);
            if !self.goes_on() {
                break;
            }
        }
        if !is_old {
            self.symbols
                .overwrite(id, Some(counter.with_integer(now).into()));
        }
        Ok(())
    }

    /// Runs a block for each item of a list, or for each character of a string.
    fn go_through(
        &mut self,
        source: &Rc<Source>,
        range: TextRange,
        id: SymbolId,
        expression: &Expr,
        block: &Block,
    ) -> Step {
        let items = match self.any(source, expression)? {
            Value::List(items) => items,
            Value::String(text) => {
                for byte in text {
                    let number = i32::from(self.encoding.encode(byte));
                    self.set(source, range, id, number.into(), Change::Anything);
                    self.copied_block(source, block)?;
                    if !self.goes_on() {
                        break;
                    }
                }
                return Ok(());
            }
            Value::Number(_) => {
                let text = "A loop can go only through a list or a string";
                self.invalid(source, range_of(expression), text);
                return Ok(());
            }
        };
        for item in items {
            self.set(source, range, id, item, Change::Anything);
            self.copied_block(source, block)?;
            if !self.goes_on() {
                break;
            }
        }
        Ok(())
    }

    fn repeat(&mut self, source: &Rc<Source>, one: &Do) -> Step {
        let Some(block) = one.block() else {
            return Ok(());
        };
        let place = range_of(&block).start();
        let condition = |is_before: bool| {
            one.conditions()
                .find(|condition| (range_of(condition).start() < place) == is_before)
                .and_then(|condition| {
                    let word = condition.keyword()?;
                    let is_until = word.text().eq_ignore_ascii_case("until");
                    Some((condition.value()?, is_until))
                })
        };
        let (before, after) = (condition(true), condition(false));
        self.repeat_between(source, before.as_ref(), &block, after.as_ref())
    }

    fn repeat_while(&mut self, source: &Rc<Source>, one: &While) -> Step {
        match (one.condition(), one.block()) {
            (Some(value), Some(block)) => {
                self.repeat_between(source, Some(&(value, false)), &block, None)
            }
            _ => Ok(()),
        }
    }

    fn repeat_between(
        &mut self,
        source: &Rc<Source>,
        before: Option<&(Expr, bool)>,
        block: &Block,
        after: Option<&(Expr, bool)>,
    ) -> Step {
        while self.is_met(source, before)? {
            self.copied_block(source, block)?;
            if !self.goes_on() || !self.is_met(source, after)? {
                break;
            }
        }
        Ok(())
    }

    fn is_met(&mut self, source: &Source, condition: Option<&(Expr, bool)>) -> Step<bool> {
        let Some((value, is_until)) = condition else {
            return Ok(true);
        };
        Ok((self.known(source, value)?.to_integer() != 0) != *is_until)
    }

    // Macros.

    fn define_macro(&mut self, source: &Rc<Source>, definition: &MacroDefinition) -> Step {
        if !self.is_first_pass() {
            return Ok(());
        }
        let Some(name) = definition.name().and_then(name_of) else {
            return Ok(());
        };
        let kinds = definition.parameters().map(|one| {
            if Reference::cast(one).is_some() {
                '~'
            } else {
                ','
            }
        });
        let key = self.macro_key(name, kinds);
        if let Some(first) = self.macros.get(&key).cloned() {
            let range = definition
                .name()
                .map_or_else(|| range_of(definition), |name| range_of(&name));
            self.invalid(
                source,
                range,
                "There is a macro with this name and these values already",
            );
            let location = self.location(&first.source, range_of(&first.definition));
            self.say(Severity::Note, Some(location), "The other macro is here");
        }
        let new = Macro {
            source: Rc::clone(source),
            definition: definition.clone(),
        };
        self.macros.insert(key, Rc::new(new));
        Ok(())
    }

    /// Returns what ACME finds a macro by: its scope, its name, and the kinds of its values.
    fn macro_key(&self, name: String, kinds: impl Iterator<Item = char>) -> (u32, String) {
        let scope = self.symbols.scope(&name);
        let mut key = name;
        key.push(' ');
        key.extend(kinds);
        (scope, key)
    }

    fn call(&mut self, source: &Rc<Source>, call: &MacroCall) -> Step {
        let range = range_of(call);
        let Some(name) = call.name().and_then(name_of) else {
            return Ok(());
        };
        if self.macro_depth == MAX_REPEATS {
            let text = format!(
                "Only {MAX_REPEATS} macros can be inside each other. Does this one use itself?"
            );
            return self.stop_at(source, range, text);
        }
        let mut arguments = Vec::new();
        for argument in call.arguments() {
            if let Some(reference) = Reference::cast(argument.clone()) {
                let Some(name) = reference.name().and_then(name_of) else {
                    return Ok(());
                };
                arguments.push(Argument::Symbol(self.symbols.find(&name)));
            } else if let Some(value) = Expr::cast(argument) {
                let value = self.any(source, &value)?;
                self.work(value.weight().0)?;
                arguments.push(Argument::Value(value));
            }
        }
        let kinds = arguments.iter().map(|one| match one {
            Argument::Symbol(_) => '~',
            Argument::Value(_) => ',',
        });
        let key = self.macro_key(name.clone(), kinds);
        let Some(found) = self.macros.get(&key).cloned() else {
            let text = "There is no macro with this name and these values before here";
            self.invalid(source, range, text);
            return Ok(());
        };
        let Some(block) = found.definition.block() else {
            return Ok(());
        };
        let section = self.symbols.section;
        self.symbols.start_zone(Some(&name));
        self.symbols.start_cheap(&name);
        for (parameter, argument) in found.definition.parameters().zip(arguments) {
            let range = parameter.text_range();
            match argument {
                Argument::Symbol(symbol) => {
                    let name = Reference::cast(parameter).and_then(|one| one.name());
                    if let Some(name) = name.and_then(name_of)
                        && self.symbols.link(&name, symbol)
                        && self.is_first_pass()
                    {
                        self.invalid(&found.source, range, "The macro has this name already");
                    }
                }
                Argument::Value(value) => {
                    if let Some(name) = Name::cast(parameter).and_then(|one| one.ident()) {
                        let id = self.symbols.find(name.text());
                        self.symbols.overwrite(id, Some(value));
                    }
                }
            }
        }
        let here = MacroUse {
            name,
            definition: Location {
                file: Arc::clone(&found.source.file),
                range: found.source.range_in_file(range_of(&found.definition)),
                macro_use: None,
            },
            location: self.location(source, range),
        };
        let macro_use = self.macro_use.replace(Arc::new(here));
        self.macro_depth += 1;
        let done = self.copied_block(&found.source, &block);
        self.macro_depth -= 1;
        self.macro_use = macro_use;
        done?;
        if self.exit == Some(Exit::Return) {
            self.exit = None;
        }
        self.symbols.section = section;
        Ok(())
    }

    // For the other parts of the machine.

    pub(super) fn write(&mut self, source: &Source, range: TextRange, bytes: &[u8]) -> Step {
        self.write_instruction(source, range, bytes, None)
    }

    pub(super) fn write_instruction(
        &mut self,
        source: &Source,
        range: TextRange,
        bytes: &[u8],
        instruction: Option<Instruction<'static>>,
    ) -> Step {
        self.work(bytes.len())?;
        let location = self.location(source, range);
        let mut troubles = Vec::new();
        self.output
            .write(bytes, instruction, &location, &mut troubles);
        self.troubles(source, range, troubles)
    }

    pub(super) fn block_of(
        &mut self,
        source: &Rc<Source>,
        op: &PseudoOp,
        frame: Frame,
    ) -> Step<bool> {
        match op.block() {
            Some(block) => {
                self.block(source, &block, frame)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

/// Returns the name of a symbol, if no `?` is in it.
pub(super) fn name_of(expression: Expr) -> Option<String> {
    match expression {
        Expr::Name(name) => name.ident().map(|token| token.text().to_owned()),
        _ => None,
    }
}

/// Whether a pseudo opcode chooses the size of the 65816's registers.
fn is_register_size(op: &PseudoOp) -> bool {
    op.name().is_some_and(|name| {
        let name = &name.text()[1..];
        ["al", "as", "rl", "rs"]
            .iter()
            .any(|one| name.eq_ignore_ascii_case(one))
    })
}

/// Returns the blocks in a part of a statement, but not the blocks in those.
fn blocks_in(node: &lang198x_syntax::SyntaxNode) -> Vec<TextRange> {
    let mut found = Vec::new();
    for child in node
        .children()
        .filter_map(lang198x_syntax::SyntaxElement::into_node)
    {
        match child.kind() {
            kinds::BLOCK => found.push(child.text_range()),
            kinds::BRANCH | kinds::IF | lang198x_syntax::SyntaxKind::ERROR => {
                found.extend(blocks_in(&child));
            }
            kinds::STATEMENT => {}
            _ if node.kind() == kinds::STATEMENT => found.extend(blocks_in(&child)),
            _ => {}
        }
    }
    found
}

//! Building a syntax tree, as ACME reads a program.
//!
//! ACME splits its source as it goes, because what a character means depends on what came
//! before it: `%` starts a binary number or gives a remainder. The parser does the same, so
//! there is no list of tokens before the tree. The rules come from ACME's source, mostly
//! `global.c`, `alu.c`, `mnemo.c` and `pseudoopcodes.c`.

use std::{error::Error, fmt};

use lang198x_syntax::{
    BuildError, Checkpoint, Diagnostic, DiagnosticKind, DiagnosticOutsideText, Parse, SyntaxKind,
    TextRange, TextSize, TreeBuilder,
};

use crate::{Cpu, Profile, kinds};

mod expression;
pub(crate) use expression::FUNCTIONS;
mod instruction;
mod name;
mod pseudo_op;

/// How deeply expressions, and blocks, can nest. The limits keep the parser well inside a
/// thread's stack.
const MAX_DEPTH: usize = 100;

/// Reads a program into a syntax tree, with what is wrong and what cannot be known.
///
/// The tree holds the whole text, whatever is in it.
///
/// ```
/// use lang198x_acme::{Profile, parse};
///
/// let found = parse("start lda #%..##..## : bne start\n", Profile::ACME_0_97)?;
/// assert!(found.diagnostics().is_empty());
/// # Ok::<(), lang198x_acme::ParseError>(())
/// ```
///
/// # Errors
///
/// Returns an error if the text is 4 GiB or longer.
pub fn parse(text: &str, profile: Profile) -> Result<Parse, ParseError> {
    parse_part(text, State::start(profile.cpu()), true).map(|(parse, _)| parse)
}

/// What the parser knows where a statement starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct State {
    /// Where the statement starts.
    pub(crate) at: usize,
    pub(crate) cpu: Cpu,
    /// Whether nothing outside the text so far can have changed the processor.
    pub(crate) cpu_is_sure: bool,
    pub(crate) place: Place,
}

impl State {
    /// Returns what a file starts with.
    pub(crate) fn start(cpu: Cpu) -> Self {
        Self {
            at: 0,
            cpu,
            cpu_is_sure: true,
            place: Place::default(),
        }
    }
}

/// Reads a whole file, or a statement from one. Also returns the state at the start of each
/// statement, in their order.
pub(crate) fn parse_part(
    text: &str,
    start: State,
    is_file: bool,
) -> Result<(Parse, Vec<State>), ParseError> {
    let mut parser = Parser {
        text,
        at: 0,
        tree: TreeBuilder::new(text),
        diagnostics: Vec::new(),
        states: Vec::new(),
        cpu: start.cpu,
        cpu_is_sure: start.cpu_is_sure,
        macro_sets_cpu: false,
        place: start.place,
        blocks: 0,
        depth: 0,
        open_parens: 0,
    };
    parser.tree.start_node(kinds::SOURCE_FILE);
    if is_file {
        parser.first_line();
    }
    loop {
        parser.statements();
        if parser.peek() != Some('}') {
            break;
        }
        parser.invalid_here("There is no `{` for this `}`");
        parser.take(SyntaxKind::ERROR, 1);
    }
    parser.tree.finish_node();
    let tree = parser.tree.finish().map_err(ParseError::Build)?;
    parser.diagnostics.sort_by_key(|one| one.range().start());
    let parse = Parse::new(tree, parser.diagnostics).map_err(ParseError::Diagnostic)?;
    Ok((parse, parser.states))
}

/// Why a program could not become a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseError {
    /// The tree could not be built.
    Build(BuildError),
    /// A diagnostic did not fit the text.
    Diagnostic(DiagnosticOutsideText),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(error) => error.fmt(f),
            Self::Diagnostic(error) => error.fmt(f),
        }
    }
}

impl Error for ParseError {}

/// Something did not fit, and has a diagnostic. The rest of the statement is skipped.
#[derive(Debug, Clone, Copy)]
struct Skip;

type Step<T = ()> = Result<T, Skip>;

/// What the blocks around a statement allow.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Place {
    pub(crate) in_loop: bool,
    pub(crate) in_macro: bool,
}

struct Parser<'t> {
    text: &'t str,
    /// How much of the text is in the tree.
    at: usize,
    tree: TreeBuilder<'t>,
    diagnostics: Vec<Diagnostic>,
    states: Vec<State>,
    cpu: Cpu,
    /// Whether nothing outside the text so far can have changed the processor.
    cpu_is_sure: bool,
    /// Whether a macro has changed the processor for what follows its use.
    macro_sets_cpu: bool,
    place: Place,
    /// How many blocks are open.
    blocks: usize,
    /// How deeply the current expression nests.
    depth: usize,
    /// How many brackets the current expression has left open.
    open_parens: usize,
}

/// Returns whether a character can start a name.
pub(crate) const fn starts_name(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

/// Returns whether a character can be in a name.
pub(crate) const fn continues_name(c: char) -> bool {
    starts_name(c) || c.is_ascii_digit()
}

pub(crate) const fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

impl<'t> Parser<'t> {
    // Looking at the text.

    fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// The character that is `skip` bytes on, if those bytes are plain ASCII.
    fn peek_at(&self, skip: usize) -> Option<char> {
        self.rest().get(skip..)?.chars().next()
    }

    /// How many bytes from here have characters that fit.
    fn span(&self, fits: impl Fn(char) -> bool) -> usize {
        let rest = self.rest();
        rest.find(|c| !fits(c)).unwrap_or(rest.len())
    }

    /// What follows the blanks.
    fn after_blanks(&self) -> &'t str {
        self.rest().trim_start_matches(is_blank)
    }

    /// The next character after any blanks.
    fn next(&self) -> Option<char> {
        self.after_blanks().chars().next()
    }

    /// Whether the statement ends here, or after some blanks. ACME takes a `}` as the end of
    /// the statement in front of it.
    fn at_end(&self) -> bool {
        ends(self.after_blanks())
    }

    /// The text of a word from here, without moving.
    fn word(&self) -> &'t str {
        &self.rest()[..self.span(continues_name)]
    }

    // Adding to the tree.

    fn take(&mut self, kind: SyntaxKind, len: usize) {
        if len == 0 {
            return;
        }
        // The text fits in 4 GiB, or the builder has refused it already.
        self.tree
            .token(kind, TextSize::new(u32::try_from(len).unwrap_or(u32::MAX)));
        self.at += len;
    }

    fn blanks(&mut self) {
        self.take(SyntaxKind::WHITESPACE, self.span(is_blank));
    }

    /// Adds a node with whatever `inside` adds, even if it stops early.
    fn node<T>(&mut self, kind: SyntaxKind, inside: impl FnOnce(&mut Self) -> Step<T>) -> Step<T> {
        self.tree.start_node(kind);
        let done = inside(self);
        self.tree.finish_node();
        done
    }

    /// Adds a node that starts at a place that was saved before.
    fn node_at<T>(
        &mut self,
        start: Checkpoint,
        kind: SyntaxKind,
        inside: impl FnOnce(&mut Self) -> Step<T>,
    ) -> Step<T> {
        self.tree.start_node_at(start, kind);
        let done = inside(self);
        self.tree.finish_node();
        done
    }

    // Saying what is wrong.

    fn report(&mut self, kind: DiagnosticKind, from: usize, to: usize, message: impl Into<String>) {
        let size = |at| TextSize::new(u32::try_from(at).unwrap_or(u32::MAX));
        if let Some(range) = TextRange::new(size(from), size(to)) {
            self.diagnostics.push(Diagnostic::new(kind, range, message));
        }
    }

    fn invalid(&mut self, from: usize, to: usize, message: impl Into<String>) {
        self.report(DiagnosticKind::Invalid, from, to, message);
    }

    /// Reports the next character, or the end of the text.
    fn invalid_here(&mut self, message: impl Into<String>) {
        let len = match self.peek() {
            Some('\r' | '\n') | None => 0,
            Some(c) => c.len_utf8(),
        };
        self.invalid(self.at, self.at + len, message);
    }

    /// Reports the next character, and gives up on the statement.
    fn fail<T>(&mut self, message: impl Into<String>) -> Step<T> {
        self.blanks();
        self.invalid_here(message);
        Err(Skip)
    }

    /// Takes one character, which must be there.
    fn expect(&mut self, c: char, kind: SyntaxKind) -> Step {
        self.blanks();
        if self.peek() != Some(c) {
            return self.fail(format!("Expected `{c}` here"));
        }
        self.take(kind, 1);
        Ok(())
    }

    /// Takes a comma, if there is one, with the blanks on both sides.
    fn comma(&mut self) -> bool {
        if self.next() != Some(',') {
            return false;
        }
        self.blanks();
        self.take(kinds::COMMA, 1);
        self.blanks();
        true
    }

    /// Checks that nothing is left of the statement.
    fn end(&mut self) -> Step {
        if self.at_end() {
            return Ok(());
        }
        self.blanks();
        if self.peek() == Some('?') {
            return self.depends_on_splice();
        }
        let found = self.peek().unwrap_or_default();
        self.fail(format!(
            "Expected the end of the statement, but found `{found}`"
        ))
    }

    /// Gives up on the statement, because a `?` can put anything here.
    fn depends_on_splice<T>(&mut self) -> Step<T> {
        // The `?` can follow the start of a word.
        self.report(
            DiagnosticKind::Unknown,
            self.at,
            self.at + self.word().len() + 1,
            "What this means depends on the value that `?` puts here",
        );
        Err(Skip)
    }

    // Statements.

    /// The start of a file, which can have a mark or a first line that ACME skips.
    fn first_line(&mut self) {
        if self.peek() == Some('\u{feff}') {
            self.take(kinds::BYTE_ORDER_MARK, '\u{feff}'.len_utf8());
        } else if self.peek() == Some('#') {
            self.take(SyntaxKind::COMMENT, self.span(|c| !is_line_end(c)));
        }
    }

    /// Reads statements up to a `}` or the end of the text.
    fn statements(&mut self) {
        loop {
            self.blanks();
            let rest = self.rest();
            match self.peek() {
                None | Some('}') => return,
                Some('\r') if rest.starts_with("\r\n") => self.take(SyntaxKind::NEWLINE, 2),
                Some('\r' | '\n') => self.take(SyntaxKind::NEWLINE, 1),
                Some(':') => self.take(kinds::COLON, 1),
                Some(_) if starts_comment(rest) => {
                    self.take(SyntaxKind::COMMENT, self.span(|c| !is_line_end(c)));
                }
                Some(_) => self.statement(),
            }
        }
    }

    fn statement(&mut self) {
        self.states.push(State {
            at: self.at,
            cpu: self.cpu,
            cpu_is_sure: self.cpu_is_sure,
            place: self.place,
        });
        self.tree.start_node(kinds::STATEMENT);
        let mut has_symbol = false;
        while !self.at_end() {
            self.blanks();
            if self.part(&mut has_symbol).is_err() {
                self.skip_rest();
            }
        }
        self.tree.finish_node();
    }

    /// Reads a label, or what follows it. A statement can have one symbol before the rest.
    fn part(&mut self, has_symbol: &mut bool) -> Step {
        let rest = self.rest();
        match self.peek() {
            Some('!') => self.pseudo_op(),
            Some('*') => self.set_program_counter(),
            Some('+')
                if self
                    .peek_at(1)
                    .is_some_and(|c| continues_name(c) || matches!(c, '.' | '@' | '?')) =>
            {
                self.macro_call()
            }
            Some(sign @ ('+' | '-')) => {
                self.first_symbol(has_symbol)?;
                self.node(kinds::LABEL, |p| {
                    p.take(kinds::ANONYMOUS, p.span(|c| c == sign));
                    Ok(())
                })
            }
            Some('.' | '@') => {
                self.first_symbol(has_symbol)?;
                self.define()
            }
            Some(c) if starts_name(c) || c == '?' => self.instruction_or_symbol(has_symbol),
            _ if rest.starts_with('{') => self.fail("A `{` cannot start a statement"),
            Some('\0') => self.fail("A program cannot have a NUL character in it"),
            _ => self.fail("A statement cannot start with this"),
        }
    }

    /// Notes the symbol of a statement, which can have only one.
    fn first_symbol(&mut self, has_symbol: &mut bool) -> Step {
        if *has_symbol {
            return self
                .fail("A statement can have only one label, and this is not an instruction");
        }
        *has_symbol = true;
        Ok(())
    }

    /// Reads a label, or a symbol with its value.
    fn define(&mut self) -> Step {
        let start = self.tree.checkpoint();
        self.name()?;
        self.define_from(start)
    }

    /// Reads what follows the name of a new symbol.
    fn define_from(&mut self, start: Checkpoint) -> Step {
        let sized = self.size();
        if sized.is_ok() && self.next() == Some('=') {
            return self.node_at(start, kinds::ASSIGNMENT, |p| {
                p.blanks();
                p.take(kinds::EQUALS, 1);
                p.value()?;
                p.end()
            });
        }
        self.node_at(start, kinds::LABEL, |_| sized.map(|_| ()))
    }

    /// `*=$1000`
    fn set_program_counter(&mut self) -> Step {
        self.node(kinds::SET_PC, |p| {
            p.take(kinds::STAR, 1);
            p.expect('=', kinds::EQUALS)?;
            p.value()?;
            while p.comma() {
                p.keyword(
                    &["overlay", "invisible", "outfilestart"],
                    "Expected `overlay`, `invisible` or `outfilestart`",
                )?;
            }
            p.end()
        })
    }

    /// `+name 1, ~result`
    fn macro_call(&mut self) -> Step {
        self.node(kinds::MACRO_CALL, |p| {
            p.take(kinds::PLUS, 1);
            p.name()?;
            if !p.at_end() {
                loop {
                    p.blanks();
                    if p.peek() == Some('~') {
                        p.reference(true)?;
                    } else {
                        p.value()?;
                    }
                    if !p.comma() {
                        break;
                    }
                }
            }
            p.end()?;
            if p.macro_sets_cpu {
                p.cpu_is_sure = false;
            }
            Ok(())
        })
    }

    /// `~name`. Only the use of a macro can have blanks between them.
    fn reference(&mut self, can_have_blanks: bool) -> Step {
        self.node(kinds::REFERENCE, |p| {
            p.take(kinds::TILDE, 1);
            if can_have_blanks {
                p.blanks();
            }
            p.name()
        })
    }

    /// Reads a block. What it says about the processor stays in force after it.
    fn block(&mut self, place: Place) -> Step {
        self.blanks();
        if self.peek() != Some('{') {
            return self.fail("Expected `{` here");
        }
        let start = self.at;
        self.tree.start_node(kinds::BLOCK);
        self.take(kinds::L_BRACE, 1);
        if self.blocks == MAX_DEPTH {
            self.report(
                DiagnosticKind::Unsupported,
                start,
                start + 1,
                format!("Blocks can nest only {MAX_DEPTH} deep here"),
            );
            self.take(SyntaxKind::VERBATIM, block_len(self.rest()));
        } else {
            let outside = std::mem::replace(&mut self.place, place);
            self.blocks += 1;
            self.statements();
            self.blocks -= 1;
            self.place = outside;
        }
        let closed = self.peek() == Some('}');
        if closed {
            self.take(kinds::R_BRACE, 1);
        } else {
            self.invalid(start, start + 1, "This `{` has no `}`");
        }
        self.tree.finish_node();
        // Nothing can follow the end of the text, so there is nothing to skip.
        Ok(())
    }

    /// Puts what is left of a statement in the tree, after a mistake. Its blocks are still
    /// read, so that a mistake before one does not spoil what is in it.
    fn skip_rest(&mut self) {
        self.blanks();
        if self.at_end() {
            return;
        }
        self.tree.start_node(SyntaxKind::ERROR);
        while !self.at_end() {
            match self.peek() {
                Some('{') => {
                    // The block has said what is wrong in it.
                    let _ = self.block(self.place);
                }
                Some(quote @ ('"' | '\'')) => {
                    let (len, _) = quoted_len(self.rest(), quote);
                    self.take(SyntaxKind::ERROR, len);
                }
                Some(c) if is_blank(c) => self.blanks(),
                Some(c) => {
                    let word = self.span(continues_name);
                    self.take(SyntaxKind::ERROR, word.max(c.len_utf8()));
                }
                None => break,
            }
        }
        self.tree.finish_node();
    }
}

const fn is_line_end(c: char) -> bool {
    matches!(c, '\r' | '\n')
}

fn starts_comment(text: &str) -> bool {
    text.starts_with(';') || text.starts_with("//")
}

/// Whether a statement ends where this text starts.
fn ends(text: &str) -> bool {
    text.is_empty() || text.starts_with(['\r', '\n', ':', '}']) || starts_comment(text)
}

/// The length of text in quotes with both its quotes, and whether it has the second one. A
/// line's end stops it, and a backslash takes away what the next character means.
pub(crate) fn quoted_len(text: &str, closing: char) -> (usize, bool) {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        if is_line_end(c) {
            return (at, false);
        }
        if escaped {
            escaped = false;
        } else if c == closing {
            return (at + 1, true);
        } else if c == '\\' {
            escaped = true;
        }
    }
    (text.len(), false)
}

/// The length of what is in a block, from after its `{` to before its `}`.
pub(crate) fn block_len(text: &str) -> usize {
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        match c {
            '"' | '\'' => {
                at += quoted_len(&text[at..], c).0;
                continue;
            }
            '{' => depth += 1,
            '}' if depth == 0 => break,
            '}' => depth -= 1,
            _ if starts_comment(&text[at..]) => {
                let rest = &text[at..];
                at += rest.find(is_line_end).unwrap_or(rest.len());
                continue;
            }
            _ => {}
        }
        at += c.len_utf8();
    }
    at
}

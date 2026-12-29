//! The statements that start with `!`. ACME calls them pseudo opcodes.

use lang198x_syntax::SyntaxKind;

use super::{Parser, Place, Skip, Step, continues_name, quoted_len, starts_name};
use crate::pseudo_ops::{self, PseudoOp};
use crate::{Cpu, kinds};

impl<'t> Parser<'t> {
    /// Reads a pseudo opcode. Those that change only one statement leave the rest of it.
    pub(super) fn pseudo_op(&mut self) -> Step {
        let rest = &self.rest()[1..];
        let len = rest.find(|c| !continues_name(c)).unwrap_or(rest.len());
        let name = &rest[..len];
        if rest[len..].starts_with('?') {
            return self.depends_on_splice();
        }
        let Some(op) = pseudo_ops::find(name) else {
            let message = if name.is_empty() {
                "Expected the name of a pseudo opcode after `!`".to_owned()
            } else {
                format!("ACME has no pseudo opcode `!{name}`")
            };
            self.invalid(self.at, self.at + 1 + len, message);
            return Err(Skip);
        };
        let kind = match op {
            PseudoOp::If | PseudoOp::IfDef | PseudoOp::IfNotDef => return self.if_chain(op, len),
            PseudoOp::Macro => kinds::MACRO_DEFINITION,
            PseudoOp::For => kinds::FOR,
            PseudoOp::Do => kinds::DO,
            PseudoOp::While => kinds::WHILE,
            _ => kinds::PSEUDO_OP,
        };
        let from = self.at;
        self.node(kind, |p| {
            p.take(kinds::PSEUDO_OP_NAME, 1 + len);
            p.arguments(op, from)
        })?;
        if op == PseudoOp::EndOfFile && self.blocks == 0 {
            self.take(SyntaxKind::VERBATIM, self.rest().len());
        }
        Ok(())
    }

    /// Reads what follows the name.
    fn arguments(&mut self, op: PseudoOp, from: usize) -> Step {
        match op {
            PseudoOp::Values => self.values()?,
            PseudoOp::Value => self.value()?,
            PseudoOp::Nothing => {}
            PseudoOp::Fill => {
                self.value()?;
                if self.comma() {
                    self.value()?;
                }
            }
            PseudoOp::Align => {
                self.value()?;
                self.expect(',', kinds::COMMA)?;
                self.value()?;
                if self.comma() {
                    self.value()?;
                }
            }
            PseudoOp::ValueThenValues => {
                self.value()?;
                self.expect(',', kinds::COMMA)?;
                self.values()?;
            }
            PseudoOp::Hex => self.hex_digits()?,
            PseudoOp::To => {
                self.output_file()?;
                if self.comma() {
                    self.keyword(
                        &["plain", "cbm", "apple"],
                        "Expected `plain`, `cbm` or `apple`",
                    )?;
                }
            }
            PseudoOp::SymbolList => self.output_file()?,
            PseudoOp::Binary => self.binary()?,
            PseudoOp::Source => {
                self.input_file()?;
                // The other file can choose a processor.
                self.cpu_is_sure = false;
            }
            PseudoOp::ConversionTable => {
                self.conversion_table()?;
                self.optional_block()?;
            }
            PseudoOp::Xor => {
                self.value()?;
                self.optional_block()?;
            }
            PseudoOp::PseudoPc => {
                self.value()?;
                if !self.optional_block()? {
                    self.invalid(from, self.at, "`!pseudopc` needs a block");
                }
            }
            PseudoOp::Cpu => self.cpu()?,
            PseudoOp::LongRegisters => {
                if !self.cpu.has_long_registers() {
                    let message = format!("The {} has no 16-bit registers", self.cpu.name());
                    self.report_for_cpu(from, message);
                }
                self.optional_block()?;
            }
            PseudoOp::ShortRegisters => {
                self.optional_block()?;
            }
            PseudoOp::Set => self.set()?,
            PseudoOp::Zone => self.zone()?,
            PseudoOp::Subzone => {
                self.invalid(from, self.at, "ACME 0.97 has `!zone` in place of this");
                self.zone()?;
            }
            PseudoOp::Cbm => {
                self.invalid(from, self.at, "ACME 0.97 has `!ct pet` in place of this");
            }
            PseudoOp::RealPc => {
                self.invalid(
                    from,
                    self.at,
                    "ACME 0.97 has no `!realpc`, because `!pseudopc` needs a block",
                );
            }
            PseudoOp::Prefix => {
                if !self.optional_block()? {
                    // It is only for this statement, which goes on.
                    return Ok(());
                }
            }
            PseudoOp::Break => {
                if !self.place.in_loop {
                    self.invalid(from, self.at, "This is only for loops");
                }
            }
            PseudoOp::Return => {
                if !self.place.in_macro {
                    self.invalid(from, self.at, "This is only for macros");
                }
            }
            PseudoOp::EndOfFile => {
                // ACME reads nothing after this statement, not even a stray `}`.
                if self.next() != Some('}') {
                    self.end()?;
                }
            }
            PseudoOp::Macro => self.macro_definition()?,
            PseudoOp::For => self.for_loop()?,
            PseudoOp::Do => {
                self.condition()?;
                self.loop_block()?;
                self.condition()?;
            }
            PseudoOp::While => {
                self.value()?;
                self.loop_block()?;
            }
            // `if_chain` reads these.
            PseudoOp::If | PseudoOp::IfDef | PseudoOp::IfNotDef => {}
        }
        self.end()
    }

    /// Reads a block if there is one. The processor goes back to what it was only for `!cpu`.
    fn optional_block(&mut self) -> Step<bool> {
        if self.next() != Some('{') {
            return Ok(false);
        }
        self.block(self.place)?;
        Ok(true)
    }

    /// Reads a block that may not run, or may run more than once.
    fn maybe_block(&mut self, place: Place) -> Step {
        let before = (self.cpu, self.cpu_is_sure);
        self.block(place)?;
        if before != (self.cpu, self.cpu_is_sure) {
            (self.cpu, self.cpu_is_sure) = (before.0, false);
        }
        Ok(())
    }

    fn loop_block(&mut self) -> Step {
        self.maybe_block(Place {
            in_loop: true,
            ..self.place
        })
    }

    // Conditions and loops.

    fn if_chain(&mut self, first: PseudoOp, len: usize) -> Step {
        self.node(kinds::IF, |p| {
            let mut op = Some(first);
            let mut is_first = true;
            loop {
                let done = p.node(kinds::BRANCH, |p| {
                    if is_first {
                        p.take(kinds::PSEUDO_OP_NAME, 1 + len);
                    } else {
                        op = p.else_branch()?;
                    }
                    match op {
                        Some(PseudoOp::If) => p.value()?,
                        Some(_) => {
                            p.blanks();
                            p.name()?;
                            if p.next() != Some('{') {
                                // It is only for this statement, which goes on.
                                return Ok(true);
                            }
                        }
                        None => {}
                    }
                    p.maybe_block(p.place)?;
                    Ok(op.is_none())
                })?;
                if p.at_end() {
                    return Ok(());
                }
                if done {
                    // What follows an `else` block is a mistake. What follows an `!ifdef`
                    // with no block is the rest of the statement.
                    return if op.is_none() { p.end() } else { Ok(()) };
                }
                p.blanks();
                is_first = false;
            }
        })
    }

    /// Reads `else`, `elif` or `else if` and the like. Returns what kind of condition follows.
    fn else_branch(&mut self) -> Step<Option<PseudoOp>> {
        let word = self.keyword(&["else", "elif"], "Expected `else`, `elif` or the end")?;
        if word == "elif" {
            return Ok(Some(PseudoOp::If));
        }
        if self.next() == Some('{') {
            return Ok(None);
        }
        let word = self.keyword(
            &["if", "ifdef", "ifndef"],
            "Expected `{`, `if`, `ifdef` or `ifndef`",
        )?;
        Ok(pseudo_ops::find(word))
    }

    /// Reads `while` or `until` and its value, if they are there.
    fn condition(&mut self) -> Step {
        if self.at_end() || self.next() == Some('{') {
            return Ok(());
        }
        self.blanks();
        self.node(kinds::CONDITION, |p| {
            p.keyword(&["while", "until"], "Expected `while`, `until` or a block")?;
            p.value()
        })
    }

    fn for_loop(&mut self) -> Step {
        self.blanks();
        self.name()?;
        let from = self.at;
        let size = self.size()?;
        let to = self.at;
        if self.comma() {
            self.value()?;
            if self.comma() {
                self.value()?;
            }
        } else {
            self.keyword(&["in"], "Expected `,` or `in`")?;
            if size.is_some() {
                self.invalid(from, to, "Only a loop that counts can have a size");
            }
            self.value()?;
        }
        self.loop_block()
    }

    fn macro_definition(&mut self) -> Step {
        self.blanks();
        self.name()?;
        self.blanks();
        if self.peek() != Some('{') {
            loop {
                if self.peek() == Some('~') {
                    self.reference(false)?;
                } else {
                    self.name()?;
                }
                if !self.comma() {
                    break;
                }
            }
        }
        // The macro runs with the processor of the place that uses it.
        let before = (self.cpu, self.cpu_is_sure);
        self.cpu_is_sure = false;
        self.block(Place {
            in_loop: false,
            in_macro: true,
        })?;
        if self.cpu != before.0 || self.cpu_is_sure {
            self.macro_sets_cpu = true;
        }
        (self.cpu, self.cpu_is_sure) = before;
        Ok(())
    }

    // Smaller things.

    fn cpu(&mut self) -> Step {
        let before = (self.cpu, self.cpu_is_sure);
        let word = self.word_after_blanks();
        if self.after_blanks()[word.len()..].starts_with('?') {
            self.cpu_is_sure = false;
            self.blanks();
            self.splices(kinds::KEYWORD, word.len())?;
        } else if let Some(cpu) = Cpu::from_name(word) {
            self.blanks();
            self.take(kinds::KEYWORD, word.len());
            (self.cpu, self.cpu_is_sure) = (cpu, true);
        } else {
            self.blanks();
            self.invalid(self.at, self.at + word.len(), "ACME has no such processor");
            return Err(Skip);
        }
        if self.optional_block()? {
            (self.cpu, self.cpu_is_sure) = before;
        }
        Ok(())
    }

    fn word_after_blanks(&self) -> &'t str {
        let rest = self.after_blanks();
        &rest[..rest.find(|c| !continues_name(c)).unwrap_or(rest.len())]
    }

    fn set(&mut self) -> Step {
        self.blanks();
        self.node(kinds::ASSIGNMENT, |p| {
            p.name()?;
            p.size()?;
            p.expect('=', kinds::EQUALS)?;
            p.value()
        })
    }

    /// `!zone title { … }`. Both the title and the block can be missing.
    fn zone(&mut self) -> Step {
        let len = self.word_after_blanks().len();
        let has_splice = self.after_blanks()[len..].starts_with('?');
        if has_splice {
            self.blanks();
            self.spliced(kinds::IDENT, len)?;
        } else if len > 0 {
            self.blanks();
            self.plain_name(len)?;
        }
        self.optional_block()?;
        Ok(())
    }

    /// `!hex 00 1f a9ff`. Blanks can only be between bytes.
    fn hex_digits(&mut self) -> Step {
        while !self.at_end() {
            self.blanks();
            let len = self.span(|c| c.is_ascii_hexdigit());
            if len == 0 {
                if self.peek() == Some('?') {
                    return self.depends_on_splice();
                }
                return self.fail("Expected a hexadecimal digit here");
            }
            if len % 2 == 1 && self.peek_at(len) != Some('?') {
                self.invalid(self.at, self.at + len, "Each byte needs two digits");
            }
            self.take(kinds::HEX_DIGITS, len);
        }
        Ok(())
    }

    fn output_file(&mut self) -> Step {
        if self.next() == Some('<') {
            return self.fail("ACME cannot write to its library");
        }
        self.value()
    }

    /// `"name"`, or `<name>` for a file in ACME's library.
    fn input_file(&mut self) -> Step {
        if self.next() != Some('<') {
            return self.value();
        }
        self.blanks();
        let from = self.at;
        let (len, is_closed) = quoted_len(self.rest(), '>');
        if !is_closed {
            self.invalid(from, from + len, "The `<` has no `>`");
            self.take(kinds::UNTERMINATED, len);
            return Err(Skip);
        }
        let inside = &self.rest()[1..len - 1];
        if inside.is_empty() {
            self.invalid(from, from + len, "Expected the name of a file");
        }
        self.escapes(inside, from + 1);
        self.take(kinds::LIBRARY_PATH, len);
        Ok(())
    }

    /// `!bin "name", size, skip`. The size can be missing.
    fn binary(&mut self) -> Step {
        self.input_file()?;
        if !self.comma() {
            return Ok(());
        }
        if self.peek() != Some(',') && !self.at_end() {
            self.value()?;
        }
        if self.comma() && !self.at_end() {
            self.value()?;
        }
        Ok(())
    }

    /// `!ct pet`, `!ct "name"` or `!ct file="name"`.
    fn conversion_table(&mut self) -> Step {
        if !self.next().is_some_and(starts_name) {
            if matches!(self.next(), Some('<' | '"')) {
                return self.input_file();
            }
            return self.fail("Expected `pet`, `raw`, `scr` or the name of a file");
        }
        let word = self.keyword(
            &["pet", "raw", "scr", "file"],
            "Expected `pet`, `raw`, `scr` or `file`",
        )?;
        if word == "file" {
            self.expect('=', kinds::EQUALS)?;
            self.input_file()?;
        }
        Ok(())
    }
}

//! Instructions and their operands.

use lang198x_syntax::DiagnosticKind;

use super::{Parser, Step, continues_name, starts_name};
use crate::instructions::{self, Mode, Row, Shape};
use crate::kinds;

impl Parser<'_> {
    /// Reads an instruction, or a symbol if the processor has no instruction of that name.
    pub(super) fn instruction_or_symbol(&mut self, has_symbol: &mut bool) -> Step {
        let word = self.word();
        if self.peek_at(word.len()) == Some('?') {
            return self.spliced_statement(has_symbol);
        }
        if let Some(row) = instructions::find(word, self.cpu) {
            return self.instruction(row, word.len());
        }
        if !instructions::rows(word).is_empty() && (*has_symbol || self.has_operand(word.len())) {
            return self.instruction_of_another(word);
        }
        self.first_symbol(has_symbol)?;
        self.define()
    }

    /// Whether what follows a name can only be an operand, and not the rest of a statement
    /// with the name as its label.
    fn has_operand(&self, len: usize) -> bool {
        let after = &self.rest()[len..];
        // A size can follow the name of a symbol too.
        let after = match after.as_bytes() {
            [b'+', b'1'..=b'3', ..] => &after[2..],
            _ => after,
        };
        let after = after.trim_start_matches(super::is_blank);
        if super::ends(after) {
            return false;
        }
        let mut chars = after.chars();
        match chars.next() {
            Some('=' | '!') => false,
            Some('+') => !chars
                .next()
                .is_some_and(|c| continues_name(c) || matches!(c, '.' | '@')),
            Some('*') => !chars.as_str().trim_start().starts_with('='),
            Some(c) if starts_name(c) => {
                let len = after.find(|c| !continues_name(c)).unwrap_or(after.len());
                instructions::rows(&after[..len]).is_empty()
            }
            _ => true,
        }
    }

    /// Reads a statement whose name has a `?` in it, such as `ld?register #0`.
    fn spliced_statement(&mut self, has_symbol: &mut bool) -> Step {
        let from = self.at;
        let start = self.tree.checkpoint();
        self.name()?;
        let to = self.at;
        let after = self.next();
        if self.peek() == Some('+') || after == Some('=') || self.at_end() || after == Some('!') {
            *has_symbol = true;
            return self.define_from(start);
        }
        self.report(
            DiagnosticKind::Unknown,
            from,
            to,
            "This is an instruction or a label, depending on the value that `?` puts here",
        );
        self.node_at(start, kinds::INSTRUCTION, |p| p.operand().map(|_| ()))
    }

    /// Reads an instruction that some processor has, but not this one.
    fn instruction_of_another(&mut self, word: &str) -> Step {
        let (kind, message) = if self.cpu_is_sure {
            let message = format!("The {} does not have `{word}`", self.cpu.name());
            (DiagnosticKind::Invalid, message)
        } else {
            let message = format!(
                "The {} does not have `{word}`, but another file or a macro may choose the processor",
                self.cpu.name()
            );
            (DiagnosticKind::Unknown, message)
        };
        self.report(kind, self.at, self.at + word.len(), message);
        self.node(kinds::INSTRUCTION, |p| {
            p.take(kinds::MNEMONIC, word.len());
            // Any processor's operands will do, because the name has been reported.
            match instructions::rows(word)[0].shape {
                Shape::Memory | Shape::Reserved => {
                    p.size()?;
                    p.operand().map(|_| ())
                }
                shape => p.operands(shape),
            }
        })
    }

    fn instruction(&mut self, row: &'static Row, len: usize) -> Step {
        let from = self.at;
        self.node(kinds::INSTRUCTION, |p| {
            p.take(kinds::MNEMONIC, len);
            match row.shape {
                Shape::Memory => {
                    let size = p.size()?;
                    let mode = p.operand()?;
                    p.check_mode(row, mode, size, from);
                    Ok(())
                }
                Shape::Reserved => {
                    let message = format!(
                        "The {} uses the byte of `{}` to start other instructions",
                        p.cpu.name(),
                        row.name
                    );
                    p.report_for_cpu(from, message);
                    p.end()
                }
                shape => p.operands(shape),
            }
        })
    }

    /// Reads the operands of an instruction that has one form.
    fn operands(&mut self, shape: Shape) -> Step {
        match shape {
            Shape::Memory | Shape::Nothing | Shape::Reserved => {}
            Shape::ZeroPage | Shape::Near | Shape::Far | Shape::Farther => {
                self.node(kinds::OPERAND, Self::value)?;
            }
            Shape::BitBranch => {
                self.node(kinds::OPERAND, Self::value)?;
                self.expect(',', kinds::COMMA)?;
                self.node(kinds::OPERAND, Self::value)?;
            }
            Shape::Move => {
                let from = self.at;
                let first = self.bank()?;
                self.expect(',', kinds::COMMA)?;
                let second = self.bank()?;
                if first != second {
                    self.invalid(
                        from,
                        self.at,
                        "Either both banks have a `#`, or neither has",
                    );
                }
            }
        }
        self.end()
    }

    /// Reads one bank of `mvn` or `mvp`, and returns whether it has a `#`.
    fn bank(&mut self) -> Step<bool> {
        self.blanks();
        self.node(kinds::OPERAND, |p| {
            let has_hash = p.peek() == Some('#');
            if has_hash {
                p.take(kinds::HASH, 1);
            }
            p.value()?;
            Ok(has_hash)
        })
    }

    /// Reads the operand of an instruction that has several forms. Gives nothing for a mix
    /// of brackets and registers that no instruction has.
    fn operand(&mut self) -> Step<Option<Mode>> {
        if self.at_end() {
            return Ok(Some(Mode::Implied));
        }
        self.blanks();
        let mode = self.node(kinds::OPERAND, |p| match p.peek() {
            Some('#') => {
                p.take(kinds::HASH, 1);
                p.value()?;
                Ok(Some(Mode::Immediate))
            }
            Some('[') => {
                p.take(kinds::L_BRACK, 1);
                p.value()?;
                p.expect(']', kinds::R_BRACK)?;
                let register = p.register()?;
                Ok(Mode::from_parts(true, false, None, register))
            }
            _ => {
                let (in_parens, is_open) = p.address()?;
                let mut inside = None;
                if is_open {
                    inside = p.register()?;
                    p.expect(')', kinds::R_PAREN)?;
                }
                let outside = p.register()?;
                Ok(Mode::from_parts(false, in_parens, inside, outside))
            }
        })?;
        self.end()?;
        Ok(mode)
    }

    /// Reads a comma with a register after it, if there is one.
    fn register(&mut self) -> Step<Option<char>> {
        if !self.comma() {
            return Ok(None);
        }
        let register = match self.peek().map(|c| c.to_ascii_lowercase()) {
            Some(c @ 'x'..='z') => {
                self.take(kinds::REGISTER, 1);
                c
            }
            Some('s') => {
                let is_long = matches!(self.peek_at(1), Some('p' | 'P'));
                self.take(kinds::REGISTER, 1 + usize::from(is_long));
                's'
            }
            Some('?') => return self.depends_on_splice(),
            _ => return self.fail("Expected `x`, `y`, `z` or `s` here"),
        };
        Ok(Some(register))
    }

    /// Checks that an instruction has the form that the program uses.
    fn check_mode(&mut self, row: &Row, mode: Option<Mode>, size: Option<u8>, from: usize) {
        if mode.is_some_and(|mode| row.has(mode, size)) {
            return;
        }
        let elsewhere = mode.is_some_and(|mode| {
            instructions::rows(row.name)
                .iter()
                .any(|row| row.has(mode, size))
        });
        let known = size.filter(|_| mode.is_some_and(|mode| row.has(mode, None)));
        let message = match (elsewhere, known) {
            (_, Some(size)) => format!(
                "The {} has this form of `{}`, but not with `+{size}`",
                self.cpu.name(),
                row.name
            ),
            (true, _) => format!(
                "The {} does not have this form of `{}`",
                self.cpu.name(),
                row.name
            ),
            (false, _) => format!("`{}` cannot take this operand", row.name),
        };
        if elsewhere {
            self.report_for_cpu(from, message);
        } else {
            self.invalid(from, self.at, message);
        }
    }

    /// Reports what this processor cannot do. If something outside the text can choose
    /// another processor, that is unknown.
    pub(super) fn report_for_cpu(&mut self, from: usize, message: String) {
        if self.cpu_is_sure {
            self.invalid(from, self.at, message);
        } else {
            let message =
                format!("{message}, but another file or a macro may choose the processor");
            self.report(DiagnosticKind::Unknown, from, self.at, message);
        }
    }
}

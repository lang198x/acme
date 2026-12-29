//! What each pseudo opcode does. From ACME's `pseudoopcodes.c`.

use std::rc::Rc;

use lang198x_syntax::TextRange;

use super::machine::{Exit, Flow, Frame, Machine, Step};
use super::output::MEMORY_SIZE;
use super::source::Source;
use super::symbols::Change;
use super::{Format, OutputFile, Severity};
use crate::ast::{Expr, PseudoOp, SetPc, View};
use crate::value::{Encoding, Layout, NotWritten};
use crate::{Value, kinds};

/// ACME fills with `nop` to align the program counter.
const NOP: i32 = 0xea;

/// The address that ACME goes on with after a wrong one.
const FALLBACK: i32 = 0x200;

impl Machine<'_> {
    pub(super) fn directive(
        &mut self,
        source: &Rc<Source>,
        op: &PseudoOp,
        frame: Frame,
    ) -> Step<Flow> {
        let Some(token) = op.name() else {
            return Ok(Flow::Next);
        };
        let range = op.syntax().text_range();
        let name = token.text()[1..].to_ascii_lowercase();
        match name.as_str() {
            "8" | "08" | "by" | "byt" | "byte" => {
                self.data(source, op, Layout::little_endian(1))?
            }
            "16" | "wo" | "word" | "le16" => self.data(source, op, Layout::little_endian(2))?,
            "24" | "le24" => self.data(source, op, Layout::little_endian(3))?,
            "32" | "le32" => self.data(source, op, Layout::little_endian(4))?,
            "be16" => self.data(source, op, Layout::big_endian(2))?,
            "be24" => self.data(source, op, Layout::big_endian(3))?,
            "be32" => self.data(source, op, Layout::big_endian(4))?,
            "tx" | "txt" | "text" => self.data(source, op, Layout::text(0))?,
            "raw" => self.text(source, op, Encoding::Raw)?,
            "pet" => self.text(source, op, Encoding::Petscii)?,
            "scr" => self.text(source, op, Encoding::Screen)?,
            "scrxor" => {
                let mut values = op.values();
                let Some(first) = values.next() else {
                    return Ok(Flow::Next);
                };
                let xor = self.whole(source, &first)?.to_integer().to_le_bytes()[0];
                let outer = std::mem::replace(&mut self.encoding, Encoding::Screen);
                self.values(source, values, Layout::text(xor))?;
                self.encoding = outer;
            }
            "h" | "hex" => self.hex(source, op)?,
            "fi" | "fill" => self.fill(source, op)?,
            "skip" => self.skip(source, op)?,
            "align" => self.align(source, op)?,
            "bin" | "binary" => self.binary(source, op)?,
            "src" | "source" => {
                if let Some((name, is_library)) = self.file_name(source, op)?
                    && let Some(file) = self.file_at(source, range, name, is_library, true)
                {
                    self.include(source, range, &file)?;
                }
            }
            "ct" | "convtab" => self.conversion_table(source, op, frame)?,
            "xor" => {
                let Some(value) = op.values().next() else {
                    return Ok(Flow::Next);
                };
                let change = self.byte(source, &value)?;
                let outer = self.output.xor;
                self.output.xor ^= change;
                if self.block_of(source, op, frame)? {
                    self.output.xor = outer;
                }
            }
            "pseudopc" => self.pseudopc(source, op, frame)?,
            "cpu" => {
                let outer = self.cpu;
                if let Some(cpu) = op.cpu() {
                    self.cpu = cpu;
                }
                if self.block_of(source, op, frame)? {
                    self.cpu = outer;
                }
            }
            "al" | "as" | "rl" | "rs" => self.registers(source, op, &name, frame)?,
            "set" => {
                if let Some(assignment) = op.assignment() {
                    self.assign(source, &assignment, Change::Anything)?;
                }
            }
            "zn" | "zone" => {
                let outer = self.symbols.section;
                let title = op.values().next().and_then(super::machine::name_of);
                self.symbols.start_zone(title.as_deref());
                if self.block_of(source, op, frame)? {
                    self.symbols.section = outer;
                }
            }
            "addr" | "address" => {
                let outer = std::mem::replace(&mut self.in_address_block, true);
                let has_block = self.block_of(source, op, frame)?;
                self.in_address_block = outer;
                self.prefixes.is_address |= !has_block;
            }
            "nowarn" => {
                let outer = std::mem::replace(&mut self.in_quiet_block, true);
                let has_block = self.block_of(source, op, frame)?;
                self.in_quiet_block = outer;
                self.prefixes.no_warnings |= !has_block;
            }
            "break" => self.leave(source, range, Exit::Break)?,
            "continue" => self.leave(source, range, Exit::Continue)?,
            "return" => self.leave(source, range, Exit::Return)?,
            "eof" | "endoffile" => {
                // ACME looks for the end only when it reads from the file itself.
                if !frame.is_copy {
                    if frame.in_block {
                        let text = "The file ends here, but a block is still open";
                        return self.stop_at(source, range, text);
                    }
                    // Nothing else of the line is run, so report what is wrong with it here.
                    let from = range.end().to_usize();
                    let line = source.text[from..].find(['\r', '\n']);
                    self.check(
                        source,
                        from,
                        line.map_or(source.text.len(), |len| from + len) + 1,
                        &[],
                    );
                    self.at_end_of_file = true;
                    return Ok(Flow::Skip);
                }
            }
            "debug" | "info" | "warn" | "error" | "serious" => self.message(source, op, &name)?,
            _ => self.output_choice(source, op, &name)?,
        }
        if self.at_end_of_file {
            return Ok(Flow::Skip);
        }
        Ok(Flow::Next)
    }

    // Bytes.

    fn data(&mut self, source: &Source, op: &PseudoOp, layout: Layout) -> Step {
        self.values(source, op.values(), layout)
    }

    fn text(&mut self, source: &Source, op: &PseudoOp, encoding: Encoding) -> Step {
        let outer = std::mem::replace(&mut self.encoding, encoding);
        self.values(source, op.values(), Layout::text(0))?;
        self.encoding = outer;
        Ok(())
    }

    fn values(
        &mut self,
        source: &Source,
        values: impl Iterator<Item = Expr>,
        layout: Layout,
    ) -> Step {
        for expression in values {
            let range = expression.syntax().text_range();
            let value = self.any(source, &expression)?;
            let written = layout.write(&value, &self.encoding);
            let mut problems: Vec<NotWritten> = written.problems().to_vec();
            problems.dedup();
            for problem in problems {
                self.invalid(source, range, problem.to_string());
            }
            self.write(source, range, written.bytes())?;
        }
        Ok(())
    }

    fn hex(&mut self, source: &Source, op: &PseudoOp) -> Step {
        let digits: Vec<u8> = crate::ast::tokens(op.syntax())
            .filter(|token| token.kind() == kinds::HEX_DIGITS)
            .flat_map(|token| token.text().chars().collect::<Vec<_>>())
            .filter_map(|c| u8::try_from(c.to_digit(16)?).ok())
            .collect();
        let bytes: Vec<u8> = digits
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[high, low]| high << 4 | low)
            .collect();
        self.write(source, op.syntax().text_range(), &bytes)
    }

    /// Works out a number from -128 to 255.
    fn byte(&mut self, source: &Source, expression: &Expr) -> Step<u8> {
        let number = self.whole(source, expression)?.to_integer();
        if !(-128..256).contains(&number) {
            let problem = NotWritten::TooBig { bits: 8 };
            self.invalid(
                source,
                expression.syntax().text_range(),
                problem.to_string(),
            );
        }
        Ok(number.to_le_bytes()[0])
    }

    /// Writes the same byte many times.
    fn many(&mut self, source: &Source, op: &PseudoOp, count: i64, value: i32) -> Step {
        let range = op.syntax().text_range();
        if !(0..=MEMORY_SIZE).contains(&count) {
            return self.stop_at(source, range, "This goes past the end of ACME's memory");
        }
        if count > 0 && !(-128..256).contains(&value) {
            let problem = NotWritten::TooBig { bits: 8 };
            self.invalid(source, range, problem.to_string());
        }
        let count = usize::try_from(count).unwrap_or(0);
        self.work(count)?;
        self.write(source, range, &vec![value.to_le_bytes()[0]; count])
    }

    fn fill(&mut self, source: &Source, op: &PseudoOp) -> Step {
        let mut values = op.values();
        let Some(count) = values.next() else {
            return Ok(());
        };
        let count = self.known(source, &count)?.to_integer();
        let value = match values.next() {
            Some(value) => self.whole(source, &value)?.to_integer(),
            None => 0,
        };
        self.many(source, op, count.into(), value)
    }

    fn skip(&mut self, source: &Source, op: &PseudoOp) -> Step {
        let Some(count) = op.values().next() else {
            return Ok(());
        };
        let range = op.syntax().text_range();
        let count = self.known(source, &count)?.to_integer();
        if count < 0 {
            return self.stop_at(source, range, "`!skip` cannot go back");
        }
        let mut troubles = Vec::new();
        let location = self.location(source, range);
        self.output.skip(count, location, &mut troubles);
        self.troubles(source, range, troubles)
    }

    fn align(&mut self, source: &Source, op: &PseudoOp) -> Step {
        let mut values = op.values();
        let (Some(mask), Some(wanted)) = (values.next(), values.next()) else {
            return Ok(());
        };
        let mask = self.known(source, &mask)?.to_integer();
        let wanted = self.known(source, &wanted)?.to_integer();
        let value = match values.next() {
            Some(value) => self.whole(source, &value)?.to_integer(),
            None => NOP,
        };
        let Some(mut at) = self.output.program_counter() else {
            let text = "ACME has to know `*` here. Start the program with `*=`";
            self.invalid(source, op.syntax().text_range(), text);
            return Ok(());
        };
        let mut count = 0;
        // The address counts up through every value of the mask, or it never fits.
        while at & mask != wanted && count <= MEMORY_SIZE {
            at = at.wrapping_add(1);
            count += 1;
        }
        self.work(usize::try_from(count / 16).unwrap_or(0))?;
        self.many(source, op, count, value)
    }

    // Addresses.

    pub(super) fn set_address(&mut self, source: &Source, set: &SetPc) -> Step {
        let Some(value) = set.value() else {
            return Ok(());
        };
        let range = set.syntax().text_range();
        let mut address = self.known(source, &value)?.to_integer();
        if address < 0 {
            self.invalid(source, range, "`*` cannot be less than 0");
            address = FALLBACK;
        }
        let words: Vec<String> = crate::ast::keywords(set.syntax())
            .map(|word| word.text().to_ascii_lowercase())
            .collect();
        let has = |word: &str| words.iter().any(|one| one == word);
        let mut troubles = Vec::new();
        self.output
            .set_address(address, has("overlay"), has("invisible"), &mut troubles);
        self.troubles(source, range, troubles)?;
        if has("outfilestart") {
            self.file_edge(source, range, true)?;
        }
        Ok(())
    }

    /// Makes this the start or the end of the file.
    fn file_edge(&mut self, source: &Source, range: TextRange, is_start: bool) -> Step {
        let mut troubles = Vec::new();
        let edge = if is_start {
            self.output.file_start
        } else {
            self.output.file_limit
        };
        if edge.is_some() {
            let side = if is_start { "start" } else { "end" };
            let text = format!("The program has chosen the {side} of the file already");
            self.warn(source, range, text);
            return Ok(());
        }
        let place = Some(self.output.place(&mut troubles));
        if is_start {
            self.output.file_start = place;
        } else {
            self.output.file_limit = place;
        }
        self.troubles(source, range, troubles)
    }

    fn pseudopc(&mut self, source: &Rc<Source>, op: &PseudoOp, frame: Frame) -> Step {
        let Some(value) = op.values().next() else {
            return Ok(());
        };
        let range = op.syntax().text_range();
        let mut address = self.known(source, &value)?.to_integer();
        if address < 0 {
            self.invalid(source, range, "`*` cannot be less than 0");
            address = FALLBACK;
        }
        let mut troubles = Vec::new();
        self.output.start_pseudopc(address, &mut troubles);
        self.troubles(source, range, troubles)?;
        self.block_of(source, op, frame)?;
        self.output.end_pseudopc();
        Ok(())
    }

    fn registers(&mut self, source: &Rc<Source>, op: &PseudoOp, name: &str, frame: Frame) -> Step {
        let is_a = name.starts_with('a');
        let is_long = name.ends_with('l');
        let outer = if is_a {
            self.is_a_long
        } else {
            self.is_xy_long
        };
        // The parser has said so if the processor has no such size.
        self.set_registers(is_a, is_long);
        if self.block_of(source, op, frame)? && !self.set_registers(is_a, outer) {
            let text = format!("The {} has no 16-bit registers", self.cpu.name());
            self.invalid(source, op.syntax().text_range(), text);
        }
        Ok(())
    }

    /// Returns whether the processor has registers of this size.
    fn set_registers(&mut self, is_a: bool, is_long: bool) -> bool {
        if is_long && !self.cpu.has_long_registers() {
            return false;
        }
        if is_a {
            self.is_a_long = is_long;
        } else {
            self.is_xy_long = is_long;
        }
        true
    }

    // Files.

    /// Returns the file that a pseudo opcode names, and whether it is in the library.
    fn file_name(&mut self, source: &Source, op: &PseudoOp) -> Step<Option<(String, bool)>> {
        let library =
            crate::ast::tokens(op.syntax()).find(|token| token.kind() == kinds::LIBRARY_PATH);
        if let Some(token) = library {
            let text = token.text();
            let name = text.get(1..text.len() - 1).unwrap_or_default();
            return Ok(Some((name.replace("\\\\", "\\"), true)));
        }
        let Some(expression) = op.values().next() else {
            return Ok(None);
        };
        let Value::String(name) = self.any(source, &expression)? else {
            let text = "The name of a file has to be a string";
            self.invalid(source, expression.syntax().text_range(), text);
            return Ok(None);
        };
        if name.is_empty() {
            let text = "Expected the name of a file";
            self.invalid(source, expression.syntax().text_range(), text);
            return Ok(None);
        }
        Ok(Some((source.text_from(&name), false)))
    }

    fn file_at(
        &mut self,
        source: &Source,
        range: TextRange,
        name: String,
        is_library: bool,
        is_source: bool,
    ) -> Option<Rc<super::File>> {
        let text = format!("There is no file `{name}`");
        let found = self.find_file(source, range, name, is_library, is_source);
        if found.is_none() {
            self.invalid(source, range, text);
        }
        found
    }

    fn binary(&mut self, source: &Source, op: &PseudoOp) -> Step {
        let range = op.syntax().text_range();
        let Some((name, is_library)) = self.file_name(source, op)? else {
            return Ok(());
        };
        let Some(file) = self.file_at(source, range, name, is_library, false) else {
            return Ok(());
        };
        // The size can be missing, so what follows each comma matters.
        let mut commas = 0;
        let (mut size, mut skip) = (None, 0);
        for child in op.syntax().children() {
            if child.kind() == kinds::COMMA {
                commas += 1;
                continue;
            }
            let Some(value) = child
                .into_node()
                .and_then(Expr::cast)
                .filter(|_| commas > 0)
            else {
                continue;
            };
            let number = self.known(source, &value)?.to_integer();
            if commas > 1 {
                skip = number;
            } else if number < 0 {
                return self.stop_at(source, range, "A file cannot have less than 0 bytes");
            } else {
                size = Some(number);
            }
        }
        let bytes = file.bytes.get(usize::try_from(skip).unwrap_or(0)..);
        let bytes = bytes.unwrap_or_default();
        let Some(size) = size.map(|size| usize::try_from(size).unwrap_or(0)) else {
            return self.write(source, range, bytes);
        };
        self.work(size)?;
        let mut taken = bytes.get(..size).unwrap_or(bytes).to_vec();
        if taken.len() < size {
            if self.is_writing() {
                self.warn(source, range, "The file is too short, so zeros follow it");
            }
            taken.resize(size, 0);
        }
        self.write(source, range, &taken)
    }

    fn conversion_table(&mut self, source: &Rc<Source>, op: &PseudoOp, frame: Frame) -> Step {
        let range = op.syntax().text_range();
        let word = crate::ast::keywords(op.syntax())
            .next()
            .map(|word| word.text().to_ascii_lowercase());
        let encoding = match word.as_deref() {
            Some("pet") => Encoding::Petscii,
            Some("raw") => Encoding::Raw,
            Some("scr") => Encoding::Screen,
            _ => {
                let Some((name, is_library)) = self.file_name(source, op)? else {
                    return Ok(());
                };
                let Some(file) = self.file_at(source, range, name, is_library, false) else {
                    return Ok(());
                };
                let table = file
                    .bytes
                    .get(..256)
                    .and_then(|table| table.try_into().ok());
                let Some(table) = table else {
                    self.invalid(source, range, "A conversion table needs 256 bytes");
                    return Ok(());
                };
                Encoding::Table(Box::new(table))
            }
        };
        let outer = std::mem::replace(&mut self.encoding, encoding);
        if self.block_of(source, op, frame)? {
            self.encoding = outer;
        }
        Ok(())
    }

    /// Does what matters only for the files that ACME writes.
    fn output_choice(&mut self, source: &Source, op: &PseudoOp, name: &str) -> Step {
        let range = op.syntax().text_range();
        match name {
            "outfilestart" => self.file_edge(source, range, true)?,
            "outfilelimit" | "outfilestop" => self.file_edge(source, range, false)?,
            _ if !self.is_first_pass() => {}
            "initmem" => {
                if self.empty_byte.is_some() {
                    self.warn(source, range, "The program has chosen this already");
                } else if let Some(value) = op.values().next() {
                    self.known(source, &value)?;
                    self.empty_byte = Some(self.byte(source, &value)?);
                }
            }
            "to" => {
                if self.output_file.is_some() {
                    self.warn(source, range, "The program has chosen its file already");
                } else if let Some((name, _)) = self.file_name(source, op)? {
                    let word = crate::ast::keywords(op.syntax()).next();
                    let format = match word.map(|word| word.text().to_ascii_lowercase()).as_deref()
                    {
                        Some("plain") => Format::Plain,
                        Some("apple") => Format::Apple,
                        Some(_) => Format::Cbm,
                        None => {
                            self.warn(
                                source,
                                range,
                                "`!to` should also say which format the file has",
                            );
                            Format::Cbm
                        }
                    };
                    self.output_file = Some(OutputFile { name, format });
                }
            }
            "sl" | "symbollist" => {
                if self.symbol_list.is_some() {
                    self.warn(source, range, "The program has chosen this file already");
                } else if let Some((name, _)) = self.file_name(source, op)? {
                    self.symbol_list = Some(name);
                }
            }
            // The parser has refused the others.
            _ => {}
        }
        Ok(())
    }

    fn message(&mut self, source: &Source, op: &PseudoOp, name: &str) -> Step {
        let mut values = op.values();
        let level = match name {
            "debug" => {
                let Some(level) = values.next() else {
                    return Ok(());
                };
                let level = self.known(source, &level)?.to_integer();
                // This is as much as ACME shows without another option.
                if level > 1 {
                    return Ok(());
                }
                level
            }
            "info" => 0,
            "warn" => -1,
            "error" => -2,
            _ => -3,
        };
        let mut text = Vec::new();
        for value in values {
            text.extend(self.any(source, &value)?.to_message());
        }
        let text = source.text_from(&text);
        let range = op.syntax().text_range();
        match level {
            0.. => {
                let location = self.location(source, range);
                self.say(Severity::Note, Some(location), text);
            }
            -1 => self.warn(source, range, text),
            -2 => self.invalid(source, range, text),
            _ => return self.stop_at(source, range, text),
        }
        Ok(())
    }
}

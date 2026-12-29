//! The operands of instructions. From ACME's `mnemo.c`.

use super::machine::{Machine, Step};
use super::source::Source;
use crate::ast::{self, Expr, Operand, View};
use crate::instructions::{self, Mode, Row, Shape};
use crate::value::{Layout, Number, Value};
use crate::{Cpu, run};

impl Machine<'_> {
    pub(super) fn instruction(&mut self, source: &Source, one: &ast::Instruction) -> Step {
        let Some(row) = one
            .mnemonic()
            .and_then(|name| instructions::find(name.text(), self.cpu))
        else {
            return Ok(());
        };
        let operands: Vec<Operand> = one.operands().collect();
        let value = |number: usize| operands.get(number).and_then(Operand::value);
        match row.shape {
            Shape::Memory => return self.memory(source, one, row),
            Shape::Reserved => {}
            Shape::Nothing => {
                if row.name == "sed" && has_broken_decimals(self.cpu) {
                    let text = "This processor subtracts wrongly in decimal mode";
                    self.warn_last(source, one.syntax().text_range(), text);
                }
                self.emit(source, one, row, None, &[])?;
            }
            Shape::ZeroPage => {
                let Some(value) = value(0) else { return Ok(()) };
                let number = self.plain(source, &value)?;
                let bytes = self.bytes(source, &value, number, 1);
                self.emit(source, one, row, None, &bytes)?;
            }
            Shape::Near | Shape::Far | Shape::Farther => {
                let Some(target) = value(0) else {
                    return Ok(());
                };
                let bytes = match row.shape {
                    Shape::Near => {
                        let offset = self.offset(source, &target, 2)?;
                        vec![self.short(source, &target, offset)]
                    }
                    shape => {
                        let size = if shape == Shape::Far { 2 } else { 3 };
                        let offset = self.offset(source, &target, size)?;
                        offset.to_le_bytes()[..2].to_vec()
                    }
                };
                self.emit(source, one, row, None, &bytes)?;
            }
            Shape::BitBranch => {
                let (Some(cell), Some(target)) = (value(0), value(1)) else {
                    return Ok(());
                };
                // ACME does not check that this fits.
                let cell = self.plain(source, &cell)?.to_integer().to_le_bytes()[0];
                let offset = self.offset(source, &target, 3)?;
                let offset = self.short(source, &target, offset);
                self.emit(source, one, row, None, &[cell, offset])?;
            }
            Shape::Move => {
                let (Some(from), Some(to)) = (value(0), value(1)) else {
                    return Ok(());
                };
                let first = self.plain(source, &from)?;
                let second = self.plain(source, &to)?;
                let mut bytes = self.bytes(source, &to, second, 1);
                bytes.extend(self.bytes(source, &from, first, 1));
                self.emit(source, one, row, None, &bytes)?;
            }
        }
        Ok(())
    }

    /// Writes an instruction that has several ways to say where its value is.
    fn memory(&mut self, source: &Source, one: &ast::Instruction, row: &Row) -> Step {
        let Some(mode) = one.mode() else {
            return Ok(());
        };
        let Some(expression) = one.operands().next().and_then(|operand| operand.value()) else {
            return self.emit(source, one, row, Some(mode), &[]);
        };
        let number = self.whole(source, &expression)?;
        let sizes = row.sizes(mode);
        let mut size = one.size();
        // The 65816's registers have one or two bytes, and `!al` and the like say which.
        if mode == Mode::Immediate && sizes == 0b11 && size.is_none() {
            let is_index = matches!(row.name, "ldx" | "ldy" | "cpx" | "cpy");
            let is_long = if is_index {
                self.is_xy_long
            } else {
                self.is_a_long
            };
            size = Some(1 + u8::from(is_long));
        }
        let Some(size) = self.size(source, &expression, number, size, sizes) else {
            return Ok(());
        };
        let bytes = self.bytes(source, &expression, number, size);
        self.emit(source, one, row, Some(mode), &bytes)?;
        self.known_faults(source, &expression, row, mode, number);
        Ok(())
    }

    /// Warns about what the processor does wrong.
    fn known_faults(
        &mut self,
        source: &Source,
        expression: &Expr,
        row: &Row,
        mode: Mode,
        number: Number,
    ) {
        if !number.is_defined() {
            return;
        }
        let value = number.to_integer();
        let is_nmos = matches!(self.cpu, Cpu::Mos6502 | Cpu::Nmos6502 | Cpu::C64Dtv2);
        let is_pointer = matches!(mode, Mode::Indirect | Mode::IndirectY | Mode::IndirectZ);
        let text = if row.name == "jmp" {
            if mode != Mode::Indirect || value & 0xff != 0xff || !is_nmos {
                return;
            }
            "The processor reads the second byte of this address from the wrong page"
        } else if is_pointer && value == 0xff && wraps(self.cpu) {
            "The second byte of this address is at $00, not at $100"
        } else if matches!(row.name, "ane" | "lxa")
            && mode == Mode::Immediate
            && value != 0
            && is_nmos
        {
            "This instruction is only reliable with `#0`"
        } else {
            return;
        };
        self.warn_last(source, expression.syntax().text_range(), text);
    }

    /// Works out a value that cannot be indirect.
    fn plain(&mut self, source: &Source, expression: &Expr) -> Step<Number> {
        if matches!(expression, Expr::Paren(_)) {
            let text = "These brackets do nothing, because this cannot be an indirect address";
            self.warn_last(source, expression.syntax().text_range(), text);
        }
        self.whole(source, expression)
    }

    /// Chooses between one, two and three bytes, as `calc_arg_size` in ACME does.
    fn size(
        &mut self,
        source: &Source,
        expression: &Expr,
        number: Number,
        asked: Option<u8>,
        sizes: u8,
    ) -> Option<u8> {
        let range = expression.syntax().text_range();
        let has = |size: u8| sizes & (1 << (size - 1)) != 0;
        if let Some(size) = asked {
            // The parser has checked this.
            return has(size).then_some(size);
        }
        if let Some(size) = number.size() {
            let found = [size, 3]
                .into_iter()
                .find(|&one| has(one) && (one == size || one == 3));
            if found.is_none() {
                let text =
                    format!("This value has {size} bytes, and the instruction cannot take them");
                self.invalid(source, range, text);
            }
            return found;
        }
        if sizes.count_ones() == 1 {
            return u8::try_from(sizes.trailing_zeros() + 1).ok();
        }
        let value = number.to_integer();
        // ACME does not shorten an address that it had to guess once.
        if number.was_undefined() {
            if has(1) && number.fits_byte() {
                return Some(1);
            }
            for (size, small) in [(2, -128..256), (3, -32768..65536)] {
                if has(size) {
                    if number.is_defined() && small.contains(&value) {
                        let text = format!("This is written with {size} bytes, but fits in fewer");
                        self.warn_last(source, range, text);
                    }
                    return Some(size);
                }
            }
            return Some(1);
        }
        if value < 0 {
            let text = "ACME cannot choose the size of a negative address";
            self.invalid(source, range, text);
            return None;
        }
        if has(1) && value < 0x100 {
            Some(1)
        } else if has(2) && value < 0x1_0000 {
            Some(2)
        } else if has(3) {
            Some(3)
        } else {
            self.invalid(source, range, "The number is too big for this instruction");
            None
        }
    }

    /// Returns the bytes of an operand.
    fn bytes(&mut self, source: &Source, expression: &Expr, number: Number, size: u8) -> Vec<u8> {
        let written = Layout::little_endian(size).write(&Value::Number(number), &self.encoding);
        for problem in written.problems() {
            self.invalid(
                source,
                expression.syntax().text_range(),
                problem.to_string(),
            );
        }
        written.bytes().to_vec()
    }

    /// Returns how far a branch goes, from `size` bytes after its start.
    fn offset(&mut self, source: &Source, expression: &Expr, size: i32) -> Step<i32> {
        let here = self.output.program_counter();
        let target = self.plain(source, expression)?;
        let Some(here) = here.filter(|_| target.is_defined()) else {
            return Ok(0);
        };
        let target = target.to_integer();
        if target & 0xffff != target {
            let text = "The target of a branch has to be from 0 to $ffff";
            self.invalid(source, expression.syntax().text_range(), text);
            return Ok(0);
        }
        let offset = target.wrapping_sub(here.wrapping_add(size)) & 0xffff;
        Ok(if offset & 0x8000 == 0 {
            offset
        } else {
            offset - 0x1_0000
        })
    }

    fn short(&mut self, source: &Source, expression: &Expr, offset: i32) -> u8 {
        if !(-128..128).contains(&offset) {
            let too_far = if offset < 0 {
                -128 - offset
            } else {
                offset - 127
            };
            let text = format!("The target of this branch is {too_far} bytes too far away");
            self.invalid(source, expression.syntax().text_range(), text);
        }
        offset.to_le_bytes()[0]
    }

    fn emit(
        &mut self,
        source: &Source,
        one: &ast::Instruction,
        row: &Row,
        mode: Option<Mode>,
        operand: &[u8],
    ) -> Step {
        let range = one.syntax().text_range();
        let instruction = run::Instruction {
            name: row.name,
            cpu: self.cpu,
            mode,
            operand_size: operand.len(),
        };
        let Some(mut bytes) = self.host.opcode(&instruction) else {
            let text = format!("There is no opcode for this form of `{}` here", row.name);
            self.unsupported(source, range, text);
            return Ok(());
        };
        bytes.extend(operand);
        self.write_instruction(source, range, &bytes, Some(instruction))
    }
}

const fn has_broken_decimals(cpu: Cpu) -> bool {
    matches!(cpu, Cpu::Csg65CE02 | Cpu::Csg4502)
}

/// Whether ACME warns that a pointer at `$ff` has its second byte at `$00`.
const fn wraps(cpu: Cpu) -> bool {
    !matches!(cpu, Cpu::W65816 | Cpu::Csg65CE02 | Cpu::Csg4502)
}

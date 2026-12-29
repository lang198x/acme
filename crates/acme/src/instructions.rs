//! The instructions of each processor, and the operands that they take.

use crate::Cpu;

mod table;

/// What an instruction takes after its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A way to address memory, a value after `#`, or nothing. [`Row::forms`] has which.
    Memory,
    /// Nothing.
    Nothing,
    /// An address of one byte.
    ZeroPage,
    /// A branch target up to 128 bytes away.
    Near,
    /// A branch target anywhere in the bank. The offset starts two bytes into the instruction.
    Far,
    /// The same, but the offset starts after the instruction.
    Farther,
    /// An address and a branch target, as in `bbr0 $12,there`.
    BitBranch,
    /// Two banks, as in `mvn 1,2`.
    Move,
    /// The name exists, but this processor uses its byte for something else.
    Reserved,
}

/// A way for an instruction to say where its value is.
///
/// Each one can have an address of one, two or three bytes, if the instruction does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Mode {
    /// No operand, as in `asl`.
    Implied,
    /// `#$12`
    Immediate,
    /// `$1234`
    Absolute,
    /// `$1234,x`
    AbsoluteX,
    /// `$1234,y`
    AbsoluteY,
    /// `$1234,z`
    AbsoluteZ,
    /// `$12,s`
    Stack,
    /// `($1234)`
    Indirect,
    /// `($12,x)`
    IndirectX,
    /// `($12),y`
    IndirectY,
    /// `($12),z`
    IndirectZ,
    /// `($12,s),y`
    StackIndirectY,
    /// `[$12]`
    Long,
    /// `[$12],y`
    LongY,
    /// `[$12],z`
    LongZ,
}

impl Mode {
    /// Finds the mode from the brackets and registers of an operand without a `#`. `inside`
    /// is the register in front of a `)` that belongs to the operand.
    pub(crate) fn from_parts(
        is_long: bool,
        is_indirect: bool,
        inside: Option<char>,
        outside: Option<char>,
    ) -> Option<Self> {
        Some(match (is_long, is_indirect, inside, outside) {
            (true, _, None, None) => Self::Long,
            (true, _, None, Some('y')) => Self::LongY,
            (true, _, None, Some('z')) => Self::LongZ,
            (false, false, None, None) => Self::Absolute,
            (false, false, None, Some('x')) => Self::AbsoluteX,
            (false, false, None, Some('y')) => Self::AbsoluteY,
            (false, false, None, Some('z')) => Self::AbsoluteZ,
            (false, false, None, Some('s')) => Self::Stack,
            (false, true, None, None) => Self::Indirect,
            (false, true, Some('x'), None) => Self::IndirectX,
            (false, true, None, Some('y')) => Self::IndirectY,
            (false, true, None, Some('z')) => Self::IndirectZ,
            (false, true, Some('s'), Some('y')) => Self::StackIndirectY,
            _ => return None,
        })
    }
}

/// An instruction, for the processors that treat it the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) name: &'static str,
    pub(crate) shape: Shape,
    /// Three bits for each [`Mode`], for an operand of one, two or three bytes.
    forms: u64,
    /// One bit for each [`Cpu`].
    cpus: u16,
}

impl Row {
    /// Returns whether the instruction has a mode. `size` is the 1, 2 or 3 of `lda+2`.
    pub(crate) const fn has(&self, mode: Mode, size: Option<u8>) -> bool {
        let sizes = (self.forms >> (mode as u32 * 3)) & 7;
        match size {
            // ACME ignores the size if there is no operand to have one.
            Some(size) if !matches!(mode, Mode::Implied) => sizes & (1 << (size - 1)) != 0,
            _ => sizes != 0,
        }
    }

    /// Returns the sizes that a mode can have, with a bit for each of one, two and three.
    pub(crate) const fn sizes(&self, mode: Mode) -> u8 {
        ((self.forms >> (mode as u32 * 3)) & 7) as u8
    }

    const fn is_for(&self, cpu: Cpu) -> bool {
        self.cpus & (1 << cpu as u32) != 0
    }
}

/// Returns every row for a name. Capital letters do not matter.
pub(crate) fn rows(name: &str) -> &'static [Row] {
    let name = name.to_ascii_lowercase();
    let start = table::TABLE.partition_point(|row| *row.name < *name);
    let len = table::TABLE[start..].partition_point(|row| row.name == name);
    &table::TABLE[start..start + len]
}

/// Finds an instruction of one processor. Capital letters do not matter.
pub(crate) fn find(name: &str, cpu: Cpu) -> Option<&'static Row> {
    rows(name).iter().find(|row| row.is_for(cpu))
}

impl Cpu {
    /// Returns the names of the processor's instructions, in alphabetical order.
    ///
    /// ```
    /// use lang198x_acme::Cpu;
    ///
    /// assert!(Cpu::Nmos6502.instructions().any(|name| name == "lax"));
    /// assert!(Cpu::Mos6502.instructions().all(|name| name != "lax"));
    /// ```
    pub fn instructions(self) -> impl Iterator<Item = &'static str> {
        table::TABLE
            .iter()
            .filter(move |row| row.is_for(self))
            .map(|row| row.name)
    }
}

//! ACME's values: numbers, strings and lists.
//!
//! The rules follow `alu.c` and `global.c` of ACME 0.97. Its numbers have 32 bits, and wrap.
//! Its decimals have 64. A few results depend on the computer that ACME was built for. A shift
//! by 32 or more is one, and a decimal that is too big for a whole number is another. This
//! crate gives the results of ACME on a 64-bit ARM Mac.

mod number;
mod operator;
mod print;

pub use number::{Amount, Number};
pub(crate) use operator::{Function, Operator, Problem, Report, Unary};

/// What an expression gives.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A number, or a place for one that is not known yet.
    Number(Number),
    /// The bytes of a string, as the source has them.
    String(Vec<u8>),
    /// A list, which can hold lists.
    List(Vec<Value>),
}

/// Why a value cannot be a whole number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotANumber {
    /// It is a string that does not have exactly one character.
    StringLength,
    /// It is a list.
    List,
}

impl std::fmt::Display for NotANumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::StringLength => "Only a string of one character can be a number",
            Self::List => "A list cannot be a number",
        })
    }
}

impl std::error::Error for NotANumber {}

/// How `!byte`, `!text` and their relatives write a value.
///
/// ```
/// use lang198x_acme::Value;
/// use lang198x_acme::value::{Encoding, Layout};
///
/// let word = Layout::little_endian(2);
/// assert_eq!(word.write(&Value::from(0x1234), &Encoding::Raw).bytes(), [0x34, 0x12]);
///
/// let too_big = Layout::little_endian(1).write(&Value::from(256), &Encoding::Raw);
/// assert_eq!(too_big.problems().len(), 1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    size: u8,
    is_big_endian: bool,
    takes_text: bool,
    xor: u8,
}

impl Layout {
    /// Numbers of `size` bytes, from 1 to 4, with the lowest byte first.
    #[must_use]
    pub fn little_endian(size: u8) -> Self {
        Self {
            size: size.clamp(1, 4),
            is_big_endian: false,
            takes_text: false,
            xor: 0,
        }
    }

    /// Numbers of `size` bytes, from 1 to 4, with the highest byte first.
    #[must_use]
    pub fn big_endian(size: u8) -> Self {
        Self {
            is_big_endian: true,
            ..Self::little_endian(size)
        }
    }

    /// Bytes, and strings of any length, as `!text` has them. `xor` changes each character of
    /// a string, but no number, as `!scrxor` does.
    #[must_use]
    pub fn text(xor: u8) -> Self {
        Self {
            takes_text: true,
            xor,
            ..Self::little_endian(1)
        }
    }

    /// Writes a value. A list writes each of its items.
    #[must_use]
    pub fn write(&self, value: &Value, encoding: &Encoding) -> Written {
        let mut written = Written::default();
        self.write_into(value, encoding, &mut written);
        written
    }

    fn write_into(&self, value: &Value, encoding: &Encoding, written: &mut Written) {
        match value {
            Value::Number(number) => self.number(number.to_integer(), written),
            Value::String(text) if self.takes_text || text.len() < 2 => {
                for &byte in text {
                    self.number(i32::from(self.xor ^ encoding.encode(byte)), written);
                }
            }
            Value::String(_) => written.problems.push(NotWritten::StringLength),
            Value::List(items) => {
                for item in items {
                    self.write_into(item, encoding, written);
                }
            }
        }
    }

    fn number(&self, number: i32, written: &mut Written) {
        let bits = 8 * u32::from(self.size);
        if bits < 32 && !(-(1 << (bits - 1))..1 << bits).contains(&number) {
            written.problems.push(NotWritten::TooBig { bits });
        }
        let bytes = number.to_le_bytes();
        let bytes = &bytes[..usize::from(self.size)];
        if self.is_big_endian {
            written.bytes.extend(bytes.iter().rev());
        } else {
            written.bytes.extend(bytes);
        }
    }
}

/// Why ACME refuses to write a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotWritten {
    /// A number does not fit.
    TooBig {
        /// How many bits there are for it.
        bits: u32,
    },
    /// A string of two characters or more is where only one can be.
    StringLength,
}

impl std::fmt::Display for NotWritten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooBig { bits } => write!(f, "The number does not fit in {bits} bits"),
            Self::StringLength => f.write_str("Only a string of one character can be here"),
        }
    }
}

impl std::error::Error for NotWritten {}

/// The bytes of a value, and what is wrong with them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    bytes: Vec<u8>,
    problems: Vec<NotWritten>,
}

impl Written {
    /// Returns the bytes. A number that is too big still gives its lowest ones.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns what ACME refuses. If there is anything, the program does not assemble.
    #[must_use]
    pub fn problems(&self) -> &[NotWritten] {
        &self.problems
    }
}

/// How characters become numbers, which `!convtab` and `!ct` choose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Encoding {
    /// As they are.
    #[default]
    Raw,
    /// The PETSCII codes of Commodore's machines.
    Petscii,
    /// The screen codes of the C64.
    Screen,
    /// A table with a number for each byte, which ACME reads from a file.
    Table(Box<[u8; 256]>),
}

impl Encoding {
    /// Returns the number for a character.
    #[must_use]
    pub fn encode(&self, byte: u8) -> u8 {
        match (self, byte) {
            (Self::Petscii, b'A'..=b'Z') => byte | 0x80,
            (Self::Petscii, b'a'..=b'z') => byte - 32,
            (Self::Screen, b'a'..=b'z') => byte - 96,
            (Self::Screen, b'['..=b'_') => byte - 64,
            (Self::Screen, b'`') => 64,
            (Self::Screen, b'@') => 0,
            (Self::Table(table), _) => table[usize::from(byte)],
            _ => byte,
        }
    }
}

impl Value {
    /// The number that a symbol has before the program gives it one.
    pub const UNDEFINED: Self = Self::Number(Number::UNDEFINED);

    /// Whether every number in it is known. A string always is.
    #[must_use]
    pub fn is_defined(&self) -> bool {
        match self {
            Self::Number(number) => number.is_defined(),
            Self::String(_) => true,
            Self::List(items) => items.iter().all(Self::is_defined),
        }
    }

    /// Returns the whole number that an address, a size or a count needs. A decimal loses what
    /// is after its point, and a string of one character gives its code.
    ///
    /// # Errors
    ///
    /// A list, and a string of any other length, have none.
    pub fn to_whole(&self, encoding: &Encoding) -> Result<Number, NotANumber> {
        match self {
            Self::Number(number) => Ok(number.to_whole()),
            Self::String(text) => match text[..] {
                [byte] => Ok(Number::from(i32::from(encoding.encode(byte)))),
                _ => Err(NotANumber::StringLength),
            },
            Self::List(_) => Err(NotANumber::List),
        }
    }

    /// Whether ACME would say that a symbol with this value is already defined, if the program
    /// gives it `other`. A number that is not known differs from nothing.
    #[must_use]
    pub fn differs(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.differs(b),
            (Self::String(a), Self::String(b)) => a != b,
            (Self::List(a), Self::List(b)) => {
                a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.differs(b))
            }
            _ => true,
        }
    }

    /// Returns how many numbers and characters are in it, and how deeply its lists nest.
    pub(crate) fn weight(&self) -> (usize, usize) {
        match self {
            Self::Number(_) => (1, 0),
            Self::String(text) => (text.len(), 0),
            Self::List(items) => items.iter().fold((1, 1), |(size, depth), item| {
                let (inner, below) = item.weight();
                (size + inner, depth.max(below + 1))
            }),
        }
    }

    /// Returns what `!warn` prints for the value.
    #[must_use]
    pub fn to_message(&self) -> Vec<u8> {
        print::message(self)
    }

    /// Returns `number`, `string` or `list`.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::List(_) => "list",
        }
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self::Number(value.into())
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Number(value.into())
    }
}

impl From<Number> for Value {
    fn from(value: Number) -> Self {
        Self::Number(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.as_bytes().to_vec())
    }
}

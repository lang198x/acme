//! What each operator and function does.

use super::number::whole;
use super::{Amount, Encoding, Number, Value};

/// An operator with one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unary {
    Not,
    Negate,
    /// `<`, `>` or `^`: the byte that starts at this bit.
    Byte(u32),
    Function(Function),
}

macro_rules! functions {
    ($($name:ident = $($text:literal)|+,)*) => {
        /// A function.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Function { $($name,)* }

        impl Function {
            pub(crate) fn from_name(name: &str) -> Option<Self> {
                match name.to_ascii_lowercase().as_str() {
                    $($($text)|+ => Some(Self::$name),)*
                    _ => None,
                }
            }

            fn name(self) -> &'static str {
                match self {
                    $(Self::$name => [$($text),+][0],)*
                }
            }
        }
    };
}

functions! {
    Address = "addr" | "address",
    Int = "int",
    Float = "float",
    Sin = "sin",
    Cos = "cos",
    Tan = "tan",
    Arcsin = "arcsin",
    Arccos = "arccos",
    Arctan = "arctan",
    Len = "len",
    IsNumber = "is_number",
    IsList = "is_list",
    IsString = "is_string",
    Dec = "dec",
    Hex = "hex",
}

/// An operator between two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operator {
    Power,
    Multiply,
    Divide,
    IntegerDivide,
    Modulo,
    ShiftLeft,
    ArithmeticShiftRight,
    LogicalShiftRight,
    Add,
    Subtract,
    Equal,
    NotEqual,
    LessOrEqual,
    Less,
    GreaterOrEqual,
    Greater,
    And,
    Or,
    Eor,
    Xor,
    Index,
}

impl Operator {
    pub(crate) fn from_text(text: &str) -> Option<Self> {
        Some(match text.to_ascii_lowercase().as_str() {
            "^" => Self::Power,
            "*" => Self::Multiply,
            "/" => Self::Divide,
            "div" => Self::IntegerDivide,
            "%" | "mod" => Self::Modulo,
            "<<" | "asl" | "lsl" => Self::ShiftLeft,
            ">>" | "asr" => Self::ArithmeticShiftRight,
            ">>>" | "lsr" => Self::LogicalShiftRight,
            "+" => Self::Add,
            "-" => Self::Subtract,
            "=" | "==" => Self::Equal,
            "!=" | "<>" | "><" => Self::NotEqual,
            "<=" => Self::LessOrEqual,
            "<" => Self::Less,
            ">=" => Self::GreaterOrEqual,
            ">" => Self::Greater,
            "&" | "and" => Self::And,
            "|" | "or" => Self::Or,
            "eor" => Self::Eor,
            "xor" => Self::Xor,
            _ => return None,
        })
    }

    fn is_comparison(self) -> bool {
        matches!(
            self,
            Self::Equal
                | Self::NotEqual
                | Self::LessOrEqual
                | Self::Less
                | Self::GreaterOrEqual
                | Self::Greater
        )
    }

    /// Whether the operator works on the bits of whole numbers, and ACME says when it had to
    /// drop part of a decimal for it.
    fn is_about_bits(self) -> bool {
        matches!(
            self,
            Self::LogicalShiftRight | Self::And | Self::Or | Self::Eor | Self::Xor
        )
    }

    /// Returns how many addresses are in the result.
    fn address_count(self, a: &Number, b: &Number) -> i32 {
        match self {
            Self::Add | Self::And | Self::Or | Self::Eor | Self::Xor => {
                a.address_count.wrapping_add(b.address_count)
            }
            Self::Subtract => a.address_count.wrapping_sub(b.address_count),
            _ => 0,
        }
    }

    fn compare<T: PartialOrd>(self, a: &T, b: &T) -> bool {
        match self {
            Self::Equal => a == b,
            Self::NotEqual => a != b,
            Self::LessOrEqual => a <= b,
            Self::Less => a < b,
            Self::GreaterOrEqual => a >= b,
            _ => a > b,
        }
    }
}

/// Why ACME refuses an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Problem {
    DivisionByZero,
    NegativeExponent,
    /// `arcsin` or `arccos` of a number that is not from -1 to 1.
    OutOfRange,
    UndefinedIndex,
    IndexOutOfRange,
    /// An operator or a function cannot work on this kind of value.
    Kind(&'static str),
    /// An operator cannot work on these two kinds of values.
    Kinds(&'static str, &'static str),
}

/// What an operation has to say, beside its result.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) problem: Option<Problem>,
    /// How often a decimal became a whole number for an operator that works on bits.
    pub(crate) cut_decimals: usize,
    pub(crate) has_eor: bool,
    /// Whether a number that is not known became a string.
    pub(crate) hides_undefined: bool,
}

impl Value {
    /// Applies an operator with one value.
    pub(crate) fn unary(self, operator: Unary, report: &mut Report) -> Self {
        if let Unary::Function(function) = operator {
            return self.call(function, report);
        }
        let Self::Number(number) = self else {
            return self.refuse(report);
        };
        let amount = match (number.amount, operator) {
            (Amount::Undefined, _) => Amount::Undefined,
            (Amount::Decimal(n), Unary::Negate) => Amount::Decimal(-n),
            (_, Unary::Negate) => Amount::Integer(number.to_integer().wrapping_neg()),
            (_, Unary::Byte(bit)) => Amount::Integer((number.to_integer() >> bit) & 255),
            _ => Amount::Integer(!number.to_integer()),
        };
        Self::Number(if matches!(operator, Unary::Byte(_)) {
            Number {
                amount,
                size: None,
                fits_byte: true,
                address_count: 0,
                ..number
            }
        } else {
            Number {
                amount,
                fits_byte: false,
                address_count: number.address_count.wrapping_neg(),
                ..number
            }
        })
    }

    fn call(self, function: Function, report: &mut Report) -> Self {
        let is = |it: bool| Self::from(i32::from(it));
        match (function, &self) {
            (Function::IsNumber, _) => return is(matches!(self, Self::Number(_))),
            (Function::IsString, _) => return is(matches!(self, Self::String(_))),
            (Function::IsList, _) => return is(matches!(self, Self::List(_))),
            (Function::Len, Self::String(text)) => return length(text.len()),
            (Function::Len, Self::List(items)) => return length(items.len()),
            _ => {}
        }
        let Self::Number(number) = self else {
            return self.refuse(report);
        };
        let decimal = |curve: fn(f64) -> f64| {
            Self::Number(Number {
                amount: match number.amount {
                    Amount::Undefined => Amount::Undefined,
                    amount => Amount::Decimal(curve(as_decimal(amount))),
                },
                fits_byte: false,
                address_count: 0,
                ..number
            })
        };
        let is_out_of_range =
            number.is_defined() && !(-1.0..=1.0).contains(&as_decimal(number.amount));
        match function {
            Function::Address => Self::Number(number.as_address()),
            Function::Int => Self::Number(Number {
                address_count: 0,
                ..number.to_whole()
            }),
            Function::Float => Self::Number(Number {
                amount: match number.amount {
                    Amount::Undefined => Amount::Undefined,
                    amount => Amount::Decimal(as_decimal(amount)),
                },
                address_count: 0,
                ..number
            }),
            Function::Sin => decimal(f64::sin),
            Function::Cos => decimal(f64::cos),
            Function::Tan => decimal(f64::tan),
            Function::Arctan => decimal(f64::atan),
            Function::Arcsin | Function::Arccos if is_out_of_range => {
                report.problem = Some(Problem::OutOfRange);
                decimal(|_| 0.0)
            }
            Function::Arcsin => decimal(f64::asin),
            Function::Arccos => decimal(f64::acos),
            Function::Dec | Function::Hex => match number.amount {
                Amount::Undefined => {
                    report.hides_undefined = true;
                    Self::String(Vec::new())
                }
                Amount::Integer(n) if function == Function::Dec => {
                    Self::String(n.to_string().into_bytes())
                }
                // ACME prints 64 bits of its 32-bit numbers.
                Amount::Integer(n) => Self::String(format!("{:x}", i64::from(n)).into_bytes()),
                Amount::Decimal(_) => Self::Number(number).refuse(report),
            },
            _ => Self::Number(number).refuse(report),
        }
    }

    /// Applies an operator between two values.
    pub(crate) fn binary(
        self,
        operator: Operator,
        other: Self,
        encoding: &Encoding,
        report: &mut Report,
    ) -> Self {
        let kinds = Problem::Kinds(self.kind(), other.kind());
        match (self, operator, other) {
            (Self::Number(a), _, Self::Number(b)) if operator != Operator::Index => {
                Self::Number(numbers(a, operator, b, report))
            }
            (Self::String(mut a), Operator::Add, Self::String(b)) => {
                a.extend(b);
                Self::String(a)
            }
            (Self::List(mut a), Operator::Add, Self::List(b)) => {
                a.extend(b);
                Self::List(a)
            }
            (
                a @ (Self::String(_) | Self::List(_)),
                Operator::Equal | Operator::NotEqual,
                b @ (Self::String(_) | Self::List(_)),
            ) if a.kind() == b.kind() => {
                Self::from(i32::from(a.differs(&b) == (operator == Operator::NotEqual)))
            }
            (Self::String(text), Operator::Index, Self::Number(at)) => {
                match index(&at, text.len(), report) {
                    Some(at) => Self::from(i32::from(encoding.encode(text[at]))),
                    None => Self::String(text),
                }
            }
            (Self::List(mut items), Operator::Index, Self::Number(at)) => {
                match index(&at, items.len(), report) {
                    Some(at) => items.swap_remove(at),
                    None => Self::List(items),
                }
            }
            // ACME reports the mistake, and goes on with the first value.
            (a, ..) => {
                report.problem = Some(kinds);
                a
            }
        }
    }

    fn refuse(self, report: &mut Report) -> Self {
        report.problem = Some(Problem::Kind(self.kind()));
        self
    }
}

impl Unary {
    /// Returns what the operator or function is called in a program.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Not => "not",
            Self::Negate => "-",
            Self::Byte(0) => "<",
            Self::Byte(8) => ">",
            Self::Byte(_) => "^",
            Self::Function(function) => function.name(),
        }
    }
}

fn length(len: usize) -> Value {
    Value::from(i32::try_from(len).unwrap_or(i32::MAX))
}

/// Finds an item. A negative number counts from the end.
fn index(at: &Number, len: usize, report: &mut Report) -> Option<usize> {
    if !at.is_defined() {
        report.problem = Some(Problem::UndefinedIndex);
        return None;
    }
    let at = i64::from(at.to_integer());
    let from_start = if at < 0 {
        at + i64::try_from(len).unwrap_or(i64::MAX)
    } else {
        at
    };
    let found = usize::try_from(from_start).ok().filter(|&at| at < len);
    if found.is_none() {
        report.problem = Some(Problem::IndexOutOfRange);
    }
    found
}

fn as_decimal(amount: Amount) -> f64 {
    match amount {
        Amount::Undefined => 0.0,
        Amount::Integer(number) => f64::from(number),
        Amount::Decimal(number) => number,
    }
}

fn numbers(a: Number, operator: Operator, b: Number, report: &mut Report) -> Number {
    if operator == Operator::Eor {
        report.has_eor = true;
    }
    let was_undefined = a.was_undefined || b.was_undefined;
    let amount = match (a.amount, b.amount) {
        (Amount::Undefined, _) | (_, Amount::Undefined) => Amount::Undefined,
        (Amount::Integer(a), Amount::Integer(b)) => integers(a, operator, b, report),
        (first, second) => decimals(first, operator, second, report),
    };
    if operator.is_comparison() {
        return Number {
            amount,
            size: None,
            fits_byte: true,
            was_undefined,
            address_count: 0,
        };
    }
    Number {
        amount,
        size: a.size.max(b.size),
        fits_byte: false,
        was_undefined,
        address_count: operator.address_count(&a, &b),
    }
}

fn integers(a: i32, operator: Operator, b: i32, report: &mut Report) -> Amount {
    // Only the lowest five bits of a shift count.
    let shift = b.cast_unsigned();
    Amount::Integer(match operator {
        Operator::Power if b < 0 => {
            report.problem = Some(Problem::NegativeExponent);
            0
        }
        Operator::Power => a.wrapping_pow(b.cast_unsigned()),
        Operator::Multiply => a.wrapping_mul(b),
        Operator::Divide | Operator::IntegerDivide | Operator::Modulo if b == 0 => {
            report.problem = Some(Problem::DivisionByZero);
            0
        }
        Operator::Divide | Operator::IntegerDivide => a.wrapping_div(b),
        Operator::Modulo => a.wrapping_rem(b),
        Operator::ShiftLeft => a.wrapping_shl(shift),
        Operator::ArithmeticShiftRight => a.wrapping_shr(shift),
        Operator::LogicalShiftRight => a.cast_unsigned().wrapping_shr(shift).cast_signed(),
        Operator::Add => a.wrapping_add(b),
        Operator::Subtract => a.wrapping_sub(b),
        Operator::And => a & b,
        Operator::Or => a | b,
        Operator::Eor | Operator::Xor => a ^ b,
        _ => i32::from(operator.compare(&a, &b)),
    })
}

/// Works on two numbers of which at least one is a decimal.
fn decimals(first: Amount, operator: Operator, second: Amount, report: &mut Report) -> Amount {
    let (a, b) = (as_decimal(first), as_decimal(second));
    let as_whole = |amount| match amount {
        Amount::Integer(number) => number,
        amount => whole(as_decimal(amount)),
    };
    if operator.is_about_bits() || operator == Operator::Modulo {
        if operator.is_about_bits() {
            let is_decimal = |amount| usize::from(matches!(amount, Amount::Decimal(_)));
            report.cut_decimals = is_decimal(first) + is_decimal(second);
        }
        return integers(as_whole(first), operator, as_whole(second), report);
    }
    Amount::Decimal(match operator {
        Operator::Power => a.powf(b),
        Operator::Multiply => a * b,
        Operator::Divide | Operator::IntegerDivide if b == 0.0 => {
            report.problem = Some(Problem::DivisionByZero);
            if operator == Operator::IntegerDivide {
                return Amount::Integer(0);
            }
            0.0
        }
        Operator::Divide => a / b,
        Operator::IntegerDivide => return Amount::Integer(whole(a / b)),
        Operator::Add => a + b,
        Operator::Subtract => a - b,
        Operator::ShiftLeft | Operator::ArithmeticShiftRight => {
            // A whole number that a program shifts stays whole.
            let by = as_whole(second);
            if let Amount::Integer(a) = first {
                return integers(a, operator, by, report);
            }
            if operator == Operator::ShiftLeft {
                a * 2.0_f64.powf(f64::from(by))
            } else {
                a / f64::from(1_i32.wrapping_shl(by.cast_unsigned()))
            }
        }
        _ => return Amount::Integer(i32::from(operator.compare(&a, &b))),
    })
}

//! Works out what an expression is worth.

use lang198x_syntax::{CharSet, Diagnostic, DiagnosticKind, TextRange, encode};

use crate::ast::{Call, Expr, Literal, Unpseudo, View};
use crate::kinds;
use crate::value::{Encoding, Function, Number, Operator, Problem, Report, Unary, Value};

/// What an expression can ask about the program around it.
///
/// ```
/// use lang198x_acme::{Context, Value};
///
/// /// A program with one symbol.
/// struct Border;
///
/// impl Context for Border {
///     fn symbol(&mut self, name: &str) -> Option<Value> {
///         (name == "border").then(|| Value::from(0xd020))
///     }
/// }
/// ```
pub trait Context {
    /// Returns the value of a symbol, whose name has its `.` or `@`. Nothing means that the
    /// program has not given it a value yet.
    fn symbol(&mut self, name: &str) -> Option<Value>;

    /// Returns the value of an anonymous label, such as `--` or `+`.
    fn anonymous(&mut self, name: &str) -> Option<Value> {
        let _ = name;
        None
    }

    /// Returns the program counter, `*`.
    fn program_counter(&mut self) -> Option<Number> {
        None
    }

    /// Returns how much `!pseudopc` adds to an address, over the innermost `levels` of its
    /// blocks. The address is a symbol, or the program counter if there is no name.
    ///
    /// # Errors
    ///
    /// The symbol may not be an address, or it may be in fewer blocks than that.
    fn pseudopc(&mut self, name: Option<&str>, levels: usize) -> Result<i32, NoPseudopc> {
        let _ = (name, levels);
        Err(NoPseudopc::NotAnAddress)
    }

    /// Returns how characters become numbers.
    fn encoding(&self) -> &Encoding {
        &Encoding::Raw
    }

    /// Returns the character set of the source file, or nothing if it is UTF-8. ACME reads
    /// bytes, so a string has the bytes that its file has.
    fn char_set(&self) -> Option<CharSet> {
        None
    }
}

/// Why an address has no other address outside `!pseudopc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoPseudopc {
    /// The symbol is not a label.
    NotAnAddress,
    /// The address is in fewer blocks than there are `&`.
    NoBlock,
}

impl std::fmt::Display for NoPseudopc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotAnAddress => "`&` works only on labels and `*`",
            Self::NoBlock => "This address is in fewer `!pseudopc` blocks than there are `&`",
        })
    }
}

impl std::error::Error for NoPseudopc {}

/// The value of an expression, and what ACME says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    value: Value,
    undefined_count: usize,
    weight: usize,
    diagnostics: Vec<Diagnostic>,
    warnings: Vec<Warning>,
}

impl Evaluation {
    /// Returns the value. After a mistake, it is what ACME goes on with.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// Returns the value without the rest.
    #[must_use]
    pub fn into_value(self) -> Value {
        self.value
    }

    /// Whether something that is not known yet can still change the value. ACME then reads
    /// the program again.
    ///
    /// This can be false even if a symbol has no value, as in `[later, 1][1]`.
    #[must_use]
    pub fn is_undefined(&self) -> bool {
        self.undefined_count > 0
    }

    /// Returns how many times ACME counts the expression as undefined. It reads the program
    /// again only while the sum of these goes down.
    pub(crate) fn undefined_count(&self) -> usize {
        self.undefined_count
    }

    /// Returns the size of the values that the symbols have.
    pub(crate) fn weight(&self) -> usize {
        self.weight
    }

    /// Returns what is wrong. ACME refuses what is *invalid*. A symbol without a value is
    /// *unknown*, and matters only if [`is_undefined`](Self::is_undefined) says so.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns what ACME warns about, but assembles.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }
}

/// Something that ACME warns about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    range: TextRange,
    message: &'static str,
}

impl Warning {
    /// Returns where it is in the source.
    #[must_use]
    pub fn range(&self) -> TextRange {
        self.range
    }

    /// Returns what it says.
    #[must_use]
    pub fn message(&self) -> &str {
        self.message
    }
}

/// Works out the value of an expression, as ACME does.
///
/// The expression comes from the tree of [`parse`](crate::parse). If the parser found a mistake
/// in it, the value is not defined, and this does not report the mistake again.
///
/// ```
/// use lang198x_acme::ast::{Item, PseudoOp, SourceFile, View};
/// use lang198x_acme::{Context, Profile, Value, evaluate, parse};
///
/// struct Nothing;
///
/// impl Context for Nothing {
///     fn symbol(&mut self, _: &str) -> Option<Value> {
///         None
///     }
/// }
///
/// let found = parse("!byte 7.5 / 2.5 + len(\"abc\")\n", Profile::ACME_0_97)?;
/// let file = SourceFile::cast(found.tree().root()).expect("the root is a program");
/// let statement = file.statements().next().expect("it has a statement");
/// let Some(Item::PseudoOp(byte)) = statement.items().next() else { panic!() };
/// let value = byte.values().next().expect("it has a value");
///
/// assert_eq!(evaluate(&value, &mut Nothing).value(), &Value::from(6.0));
/// # Ok::<(), lang198x_acme::ParseError>(())
/// ```
pub fn evaluate(expression: &Expr, context: &mut dyn Context) -> Evaluation {
    let mut evaluator = Evaluator {
        context,
        undefined_count: 0,
        weight: 0,
        diagnostics: Vec::new(),
        warnings: Vec::new(),
    };
    let result = evaluator.value(expression);
    let (value, is_broken) = match result {
        Ok(value) => (value, false),
        Err(Broken) => (Value::UNDEFINED, true),
    };
    Evaluation {
        undefined_count: evaluator.undefined_count + usize::from(is_broken || !value.is_defined()),
        weight: evaluator.weight,
        value,
        diagnostics: evaluator.diagnostics,
        warnings: evaluator.warnings,
    }
}

/// How many numbers and characters the symbols of one expression can have. ACME stops only when
/// the memory is full.
const MAX_WEIGHT: usize = 1 << 22;

/// The parser found a mistake here, so part of the expression is missing.
struct Broken;

struct Evaluator<'c> {
    context: &'c mut dyn Context,
    undefined_count: usize,
    weight: usize,
    diagnostics: Vec<Diagnostic>,
    warnings: Vec<Warning>,
}

impl Evaluator<'_> {
    /// Works out a value. A long sum is as deep in the tree as it is long, so this goes down
    /// its left side with a loop.
    fn value(&mut self, expression: &Expr) -> Result<Value, Broken> {
        let mut waiting = Vec::new();
        let mut first = expression.clone();
        loop {
            let next = match &first {
                Expr::Binary(binary) => binary.left(),
                Expr::Index(index) => index.base(),
                _ => break,
            };
            waiting.push(std::mem::replace(&mut first, next.ok_or(Broken)?));
        }
        let mut value = self.single(&first)?;
        while let Some(expression) = waiting.pop() {
            let (operator, second) = match &expression {
                Expr::Binary(binary) => {
                    let token = binary.operator().ok_or(Broken)?;
                    let operator = Operator::from_text(token.text()).ok_or(Broken)?;
                    (operator, binary.right())
                }
                Expr::Index(index) => (Operator::Index, index.index()),
                _ => return Err(Broken),
            };
            let second = self.value(&second.ok_or(Broken)?)?;
            let mut report = Report::default();
            value = value.binary(operator, second, self.context.encoding(), &mut report);
            self.report(&expression, None, report);
        }
        Ok(value)
    }

    fn single(&mut self, expression: &Expr) -> Result<Value, Broken> {
        match expression {
            Expr::Name(name) => {
                let name = name.ident().ok_or(Broken)?;
                let value = self.context.symbol(name.text());
                self.known(expression, name.text(), value)
            }
            Expr::AnonymousReference(label) => {
                let text = label.syntax().text().to_string();
                let value = self.context.anonymous(&text);
                self.known(expression, &text, value)
            }
            Expr::ProgramCounter(_) => {
                let value = self.context.program_counter().map(Value::from);
                self.known(expression, "*", value)
            }
            Expr::Spliced(_) => {
                self.say(
                    DiagnosticKind::Unsupported,
                    expression,
                    "The value of a symbol decides what this text is",
                );
                Err(Broken)
            }
            Expr::Literal(literal) => self.literal(literal),
            Expr::Unpseudo(unpseudo) => self.unpseudo(unpseudo),
            Expr::Paren(paren) => self.value(&paren.value().ok_or(Broken)?),
            Expr::List(list) => Ok(Value::List(
                list.items()
                    .map(|item| self.value(&item))
                    .collect::<Result<_, _>>()?,
            )),
            Expr::Call(call) => self.call(call),
            Expr::Unary(unary) => {
                let token = unary.operator().ok_or(Broken)?;
                let operator = match token.text() {
                    "<" => Some(Unary::Byte(0)),
                    ">" => Some(Unary::Byte(8)),
                    "^" => Some(Unary::Byte(16)),
                    // Two dashes do nothing at all.
                    dashes if dashes.starts_with('-') => {
                        (dashes.len() % 2 == 1).then_some(Unary::Negate)
                    }
                    _ => Some(Unary::Not),
                };
                let value = self.value(&unary.value().ok_or(Broken)?)?;
                Ok(match operator {
                    Some(operator) => self.unary(expression, operator, value),
                    None => value,
                })
            }
            Expr::Index(_) | Expr::Binary(_) => self.value(expression),
        }
    }

    fn call(&mut self, call: &Call) -> Result<Value, Broken> {
        let name = call.function().ok_or(Broken)?;
        let function = Function::from_name(name.text()).ok_or(Broken)?;
        let value = self.value(&call.argument().ok_or(Broken)?)?;
        let expression = Expr::Call(call.clone());
        Ok(self.unary(&expression, Unary::Function(function), value))
    }

    fn unary(&mut self, expression: &Expr, operator: Unary, value: Value) -> Value {
        let mut report = Report::default();
        let value = value.unary(operator, &mut report);
        self.report(expression, Some(operator), report);
        value
    }

    /// Says that a symbol has no value, if it has none.
    fn known(
        &mut self,
        expression: &Expr,
        name: &str,
        value: Option<Value>,
    ) -> Result<Value, Broken> {
        let value = value.unwrap_or(Value::UNDEFINED);
        // Each value here is copied once, so this limits the whole expression.
        self.weight = self.weight.saturating_add(value.weight().0);
        if self.weight > MAX_WEIGHT {
            let message = "The values here are too big to work out";
            self.say(DiagnosticKind::Unsupported, expression, message);
            return Err(Broken);
        }
        // A list with an unknown number in it is fine: ACME asks only about the symbol.
        if matches!(&value, Value::Number(number) if !number.is_defined()) {
            let message = format!("`{name}` has no value yet");
            self.say(DiagnosticKind::Unknown, expression, message);
        }
        Ok(value)
    }

    fn unpseudo(&mut self, unpseudo: &Unpseudo) -> Result<Value, Broken> {
        let expression = Expr::Unpseudo(unpseudo.clone());
        let levels = unpseudo.levels();
        let target = unpseudo.target().ok_or(Broken)?;
        let name = match &target {
            Expr::Name(name) => Some(name.ident().ok_or(Broken)?),
            _ => None,
        };
        let value = self.single(&target)?;
        let Value::Number(number) = &value else {
            let message = format!("`&` works only on numbers, but this is a {}", value.kind());
            self.say(DiagnosticKind::Invalid, &expression, message);
            return Ok(value);
        };
        match number.amount() {
            crate::value::Amount::Undefined => Ok(value),
            crate::value::Amount::Decimal(_) => {
                let message = "`&` works only on addresses, but this is a decimal";
                self.say(DiagnosticKind::Invalid, &expression, message);
                Ok(value)
            }
            crate::value::Amount::Integer(address) => {
                let name = name.as_ref().map(|name| name.text());
                match self.context.pseudopc(name, levels) {
                    Ok(offset) => Ok(number.with_integer(address.wrapping_sub(offset)).into()),
                    Err(error) => {
                        self.say(DiagnosticKind::Invalid, &expression, error.to_string());
                        Ok(value)
                    }
                }
            }
        }
    }

    fn literal(&mut self, literal: &Literal) -> Result<Value, Broken> {
        let token = literal.token().ok_or(Broken)?;
        let text = token.text();
        let expression = Expr::Literal(literal.clone());
        match token.kind() {
            kinds::INTEGER => {
                if let Some(digits) = text.strip_prefix('%').or_else(|| text.strip_prefix("0b"))
                    && digits.len() % 4 != 0
                {
                    let message = "The digits of a binary number usually come in groups of four";
                    self.warn(&expression, message);
                }
                Ok(integer(text).into())
            }
            kinds::DECIMAL => Ok(decimal(text).into()),
            kinds::STRING => Ok(Value::String(self.characters(text)?)),
            kinds::CHARACTER => {
                let bytes = self.characters(text)?;
                let Some(&first) = bytes.first() else {
                    return Err(Broken);
                };
                // The parser reports the others, because they do not depend on the file.
                if bytes.len() > 1 && !text.is_ascii() {
                    let message = "This character has more than one byte in the file";
                    self.say(DiagnosticKind::Invalid, &expression, message);
                }
                Ok(i32::from(self.context.encoding().encode(first)).into())
            }
            _ => Err(Broken),
        }
    }

    /// Returns the bytes between quotes, as the file has them.
    fn characters(&self, text: &str) -> Result<Vec<u8>, Broken> {
        let inside = text.get(1..text.len() - 1).ok_or(Broken)?;
        let bytes = match self.context.char_set() {
            Some(set) => encode(inside, set).map_err(|_| Broken)?,
            None => inside.as_bytes().to_vec(),
        };
        let mut found = Vec::with_capacity(bytes.len());
        let mut bytes = bytes.into_iter();
        while let Some(byte) = bytes.next() {
            if byte != b'\\' {
                found.push(byte);
                continue;
            }
            found.push(match bytes.next().ok_or(Broken)? {
                same @ (b'\\' | b'\'' | b'"') => same,
                b'0' => 0,
                b't' => b'\t',
                b'n' => b'\n',
                b'r' => b'\r',
                b'x' => {
                    let mut digit = || {
                        let digit = char::from(bytes.next()?).to_digit(16)?;
                        u8::try_from(digit).ok()
                    };
                    let high = digit().ok_or(Broken)?;
                    high << 4 | digit().ok_or(Broken)?
                }
                _ => return Err(Broken),
            });
        }
        Ok(found)
    }

    fn report(&mut self, expression: &Expr, operator: Option<Unary>, report: Report) {
        self.undefined_count += usize::from(report.hides_undefined);
        for _ in 0..report.cut_decimals {
            let message = "This operator drops what is after the decimal point";
            self.warn(expression, message);
        }
        if report.has_eor {
            self.warn(expression, "`EOR` is out of date. Use `XOR` instead");
        }
        let Some(problem) = report.problem else {
            return;
        };
        let name = operator.map_or_else(
            || match expression {
                Expr::Binary(binary) => binary
                    .operator()
                    .map_or_else(String::new, |token| token.text().to_owned()),
                _ => "[".to_owned(),
            },
            |operator| operator.name().to_owned(),
        );
        let message = match problem {
            Problem::DivisionByZero => "ACME cannot divide by zero".to_owned(),
            Problem::NegativeExponent => {
                "A whole number cannot have a negative power, but a decimal can".to_owned()
            }
            Problem::OutOfRange => format!("`{name}` needs a number from -1 to 1"),
            Problem::UndefinedIndex => "The number between `[` and `]` is not known yet".to_owned(),
            Problem::IndexOutOfRange => "There is no item with this number".to_owned(),
            Problem::Kind(kind) => format!("`{name}` cannot work on this {kind}"),
            Problem::Kinds(first, _) if name == "[" && first == "number" => {
                "Only a string or a list can have `[` after it".to_owned()
            }
            Problem::Kinds(_, second) if name == "[" => {
                format!("The item needs a number between `[` and `]`, not a {second}")
            }
            Problem::Kinds(first, second) if first == second => {
                format!("`{name}` cannot work on two {first}s")
            }
            Problem::Kinds(first, second) => {
                format!("`{name}` cannot work on a {first} and a {second}")
            }
        };
        self.say(DiagnosticKind::Invalid, expression, message);
    }

    fn say(&mut self, kind: DiagnosticKind, expression: &Expr, message: impl Into<String>) {
        let range = expression.syntax().text_range();
        self.diagnostics.push(Diagnostic::new(kind, range, message));
    }

    fn warn(&mut self, expression: &Expr, message: &'static str) {
        self.warnings.push(Warning {
            range: expression.syntax().text_range(),
            message,
        });
    }
}

/// Reads a whole number. A digit too many makes it wrap, as in ACME.
fn integer(text: &str) -> Number {
    let (digits, radix) = if let Some(digits) = text.strip_prefix('%') {
        (digits, 2)
    } else if let Some(digits) = text.strip_prefix("0b") {
        (digits, 2)
    } else if let Some(digits) = text.strip_prefix('$') {
        (digits, 16)
    } else if let Some(digits) = text.strip_prefix("0x") {
        (digits, 16)
    } else if let Some(digits) = text.strip_prefix('&') {
        (digits, 8)
    } else {
        (text, 10)
    };
    let value = digits.chars().fold(0_i32, |value, digit| {
        let digit = match digit {
            '#' => 1,
            '.' => 0,
            _ => digit.to_digit(radix).unwrap_or(0),
        };
        value
            .wrapping_mul(radix.cast_signed())
            .wrapping_add(digit.cast_signed())
    });
    // More digits than the number needs ask for a longer address.
    let (byte, word) = match radix {
        2 => (8, 16),
        8 => (3, 6),
        16 => (2, 4),
        _ => return value.into(),
    };
    let size = if digits.len() > word {
        (value < 65536).then_some(3)
    } else if digits.len() > byte {
        (value < 256).then_some(2)
    } else {
        None
    };
    Number::from(value).with_size(size)
}

/// Reads a decimal. ACME reads the digits before the point as a whole number, which wraps.
fn decimal(text: &str) -> f64 {
    let (before, after) = text.split_once('.').unwrap_or((text, ""));
    let mut value = f64::from(integer(before).to_integer());
    let mut divisor = 1.0;
    for digit in after.chars().filter_map(|digit| digit.to_digit(10)) {
        value = 10.0 * value + f64::from(digit);
        divisor *= 10.0;
    }
    value / divisor
}

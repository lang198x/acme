//! Values, and the operators between them.
//!
//! The order of the operators comes from `alu.c`. A higher number goes first.

use lang198x_syntax::{Checkpoint, DiagnosticKind};

use super::{MAX_DEPTH, Parser, Skip, Step, continues_name, quoted_len, starts_name};
use crate::kinds;

/// The functions, whose names count only in front of a `(`.
pub(crate) const FUNCTIONS: &[&str] = &[
    "addr",
    "address",
    "arccos",
    "arcsin",
    "arctan",
    "cos",
    "dec",
    "float",
    "hex",
    "int",
    "is_list",
    "is_number",
    "is_string",
    "len",
    "sin",
    "tan",
];

/// The operators that are words, with their places in the order.
const WORDS: &[(&str, u8)] = &[
    ("and", 20),
    ("asl", 30),
    ("asr", 30),
    ("div", 34),
    ("eor", 18),
    ("lsl", 30),
    ("lsr", 30),
    ("mod", 34),
    ("or", 16),
    ("xor", 18),
];

const POWER: u8 = 37;

/// Whether an expression is one pair of brackets with everything in it, which is how an
/// operand says that it points to an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Parens,
    Other,
}

impl Parser<'_> {
    /// Reads a value, which must be there.
    pub(super) fn value(&mut self) -> Step {
        let from = self.at;
        let (_, is_open) = self.address()?;
        if is_open {
            self.invalid(from, self.at, "A `(` has no `)`");
            return Err(Skip);
        }
        Ok(())
    }

    /// Reads values with commas between them.
    pub(super) fn values(&mut self) -> Step {
        self.value()?;
        while self.comma() {
            self.value()?;
        }
        Ok(())
    }

    /// Reads the value in an operand, which can leave one `(` open, as in `($12,x)`. Returns
    /// whether brackets hold all of it, and whether one is open.
    pub(super) fn address(&mut self) -> Step<(bool, bool)> {
        self.blanks();
        if !self.has_value() {
            return self.fail("Expected a value here");
        }
        let from = self.at;
        // A value never holds another statement, so neither count is in use.
        self.depth = 0;
        self.open_parens = 0;
        let form = self.expression(0)?;
        if self.open_parens > 1 {
            self.invalid(from, self.at, "More than one `(` has no `)`");
            return Err(Skip);
        }
        Ok((form == Form::Parens, self.open_parens == 1))
    }

    /// Whether a value can start here.
    fn has_value(&self) -> bool {
        self.peek().is_some_and(|c| {
            continues_name(c)
                || matches!(
                    c,
                    '+' | '-'
                        | '!'
                        | '<'
                        | '>'
                        | '^'
                        | '['
                        | '('
                        | '"'
                        | '\''
                        | '%'
                        | '&'
                        | '$'
                        | '*'
                        | '.'
                        | '@'
                        | '?'
                )
        }) && !self.at_end()
    }

    /// Reads operators and values, as long as each operator's place is `least` or more.
    fn expression(&mut self, least: u8) -> Step<Form> {
        if self.depth == MAX_DEPTH {
            self.report(
                DiagnosticKind::Unsupported,
                self.at,
                self.at,
                format!("Values can nest only {MAX_DEPTH} deep here"),
            );
            return Err(Skip);
        }
        self.depth += 1;
        let form = self.operators(least);
        self.depth -= 1;
        form
    }

    fn operators(&mut self, least: u8) -> Step<Form> {
        self.blanks();
        let start = self.tree.checkpoint();
        let mut form = self.operand_of(start)?;
        loop {
            if self.next() == Some('[') {
                self.node_at(start, kinds::INDEX, |p| {
                    p.blanks();
                    p.take(kinds::L_BRACK, 1);
                    p.expression(0)?;
                    p.expect(']', kinds::R_BRACK)
                })?;
                form = Form::Other;
                continue;
            }
            let Some((len, place)) = self.operator()? else {
                return Ok(form);
            };
            if place < least {
                return Ok(form);
            }
            // Only powers group from the right.
            let next = if place == POWER { place } else { place + 1 };
            self.node_at(start, kinds::BINARY, |p| {
                p.blanks();
                p.take(kinds::OPERATOR, len);
                p.expression(next)
            })?;
            form = Form::Other;
        }
    }

    /// Finds the operator that comes next, without taking it: its length and its place.
    fn operator(&mut self) -> Step<Option<(usize, u8)>> {
        if self.at_end() {
            return Ok(None);
        }
        let after = self.after_blanks();
        let place = |text: &str| match text {
            "|" => 16,
            "&" => 20,
            "=" | "==" => 22,
            "!=" | "<>" | "><" => 24,
            "<=" | "<" | ">=" | ">" => 26,
            "<<" | ">>" | ">>>" => 30,
            "+" | "-" => 32,
            "*" | "/" | "%" => 34,
            _ => POWER,
        };
        for len in (1..=3).rev() {
            let Some(text) = after.get(..len) else {
                continue;
            };
            if matches!(
                text,
                "|" | "&"
                    | "="
                    | "=="
                    | "!="
                    | "<>"
                    | "><"
                    | "<="
                    | "<"
                    | ">="
                    | ">"
                    | "<<"
                    | ">>"
                    | ">>>"
                    | "+"
                    | "-"
                    | "*"
                    | "/"
                    | "%"
                    | "^"
            ) {
                return Ok(Some((len, place(text))));
            }
        }
        if after.starts_with('!') {
            return self.fail("Only `!=` can follow a value");
        }
        if after.starts_with('?') {
            self.blanks();
            return self.depends_on_splice();
        }
        if !after.starts_with(starts_name) {
            return Ok(None);
        }
        self.blanks();
        let word = self.word();
        if self.peek_at(word.len()) == Some('?') {
            return self.depends_on_splice();
        }
        let found = WORDS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(word));
        let Some(&(_, place)) = found else {
            let message = format!("`{word}` is not an operator");
            self.invalid(self.at, self.at + word.len(), message);
            return Err(Skip);
        };
        Ok(Some((word.len(), place)))
    }

    /// Reads one value, with the operators in front of it.
    fn operand_of(&mut self, start: Checkpoint) -> Step<Form> {
        match self.peek() {
            Some('+') => self.node(kinds::ANONYMOUS_REFERENCE, |p| {
                p.take(kinds::ANONYMOUS, p.span(|c| c == '+'));
                Ok(Form::Other)
            }),
            Some('-') => self.minus(),
            Some('!') => self.unary(1, 38),
            Some('<' | '>' | '^') => self.unary(1, 28),
            Some('(') => self.parens(),
            Some('[') => self.list(),
            Some(quote @ ('"' | '\'')) => self.quoted(quote),
            Some('&') => self.octal_or_unpseudo(),
            Some('*') => self.node(kinds::PROGRAM_COUNTER, |p| {
                p.take(kinds::STAR, 1);
                Ok(Form::Other)
            }),
            Some('%' | '$') => self.number(),
            Some(c) if c.is_ascii_digit() => self.number(),
            Some('.') if self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) => self.number(),
            Some('.' | '@' | '?') => self.name().map(|()| Form::Other),
            Some(c) if starts_name(c) => self.word_value(start),
            _ => self.fail("Expected a value here"),
        }
    }

    /// Reads an operator with one value after it.
    fn unary(&mut self, len: usize, place: u8) -> Step<Form> {
        self.node(kinds::UNARY, |p| {
            p.take(kinds::OPERATOR, len);
            p.expression(place)
        })?;
        Ok(Form::Other)
    }

    /// Dashes are the name of an anonymous label if nothing for them to change follows.
    fn minus(&mut self) -> Step<Form> {
        let len = self.span(|c| c == '-');
        let after = self.rest()[len..].trim_start_matches(super::is_blank);
        if super::ends(after) || after.starts_with([')', ',']) {
            return self.node(kinds::ANONYMOUS_REFERENCE, |p| {
                p.take(kinds::ANONYMOUS, len);
                Ok(Form::Other)
            });
        }
        self.unary(len, 36)
    }

    /// `(value)`. ACME lets the `)` be missing, and leaves the operand to say if it may be.
    fn parens(&mut self) -> Step<Form> {
        self.node(kinds::PAREN, |p| {
            p.take(kinds::L_PAREN, 1);
            p.expression(0)?;
            if p.next() == Some(')') {
                p.blanks();
                p.take(kinds::R_PAREN, 1);
            } else {
                p.open_parens += 1;
            }
            Ok(Form::Parens)
        })
    }

    fn list(&mut self) -> Step<Form> {
        self.node(kinds::LIST, |p| {
            p.take(kinds::L_BRACK, 1);
            if p.next() != Some(']') {
                p.expression(0)?;
                while p.comma() {
                    p.expression(0)?;
                }
            }
            p.expect(']', kinds::R_BRACK)?;
            Ok(Form::Other)
        })
    }

    /// Reads a name, a function or `NOT`.
    fn word_value(&mut self, start: Checkpoint) -> Step<Form> {
        let word = self.word();
        match self.peek_at(word.len()) {
            Some('?') => self.name()?,
            _ if word.eq_ignore_ascii_case("not") => return self.unary(word.len(), 38),
            Some('(') => {
                if !FUNCTIONS.iter().any(|one| one.eq_ignore_ascii_case(word)) {
                    let message = format!("`{word}` is not a function");
                    self.invalid(self.at, self.at + word.len(), message);
                    return Err(Skip);
                }
                self.plain_name(word.len())?;
                self.node_at(start, kinds::CALL, Self::parens)?;
            }
            _ => self.plain_name(word.len())?,
        }
        Ok(Form::Other)
    }

    /// `&17` is an octal number. `&label` is an address outside `!pseudopc`.
    fn octal_or_unpseudo(&mut self) -> Step<Form> {
        if matches!(self.peek_at(1), Some('0'..='7')) {
            return self.number();
        }
        self.node(kinds::UNPSEUDO, |p| {
            p.take(kinds::AMPERSAND, p.span(|c| c == '&'));
            if p.peek() == Some('*') {
                p.node(kinds::PROGRAM_COUNTER, |p| {
                    p.take(kinds::STAR, 1);
                    Ok(())
                })?;
            } else {
                p.name()?;
            }
            Ok(Form::Other)
        })
    }

    fn number(&mut self) -> Step<Form> {
        let rest = self.rest();
        let digits = |from: usize, fits: fn(char) -> bool| {
            rest[from..].find(|c| !fits(c)).unwrap_or(rest.len() - from)
        };
        let is_binary = |c| matches!(c, '0' | '1' | '.' | '#');
        let is_decimal = |c: char| c.is_ascii_digit();
        let (prefix, count) = if rest.starts_with('%') {
            (1, digits(1, is_binary))
        } else if rest.starts_with("0b") {
            (2, digits(2, is_binary))
        } else if rest.starts_with('$') {
            (1, digits(1, |c| c.is_ascii_hexdigit()))
        } else if rest.starts_with("0x") {
            (2, digits(2, |c| c.is_ascii_hexdigit()))
        } else if rest.starts_with('&') {
            (1, digits(1, |c| matches!(c, '0'..='7')))
        } else {
            (0, digits(0, is_decimal))
        };
        let mut kind = kinds::INTEGER;
        let mut len = prefix + count;
        if prefix == 0 && rest[len..].starts_with('.') {
            kind = kinds::DECIMAL;
            len += 1 + digits(len + 1, is_decimal);
        }
        // The value of a `?` can give more digits.
        if self.peek_at(len) == Some('?') {
            return self.spliced(kind, len).map(|()| Form::Other);
        }
        if len == prefix {
            let message = format!("`{}` needs digits after it", &rest[..prefix]);
            self.invalid(self.at, self.at + prefix, message);
        }
        self.node(kinds::LITERAL, |p| {
            p.take(kind, len);
            Ok(Form::Other)
        })
    }

    /// A string in double quotes, or one character in single quotes.
    fn quoted(&mut self, quote: char) -> Step<Form> {
        let from = self.at;
        let (len, is_closed) = quoted_len(self.rest(), quote);
        if !is_closed {
            self.invalid(
                from,
                from + len,
                "The quotes are still open at the end of the line",
            );
            self.node(kinds::LITERAL, |p| {
                p.take(kinds::UNTERMINATED, len);
                Ok(())
            })?;
            return Err(Skip);
        }
        let inside = &self.rest()[1..len - 1];
        let characters = self.escapes(inside, from + 1);
        let kind = if quote == '"' {
            kinds::STRING
        } else {
            match characters {
                0 => self.invalid(from, from + len, "Expected a character between the quotes"),
                1 if !inside.is_ascii() => self.report(
                    DiagnosticKind::Unknown,
                    from,
                    from + len,
                    "This is one character only if the file has one byte for it",
                ),
                1 => {}
                _ => self.invalid(
                    from,
                    from + len,
                    "Single quotes can hold only one character",
                ),
            }
            kinds::CHARACTER
        };
        self.node(kinds::LITERAL, |p| {
            p.take(kind, len);
            Ok(Form::Other)
        })
    }

    /// Checks each backslash, and returns how many characters there are.
    pub(super) fn escapes(&mut self, inside: &str, from: usize) -> usize {
        let mut count = 0;
        let mut chars = inside.char_indices();
        while let Some((at, c)) = chars.next() {
            count += 1;
            if c != '\\' {
                continue;
            }
            let after = &inside[at + 1..];
            match chars.next().map(|(_, c)| c) {
                Some('\\' | '\'' | '"' | '0' | 't' | 'n' | 'r') => {}
                Some('x') => {
                    let digits = after[1..]
                        .bytes()
                        .take(2)
                        .take_while(u8::is_ascii_hexdigit)
                        .count();
                    for _ in 0..digits {
                        chars.next();
                    }
                    if digits < 2 {
                        let to = from + at + 2 + digits;
                        self.invalid(from + at, to, "`\\x` needs two hexadecimal digits");
                    }
                }
                other => {
                    let len = other.map_or(0, char::len_utf8);
                    self.invalid(
                        from + at,
                        from + at + 1 + len,
                        "Only `\\\\`, `\\'`, `\\\"`, `\\0`, `\\t`, `\\n`, `\\r` and `\\x` have a meaning",
                    );
                }
            }
        }
        count
    }
}

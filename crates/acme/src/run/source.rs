//! The text of a program, and the text that a `?` makes of it. From ACME's `input.c`.

use std::rc::Rc;
use std::sync::Arc;

use lang198x_syntax::{CharSet, Diagnostic, Parse, TextRange, TextSize, decode};

use crate::ast::{SourceFile, View};
use crate::parser::{
    ParseError, State, block_len, continues_name, is_blank, parse_part, quoted_len, starts_name,
};
use crate::{Profile, Value, value::Amount};

/// A part of a text, and where it comes from.
#[derive(Debug, Clone, Copy)]
struct Piece {
    at: usize,
    /// Where it is in the file.
    from: usize,
    /// How much of the file it stands for, if a `?` made it.
    made_from: Option<usize>,
}

/// A file, or a statement that is read again.
#[derive(Debug)]
pub(super) struct Source {
    pub(super) id: usize,
    pub(super) file: Arc<str>,
    pub(super) text: String,
    pub(super) char_set: Option<CharSet>,
    pub(super) has_question: bool,
    parse: Parse,
    states: Vec<State>,
    pieces: Vec<Piece>,
    /// The same, but with places in the text that this one was made from.
    outer: Vec<Piece>,
}

impl Source {
    /// Reads a file.
    pub(super) fn from_file(
        id: usize,
        file: &str,
        bytes: &[u8],
        profile: Profile,
    ) -> Result<Self, ParseError> {
        let (text, char_set) = match std::str::from_utf8(bytes) {
            Ok(text) => (text.to_owned(), None),
            Err(_) => {
                let text = decode(bytes, CharSet::Latin1).map(lang198x_syntax::Decoded::into_text);
                (text.unwrap_or_default(), Some(CharSet::Latin1))
            }
        };
        let start = State::start(profile.cpu());
        let (parse, states) = parse_part(&text, start, true)?;
        Ok(Self {
            id,
            file: file.into(),
            has_question: text.contains('?'),
            text,
            char_set,
            parse,
            states,
            pieces: vec![Piece {
                at: 0,
                from: 0,
                made_from: None,
            }],
            outer: Vec::new(),
        })
    }

    pub(super) fn root(&self) -> Option<SourceFile> {
        SourceFile::cast(self.parse.tree().root())
    }

    pub(super) fn state(&self, at: usize) -> Option<State> {
        let place = self.states.binary_search_by_key(&at, |one| one.at).ok()?;
        self.states.get(place).copied()
    }

    /// Returns the parser's reports that start from one place to before another.
    pub(super) fn diagnostics(&self, from: usize, to: usize) -> &[Diagnostic] {
        let all = self.parse.diagnostics();
        let place = |at| all.partition_point(|one| one.range().start().to_usize() < at);
        let (start, end) = (place(from), place(to));
        all.get(start..end).unwrap_or_default()
    }

    fn piece(&self, at: usize) -> Piece {
        let place = self.pieces.partition_point(|one| one.at <= at);
        self.pieces[place.max(1) - 1]
    }

    /// Returns the place in the file of a character, or of the end of the text.
    fn start_in_file(&self, at: usize) -> usize {
        let piece = self.piece(at);
        match piece.made_from {
            Some(_) => piece.from,
            None => piece.from + (at - piece.at),
        }
    }

    /// Returns the place in the file after the character that ends here.
    fn end_in_file(&self, at: usize) -> usize {
        let Some(last) = at.checked_sub(1) else {
            return self.start_in_file(0);
        };
        let piece = self.piece(last);
        match piece.made_from {
            Some(len) => piece.from + len,
            None => piece.from + (at - piece.at),
        }
    }

    /// Returns where a part of the text is in the file.
    pub(super) fn range_in_file(&self, range: TextRange) -> TextRange {
        let start = self.start_in_file(range.start().to_usize());
        let end = self.end_in_file(range.end().to_usize()).max(start);
        let size = |at| TextSize::new(u32::try_from(at).unwrap_or(u32::MAX));
        TextRange::new(size(start), size(end)).unwrap_or(range)
    }

    /// Reads a new text for a part of this one.
    pub(super) fn again(
        &self,
        id: usize,
        spliced: Spliced,
        state: State,
    ) -> Result<Rc<Self>, ParseError> {
        let start = State {
            at: 0,
            cpu_is_sure: true,
            ..state
        };
        let (parse, states) = parse_part(&spliced.text, start, false)?;
        Ok(Rc::new(Self {
            id,
            file: Arc::clone(&self.file),
            has_question: spliced.text.contains('?'),
            text: spliced.text,
            char_set: self.char_set,
            parse,
            states,
            pieces: spliced.pieces,
            outer: spliced.outer,
        }))
    }

    /// Copies a part of the text without a change.
    pub(super) fn copy(&self, from: usize, to: usize) -> Spliced {
        let mut spliced = Spliced::default();
        spliced.copy(self, from, to);
        spliced
    }

    /// Copies a part of the text, and puts the value of a symbol in place of each `?`. The
    /// blocks stay as they are.
    ///
    /// `only_first` leaves what follows the first block as it is, because an `!if` reads it
    /// later.
    pub(super) fn splice(
        &self,
        from: usize,
        to: usize,
        prefix: &str,
        only_first: bool,
        value: &mut dyn FnMut(&str) -> Option<Value>,
    ) -> Spliced {
        let mut spliced = Spliced::default();
        if !prefix.is_empty() {
            spliced.insert(prefix, self.start_in_file(from), 0, (from, 0));
        }
        let mut at = from;
        let mut copied = from;
        while at < to {
            let rest = &self.text[at..to];
            match rest.as_bytes()[0] {
                quote @ (b'"' | b'\'') => at += quoted_len(rest, char::from(quote)).0,
                b'{' => {
                    at += 1 + block_len(&rest[1..]);
                    if only_first {
                        break;
                    }
                }
                b'?' => {
                    spliced.copy(self, copied, at);
                    let (len, name) = question(rest);
                    let start = self.start_in_file(at);
                    let len_in_file = self.end_in_file(at + len).saturating_sub(start);
                    let text = match name {
                        Ok(name) => self.text_of(value(name)),
                        Err(problem) => Err(problem),
                    };
                    match text {
                        Ok(text) => spliced.insert(&text, start, len_in_file, (at, len)),
                        Err(problem) => {
                            spliced.problems.push(SpliceProblem {
                                at: spliced.text.len(),
                                raw: (at, at + len),
                                problem,
                            });
                        }
                    }
                    at += len;
                    copied = at;
                }
                _ => at += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
        spliced.copy(self, copied, to);
        spliced
    }

    /// Returns what a `?` puts into the text.
    fn text_of(&self, value: Option<Value>) -> Result<String, Problem> {
        let text = match value.ok_or(Problem::NoValue)? {
            Value::Number(number) => match number.amount() {
                Amount::Integer(number) => number.to_string(),
                _ => return Err(Problem::NoInteger),
            },
            Value::String(bytes) => self.text_from(&bytes),
            Value::List(_) => return Err(Problem::List),
        };
        // ACME has read the line ends and comments of the file already, so these are only
        // characters now, and no statement has a place for them.
        if text.contains([':', ';', '\n', '\r', '?']) {
            return Err(Problem::Character);
        }
        if text.contains(['{', '}', '"', '\'']) {
            return Err(Problem::Structure);
        }
        Ok(text)
    }

    /// Returns bytes as this file would write them.
    pub(super) fn text_from(&self, bytes: &[u8]) -> String {
        self.char_set
            .and_then(|set| decode(bytes, set).ok())
            .map_or_else(
                || String::from_utf8_lossy(bytes).into_owned(),
                lang198x_syntax::Decoded::into_text,
            )
    }

    /// Returns where the text that this one was made from goes on after a place here. There is
    /// no such place in the middle of what a `?` puts in.
    pub(super) fn place_after(&self, at: usize) -> Option<usize> {
        let last = at.checked_sub(1)?;
        let number = self.outer.partition_point(|one| one.at <= last);
        let piece = self.outer.get(number.checked_sub(1)?)?;
        let end = self.outer.get(number).map_or(self.text.len(), |one| one.at);
        match piece.made_from {
            None => Some(piece.from + (at - piece.at)),
            Some(len) => (end == at).then_some(piece.from + len),
        }
    }
}

/// Whether a statement's own text, without its blocks, has a `?`.
pub(super) fn has_splice(text: &str, only_first: bool) -> bool {
    let mut at = 0;
    while let Some(found) = text[at..].find(['"', '\'', '{', '?']) {
        at += found;
        let rest = &text[at..];
        match rest.as_bytes()[0] {
            b'?' => return true,
            b'{' if only_first => return false,
            b'{' => at += 1 + block_len(&rest[1..]),
            quote => at += quoted_len(rest, char::from(quote)).0,
        }
    }
    false
}

/// Reads `?name` or `?(name)`. Returns its length too.
fn question(text: &str) -> (usize, Result<&str, Problem>) {
    let mut len = 1;
    let in_parens = text[len..].starts_with('(');
    len += usize::from(in_parens);
    let blanks = |at: usize| text[at..].find(|c| !is_blank(c)).unwrap_or(0);
    len += blanks(len);
    let start = text[len..].trim_start_matches(['.', '@']);
    let prefix = (text.len() - len - start.len()).min(1);
    let body = &text[len + prefix..];
    let body = if prefix == 1 || body.starts_with(starts_name) {
        body.find(|c| !continues_name(c)).unwrap_or(body.len())
    } else {
        0
    };
    let name = &text[len..len + prefix + body];
    if name.is_empty() || matches!(name, "." | "@") {
        return (len, Err(Problem::NoName));
    }
    len += name.len();
    if in_parens {
        len += blanks(len);
        if !text[len..].starts_with(')') {
            return (len, Err(Problem::NoParen));
        }
        len += 1;
    }
    (len, Ok(name))
}

/// Why a `?` puts nothing into the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    NoName,
    NoParen,
    NoValue,
    NoInteger,
    List,
    Character,
    Structure,
}

impl Problem {
    pub(super) fn is_unsupported(self) -> bool {
        self == Self::Structure
    }

    pub(super) fn message(self) -> &'static str {
        match self {
            Self::NoName => "Expected the name of a symbol after `?`",
            Self::NoParen => "Expected `)` here",
            Self::NoValue => "The symbol after `?` needs a value before here",
            Self::NoInteger => "The symbol after `?` has to be a whole number or a string",
            Self::List => "The symbol after `?` is a list",
            Self::Character => {
                "The symbol after `?` has a character that ACME cannot take from there"
            }
            Self::Structure => "A `?` that puts a bracket or a quote here is not supported",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SpliceProblem {
    /// Where it is in the new text.
    pub(super) at: usize,
    /// Where it is in the old text.
    pub(super) raw: (usize, usize),
    pub(super) problem: Problem,
}

/// A text with values in place of each `?`.
#[derive(Debug, Default)]
pub(super) struct Spliced {
    text: String,
    pieces: Vec<Piece>,
    outer: Vec<Piece>,
    pub(super) problems: Vec<SpliceProblem>,
}

impl Spliced {
    pub(super) fn len(&self) -> usize {
        self.text.len()
    }

    fn copy(&mut self, source: &Source, from: usize, to: usize) {
        let mut at = from;
        while at < to {
            let piece = source.piece(at);
            let next = source.pieces.partition_point(|one| one.at <= at);
            let end = source.pieces.get(next).map_or(to, |one| one.at.min(to));
            self.pieces.push(Piece {
                at: self.text.len(),
                from: source.start_in_file(at),
                made_from: piece.made_from,
            });
            self.outer.push(Piece {
                at: self.text.len(),
                from: at,
                made_from: None,
            });
            self.text.push_str(&source.text[at..end]);
            at = end;
        }
        if self.pieces.is_empty() {
            self.pieces.push(Piece {
                at: 0,
                from: source.start_in_file(from),
                made_from: None,
            });
        }
    }

    fn insert(&mut self, text: &str, from: usize, len: usize, outer: (usize, usize)) {
        if text.is_empty() {
            return;
        }
        self.pieces.push(Piece {
            at: self.text.len(),
            from,
            made_from: Some(len),
        });
        self.outer.push(Piece {
            at: self.text.len(),
            from: outer.0,
            made_from: Some(outer.1),
        });
        self.text.push_str(text);
    }
}

//! Names, and the values that `?` puts into them.

use lang198x_syntax::SyntaxKind;

use super::{Parser, Skip, Step, continues_name, starts_name};
use crate::kinds;

impl Parser<'_> {
    /// Reads the name of a symbol, with its `.` or `@`.
    pub(super) fn name(&mut self) -> Step {
        let len = self.name_len();
        match self.peek_at(len) {
            Some('?') => self.spliced(kinds::IDENT, len),
            _ if len == 0 => self.fail("Expected a name here"),
            _ => self.plain_name(len),
        }
    }

    /// The length of a name from here, or 0 if there is none.
    fn name_len(&self) -> usize {
        match self.peek() {
            Some('.' | '@') => {
                let rest = &self.rest()[1..];
                let len = rest.find(|c| !continues_name(c)).unwrap_or(rest.len());
                // The value of a `?` can be the whole name.
                if len == 0 && !rest.starts_with('?') {
                    0
                } else {
                    len + 1
                }
            }
            Some(c) if starts_name(c) => self.span(continues_name),
            _ => 0,
        }
    }

    pub(super) fn plain_name(&mut self, len: usize) -> Step {
        self.node(kinds::NAME, |p| {
            p.take(kinds::IDENT, len);
            Ok(())
        })
    }

    /// Reads text that has a `?` after its first `len` bytes.
    pub(super) fn spliced(&mut self, first: SyntaxKind, len: usize) -> Step {
        self.node(kinds::SPLICED, |p| p.splices(first, len))
    }

    pub(super) fn splices(&mut self, first: SyntaxKind, len: usize) -> Step {
        self.take(first, len);
        while let Some(c) = self.peek() {
            if c == '?' {
                self.substitution()?;
            } else if continues_name(c) {
                self.take(kinds::IDENT, self.span(continues_name));
            } else {
                break;
            }
        }
        Ok(())
    }

    /// `?name` or `?(name)`. The name cannot have a `?` of its own.
    fn substitution(&mut self) -> Step {
        self.node(kinds::SUBSTITUTION, |p| {
            p.take(kinds::QUESTION, 1);
            let in_parens = p.peek() == Some('(');
            if in_parens {
                p.take(kinds::L_PAREN, 1);
            }
            p.blanks();
            let len = p.name_len();
            let prefix_alone = len == 1 && matches!(p.peek(), Some('.' | '@'));
            if len == 0 || prefix_alone {
                return p.fail("Expected the name of a symbol after `?`");
            }
            p.plain_name(len)?;
            if in_parens {
                p.expect(')', kinds::R_PAREN)?;
            }
            Ok(())
        })
    }

    /// Reads one of a few words. Capital letters do not matter.
    pub(super) fn keyword(&mut self, words: &[&'static str], message: &str) -> Step<&'static str> {
        self.blanks();
        let word = self.word();
        if self.peek_at(word.len()) == Some('?') {
            return self.depends_on_splice();
        }
        let found = words.iter().find(|one| one.eq_ignore_ascii_case(word));
        let Some(found) = found else {
            self.invalid(self.at, self.at + word.len(), message);
            return Err(Skip);
        };
        self.take(kinds::KEYWORD, word.len());
        Ok(found)
    }

    /// Reads the size after a name, such as `+2`, and returns its number.
    pub(super) fn size(&mut self) -> Step<Option<u8>> {
        if self.peek() != Some('+') {
            return Ok(None);
        }
        let size = match self.peek_at(1) {
            Some('1') => 1,
            Some('2') => 2,
            Some('3') => 3,
            _ => return self.fail("Only `+1`, `+2` or `+3` can follow a name"),
        };
        self.take(kinds::SIZE, 2);
        Ok(Some(size))
    }
}

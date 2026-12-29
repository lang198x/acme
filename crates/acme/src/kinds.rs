//! The kinds of tokens and nodes in an ACME program.
//!
//! Whitespace, newlines, comments and errors use the kinds that every Lang198x language
//! shares, from [`SyntaxKind`]. Everything else is numbered here.

use lang198x_syntax::SyntaxKind;

const fn kind(offset: u16) -> SyntaxKind {
    match SyntaxKind::language(SyntaxKind::FIRST_LANGUAGE + offset) {
        Some(kind) => kind,
        None => panic!("language kinds start at SyntaxKind::FIRST_LANGUAGE"),
    }
}

/// Declares each kind as a constant, numbered in order, and the table of their names,
/// so that a kind and its name cannot drift apart.
macro_rules! kinds {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        kinds!(@number 0u16; $($(#[$doc])* $name,)*);

        const NAMES: &[&str] = &[$(stringify!($name),)*];
    };
    (@number $n:expr; $(#[$doc:meta])* $name:ident, $($rest:tt)*) => {
        $(#[$doc])*
        pub const $name: SyntaxKind = kind($n);
        kinds!(@number $n + 1; $($rest)*);
    };
    (@number $n:expr;) => {};
}

kinds! {
    /// The mark at the start of a file that says it is UTF-8. ACME skips it.
    BYTE_ORDER_MARK,
    /// The name of a symbol, a macro or a zone, with its `.` or `@`.
    IDENT,
    /// The name of an instruction, such as `lda`.
    MNEMONIC,
    /// The name of a pseudo opcode with its `!`, such as `!byte`.
    PSEUDO_OP_NAME,
    /// A word that has a meaning in its place, such as `else`, `in` or `pet`.
    KEYWORD,
    /// `x`, `y`, `z`, `s` or `sp`, after the comma of an operand.
    REGISTER,
    /// The size after a name, such as the `+1` in `lda+1`.
    SIZE,
    /// A whole number, such as `42`, `$2a`, `%..#.#.#.` or `&52`.
    INTEGER,
    /// A number with a decimal point.
    DECIMAL,
    /// The digits after `!hex`.
    HEX_DIGITS,
    /// A string in double quotes.
    STRING,
    /// A character in single quotes.
    CHARACTER,
    /// A string or a character that its line ends before its closing quote.
    UNTERMINATED,
    /// The name of a file in ACME's library, such as `<cbm/kernal.a>`.
    LIBRARY_PATH,
    /// An operator, such as `+`, `>>>` or `AND`.
    OPERATOR,
    /// The dashes or pluses of an anonymous label, such as `--`.
    ANONYMOUS,
    /// `*`, the program counter.
    STAR,
    /// `+`, before the name of a macro.
    PLUS,
    /// `~`, before a symbol that a macro can change.
    TILDE,
    /// `?`, before a symbol whose value becomes part of the text.
    QUESTION,
    /// `&`, before a label whose address outside `!pseudopc` is wanted.
    AMPERSAND,
    /// `=`, which gives a symbol its value.
    EQUALS,
    /// `#`, before a value in an operand.
    HASH,
    /// `:`, between statements.
    COLON,
    /// `,`
    COMMA,
    /// `(`
    L_PAREN,
    /// `)`
    R_PAREN,
    /// `[`
    L_BRACK,
    /// `]`
    R_BRACK,
    /// `{`
    L_BRACE,
    /// `}`
    R_BRACE,

    /// A whole file.
    SOURCE_FILE,
    /// A statement, with the label in front of it.
    STATEMENT,
    /// Statements between `{` and `}`.
    BLOCK,
    /// A label where it is made.
    LABEL,
    /// `name = value`
    ASSIGNMENT,
    /// `*= address`
    SET_PC,
    /// An instruction with its operand.
    INSTRUCTION,
    /// What an instruction works on.
    OPERAND,
    /// The use of a macro, such as `+name 1, 2`.
    MACRO_CALL,
    /// `~name`, given to a macro, or in its list of parameters.
    REFERENCE,
    /// A pseudo opcode that has no kind of its own, with its values and its block.
    PSEUDO_OP,
    /// `!macro name a, b { … }`
    MACRO_DEFINITION,
    /// `!if`, `!ifdef` or `!ifndef`, with all its branches.
    IF,
    /// A condition and what it decides. An `else` branch has no condition.
    BRANCH,
    /// `!for`
    FOR,
    /// `!do`
    DO,
    /// `!while`
    WHILE,
    /// `while` or `until` in a `!do`, with its value.
    CONDITION,

    /// A symbol, where it is used or named.
    NAME,
    /// Text that depends on a symbol's value, such as `table?i`.
    SPLICED,
    /// `?name` or `?(name)`
    SUBSTITUTION,
    /// A number, a string or a character.
    LITERAL,
    /// `*`, used as a value.
    PROGRAM_COUNTER,
    /// An anonymous label, used as a value.
    ANONYMOUS_REFERENCE,
    /// `&label`, the label's address outside `!pseudopc`.
    UNPSEUDO,
    /// A value in round brackets. In `($12,x)`, the `)` belongs to the operand.
    PAREN,
    /// `[1, 2, 3]`
    LIST,
    /// `list[0]`
    INDEX,
    /// A function with its value, such as `sin(x)`.
    CALL,
    /// An operator and its one value.
    UNARY,
    /// An operator between two values.
    BINARY,
}

/// Returns the name of a kind, such as `"INSTRUCTION"`, if ACME programs have it.
#[must_use]
pub fn name(kind: SyntaxKind) -> Option<&'static str> {
    if let Some(name) = kind.shared_name() {
        return Some(name);
    }
    let index = kind.get().checked_sub(SyntaxKind::FIRST_LANGUAGE)?;
    NAMES.get(usize::from(index)).copied()
}

//! Typed views over the syntax tree.
//!
//! Each view wraps one kind of node and names its parts. It holds no data of its own.
//! Every part is optional, because a broken program may lack it.
//!
//! ```
//! use lang198x_acme::ast::{Item, SourceFile, View};
//! use lang198x_acme::{Mode, Profile, parse};
//!
//! let found = parse("loop lda ($fb),y : bne loop\n", Profile::ACME_0_97)?;
//! let file = SourceFile::cast(found.tree().root()).expect("the root is a program");
//! let first = file.statements().next().expect("it has a statement");
//! let items: Vec<_> = first.items().collect();
//! let [Item::Label(label), Item::Instruction(instruction)] = &items[..] else { panic!() };
//! assert_eq!(label.name().expect("it has a name").text(), "loop");
//! assert_eq!(instruction.mode(), Some(Mode::IndirectY));
//! # Ok::<(), lang198x_acme::ParseError>(())
//! ```

use lang198x_syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

use crate::{Cpu, Mode, kinds};

/// A typed view of a node.
pub trait View: Sized {
    /// Returns the view of `node`, if `node` is of the view's kind.
    fn cast(node: SyntaxNode) -> Option<Self>;

    /// Returns the node that the view wraps.
    fn syntax(&self) -> &SyntaxNode;
}

macro_rules! views {
    ($($(#[$doc:meta])* $name:ident = $kind:ident,)*) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq, Eq, Hash)]
            pub struct $name(SyntaxNode);

            impl View for $name {
                fn cast(node: SyntaxNode) -> Option<Self> {
                    (node.kind() == kinds::$kind).then_some(Self(node))
                }

                fn syntax(&self) -> &SyntaxNode {
                    &self.0
                }
            }
        )*
    };
}

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$variant_doc:meta])* $variant:ident,)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$variant_doc])* $variant($variant),)*
        }

        impl View for $name {
            fn cast(node: SyntaxNode) -> Option<Self> {
                None$(.or_else(|| $variant::cast(node.clone()).map(Self::$variant)))*
            }

            fn syntax(&self) -> &SyntaxNode {
                match self {
                    $(Self::$variant(view) => view.syntax(),)*
                }
            }
        }
    };
}

views! {
    /// A whole file.
    SourceFile = SOURCE_FILE,
    /// A statement, with its label.
    Statement = STATEMENT,
    /// Statements between `{` and `}`.
    Block = BLOCK,
    /// A label where it is made, such as `loop`, `.next` or `--`.
    Label = LABEL,
    /// `border = $d020`
    Assignment = ASSIGNMENT,
    /// `*= $c000`
    SetPc = SET_PC,
    /// An instruction, such as `lda #5`.
    Instruction = INSTRUCTION,
    /// What an instruction works on.
    Operand = OPERAND,
    /// `+name 1, ~result`
    MacroCall = MACRO_CALL,
    /// `~result`
    Reference = REFERENCE,
    /// A pseudo opcode that has no view of its own, such as `!byte 1, 2`.
    PseudoOp = PSEUDO_OP,
    /// `!macro name a, b { … }`
    MacroDefinition = MACRO_DEFINITION,
    /// `!if`, `!ifdef` or `!ifndef`, with all its branches.
    If = IF,
    /// A condition and what it decides.
    Branch = BRANCH,
    /// `!for i, 1, 8 { … }` or `!for i in list { … }`
    For = FOR,
    /// `!do while a { … } until b`
    Do = DO,
    /// `!while a { … }`
    While = WHILE,
    /// `while` or `until` in a `!do`, with its value.
    Condition = CONDITION,

    /// A symbol.
    Name = NAME,
    /// Text that depends on a symbol's value, such as `table?i`.
    Spliced = SPLICED,
    /// A number, a string or a character.
    Literal = LITERAL,
    /// `*`, used as a value.
    ProgramCounter = PROGRAM_COUNTER,
    /// An anonymous label, used as a value.
    AnonymousReference = ANONYMOUS_REFERENCE,
    /// `&label`
    Unpseudo = UNPSEUDO,
    /// A value in round brackets.
    Paren = PAREN,
    /// `[1, 2, 3]`
    List = LIST,
    /// `list[0]`
    Index = INDEX,
    /// `sin(x)`
    Call = CALL,
    /// `-x`, or another operator with one value.
    Unary = UNARY,
    /// `a + b`, or another operator with two values.
    Binary = BINARY,
}

choices! {
    /// One part of a statement.
    Item {
        /// A label.
        Label,
        /// A symbol and its value.
        Assignment,
        /// A change of the program counter.
        SetPc,
        /// An instruction.
        Instruction,
        /// The use of a macro.
        MacroCall,
        /// A pseudo opcode.
        PseudoOp,
        /// A macro.
        MacroDefinition,
        /// A choice between blocks.
        If,
        /// A loop that counts, or goes through a list.
        For,
        /// A loop that can check at both ends.
        Do,
        /// A loop that checks first.
        While,
    }
}

choices! {
    /// A value.
    Expr {
        /// A symbol.
        Name,
        /// Text that depends on a symbol's value.
        Spliced,
        /// A number, a string or a character.
        Literal,
        /// The program counter.
        ProgramCounter,
        /// An anonymous label.
        AnonymousReference,
        /// An address outside `!pseudopc`.
        Unpseudo,
        /// A value in round brackets.
        Paren,
        /// A list.
        List,
        /// One item of a list, or one character of a string.
        Index,
        /// A function with its value.
        Call,
        /// An operator with one value.
        Unary,
        /// An operator with two values.
        Binary,
    }
}

fn nodes(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
    node.children().filter_map(SyntaxElement::into_node)
}

/// Returns the words between the values, such as `overlay`.
pub(crate) fn keywords(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    tokens(node).filter(|token| token.kind() == kinds::KEYWORD)
}

pub(crate) fn tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    node.children().filter_map(SyntaxElement::into_token)
}

fn child<T: View>(node: &SyntaxNode) -> Option<T> {
    children(node).next()
}

fn children<T: View>(node: &SyntaxNode) -> impl Iterator<Item = T> + use<T> {
    nodes(node).filter_map(T::cast)
}

fn token(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    tokens(node).find(|token| token.kind() == kind)
}

/// Returns the 1, 2 or 3 of a size such as `+2`.
fn size(node: &SyntaxNode) -> Option<u8> {
    token(node, kinds::SIZE)?
        .text()
        .strip_prefix('+')?
        .parse()
        .ok()
}

impl SourceFile {
    /// Returns the statements that are not in a block.
    pub fn statements(&self) -> impl Iterator<Item = Statement> {
        children(&self.0)
    }
}

impl Block {
    /// Returns the statements in the block.
    pub fn statements(&self) -> impl Iterator<Item = Statement> {
        children(&self.0)
    }
}

impl Statement {
    /// Returns the label, if there is one, and what follows it.
    pub fn items(&self) -> impl Iterator<Item = Item> {
        children(&self.0)
    }
}

impl Label {
    /// Returns the name, or the dashes or pluses of an anonymous label. A name with a `?` in
    /// it has none.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        child::<Name>(&self.0)
            .and_then(|name| name.ident())
            .or_else(|| token(&self.0, kinds::ANONYMOUS))
    }

    /// Returns the size that the program gives the address, from 1 to 3 bytes.
    #[must_use]
    pub fn size(&self) -> Option<u8> {
        size(&self.0)
    }
}

impl Assignment {
    /// Returns the symbol, which is a [`Expr::Name`] or a [`Expr::Spliced`].
    #[must_use]
    pub fn target(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the size that the program gives the value, from 1 to 3 bytes.
    #[must_use]
    pub fn size(&self) -> Option<u8> {
        size(&self.0)
    }

    /// Returns the value.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        children(&self.0).nth(1)
    }
}

impl SetPc {
    /// Returns the new address.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }
}

impl Instruction {
    /// Returns the name. A name with a `?` in it has none.
    #[must_use]
    pub fn mnemonic(&self) -> Option<SyntaxToken> {
        token(&self.0, kinds::MNEMONIC)
    }

    /// Returns the size that the program asks for, from 1 to 3 bytes, as in `lda+2`.
    #[must_use]
    pub fn size(&self) -> Option<u8> {
        size(&self.0)
    }

    /// Returns the operands. Only `mvn`, `mvp` and the likes of `bbr0` have two.
    pub fn operands(&self) -> impl Iterator<Item = Operand> {
        children(&self.0)
    }

    /// Returns how the program writes the operand. An instruction with two operands has no
    /// mode, and neither has a mix of brackets and registers that means nothing.
    ///
    /// ACME decides between addresses of one, two and three bytes later, from the value.
    #[must_use]
    pub fn mode(&self) -> Option<Mode> {
        let mut operands = self.operands();
        let Some(operand) = operands.next() else {
            return Some(Mode::Implied);
        };
        if operands.next().is_some() {
            return None;
        }
        operand.mode()
    }
}

impl Operand {
    /// Returns the value, without the `#`, the registers and the brackets of an indirect
    /// address that ends in a register, such as `($12,x)`.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns how the operand is written. A mix that no instruction has gives nothing.
    #[must_use]
    pub fn mode(&self) -> Option<Mode> {
        if token(&self.0, kinds::HASH).is_some() {
            return Some(Mode::Immediate);
        }
        // The registers before and after the bracket that closes an open one.
        let (mut inside, mut outside) = (None, None);
        let mut is_long = false;
        for token in tokens(&self.0) {
            match token.kind() {
                kinds::L_BRACK => is_long = true,
                kinds::R_PAREN => {
                    inside = outside.take();
                }
                kinds::REGISTER => {
                    outside = token.text().chars().next().map(|c| c.to_ascii_lowercase());
                }
                _ => {}
            }
        }
        let is_indirect = matches!(self.value()?, Expr::Paren(_));
        Mode::from_parts(is_long, is_indirect, inside, outside)
    }
}

impl MacroCall {
    /// Returns the macro's name, which is a [`Expr::Name`] or a [`Expr::Spliced`].
    #[must_use]
    pub fn name(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the nodes of the values: an expression, or a [`Reference`].
    pub fn arguments(&self) -> impl Iterator<Item = SyntaxNode> {
        nodes(&self.0).skip(1)
    }
}

impl Reference {
    /// Returns the symbol, which is a [`Expr::Name`] or a [`Expr::Spliced`].
    #[must_use]
    pub fn name(&self) -> Option<Expr> {
        child(&self.0)
    }
}

impl PseudoOp {
    /// Returns the name with its `!`, such as `!byte`.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        token(&self.0, kinds::PSEUDO_OP_NAME)
    }

    /// Returns the values.
    pub fn values(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }

    /// Returns the symbol and value of a `!set`.
    #[must_use]
    pub fn assignment(&self) -> Option<Assignment> {
        child(&self.0)
    }

    /// Returns the processor that a `!cpu` chooses.
    #[must_use]
    pub fn cpu(&self) -> Option<Cpu> {
        let name = self.name()?;
        if !name.text().eq_ignore_ascii_case("!cpu") {
            return None;
        }
        Cpu::from_name(token(&self.0, kinds::KEYWORD)?.text())
    }

    /// Returns the block.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

impl MacroDefinition {
    /// Returns the macro's name, which is a [`Expr::Name`] or a [`Expr::Spliced`].
    #[must_use]
    pub fn name(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the nodes of the parameters: a [`Name`], a [`Spliced`] or a [`Reference`].
    pub fn parameters(&self) -> impl Iterator<Item = SyntaxNode> {
        nodes(&self.0)
            .skip(1)
            .filter(|node| node.kind() != kinds::BLOCK && node.kind() != SyntaxKind::ERROR)
    }

    /// Returns what the macro does.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

impl If {
    /// Returns the branches, in order. ACME takes the first one whose condition is true.
    pub fn branches(&self) -> impl Iterator<Item = Branch> {
        children(&self.0)
    }
}

impl Branch {
    /// Returns the words that start the branch, in small letters, such as `else` and `if`.
    pub(crate) fn words(&self) -> Vec<String> {
        let first =
            token(&self.0, kinds::PSEUDO_OP_NAME).map(|name| name.text()[1..].to_ascii_lowercase());
        let others = keywords(&self.0).map(|word| word.text().to_ascii_lowercase());
        first.into_iter().chain(others).collect()
    }

    /// Returns the value that `!if` checks, or the symbol of `!ifdef` or `!ifndef`. An
    /// `else` has none.
    #[must_use]
    pub fn condition(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the block. An `!ifdef` without one decides about the rest of its statement.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

impl For {
    /// Returns the symbol that changes, which is a [`Expr::Name`] or a [`Expr::Spliced`].
    #[must_use]
    pub fn counter(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the size that the program gives the counter, from 1 to 3 bytes.
    #[must_use]
    pub fn size(&self) -> Option<u8> {
        size(&self.0)
    }

    /// Returns the first and last number, or the list that follows `in`.
    pub fn values(&self) -> impl Iterator<Item = Expr> {
        children(&self.0).skip(1)
    }

    /// Returns what the loop repeats.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

impl Do {
    /// Returns the conditions before and after the block. Either can be missing.
    pub fn conditions(&self) -> impl Iterator<Item = Condition> {
        children(&self.0)
    }

    /// Returns what the loop repeats.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

impl While {
    /// Returns the value that the loop checks.
    #[must_use]
    pub fn condition(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns what the loop repeats.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

impl Condition {
    /// Returns `while` or `until`, as the program writes it.
    #[must_use]
    pub fn keyword(&self) -> Option<SyntaxToken> {
        token(&self.0, kinds::KEYWORD)
    }

    /// Returns the value that the loop checks.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }
}

impl Name {
    /// Returns the name, with its `.` or `@`.
    #[must_use]
    pub fn ident(&self) -> Option<SyntaxToken> {
        token(&self.0, kinds::IDENT)
    }
}

impl Literal {
    /// Returns the text. Its kind says whether it is a number, a decimal, a string or a
    /// character.
    #[must_use]
    pub fn token(&self) -> Option<SyntaxToken> {
        tokens(&self.0).next()
    }
}

impl Unpseudo {
    /// Returns the address, which is a [`Expr::Name`], a [`Expr::Spliced`] or a
    /// [`Expr::ProgramCounter`].
    #[must_use]
    pub fn target(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns how many `&` there are. Each one is for one `!pseudopc` block.
    #[must_use]
    pub fn levels(&self) -> usize {
        token(&self.0, kinds::AMPERSAND).map_or(0, |token| token.text().len())
    }
}

impl Paren {
    /// Returns the value between the brackets.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }
}

impl List {
    /// Returns the items.
    pub fn items(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }
}

impl Index {
    /// Returns the list or the string.
    #[must_use]
    pub fn base(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the place in it.
    #[must_use]
    pub fn index(&self) -> Option<Expr> {
        children(&self.0).nth(1)
    }
}

impl Call {
    /// Returns the name of the function.
    #[must_use]
    pub fn function(&self) -> Option<SyntaxToken> {
        child::<Name>(&self.0)?.ident()
    }

    /// Returns the function's value.
    #[must_use]
    pub fn argument(&self) -> Option<Expr> {
        child::<Paren>(&self.0)?.value()
    }
}

impl Unary {
    /// Returns the operator. Several dashes in a row are one operator.
    #[must_use]
    pub fn operator(&self) -> Option<SyntaxToken> {
        token(&self.0, kinds::OPERATOR)
    }

    /// Returns the value.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }
}

impl Binary {
    /// Returns the value on the left.
    #[must_use]
    pub fn left(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Returns the operator.
    #[must_use]
    pub fn operator(&self) -> Option<SyntaxToken> {
        token(&self.0, kinds::OPERATOR)
    }

    /// Returns the value on the right.
    #[must_use]
    pub fn right(&self) -> Option<Expr> {
        children(&self.0).nth(1)
    }
}

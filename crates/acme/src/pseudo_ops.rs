//! The names of the pseudo opcodes, from ACME 0.97's `pseudoopcodes.c`.

/// What a pseudo opcode is followed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PseudoOp {
    /// One or more values.
    Values,
    Value,
    Nothing,
    Fill,
    Align,
    ValueThenValues,
    Hex,
    To,
    SymbolList,
    Binary,
    Source,
    ConversionTable,
    Xor,
    PseudoPc,
    Cpu,
    LongRegisters,
    ShortRegisters,
    Set,
    Zone,
    /// A block, or the rest of the statement.
    Prefix,
    Break,
    Return,
    EndOfFile,
    Macro,
    For,
    Do,
    While,
    If,
    IfDef,
    IfNotDef,
    // ACME knows these names, and refuses them.
    Cbm,
    RealPc,
    Subzone,
}

const NAMES: &[(&str, PseudoOp)] = &[
    ("08", PseudoOp::Values),
    ("16", PseudoOp::Values),
    ("24", PseudoOp::Values),
    ("32", PseudoOp::Values),
    ("8", PseudoOp::Values),
    ("addr", PseudoOp::Prefix),
    ("address", PseudoOp::Prefix),
    ("al", PseudoOp::LongRegisters),
    ("align", PseudoOp::Align),
    ("as", PseudoOp::ShortRegisters),
    ("be16", PseudoOp::Values),
    ("be24", PseudoOp::Values),
    ("be32", PseudoOp::Values),
    ("bin", PseudoOp::Binary),
    ("binary", PseudoOp::Binary),
    ("break", PseudoOp::Break),
    ("by", PseudoOp::Values),
    ("byt", PseudoOp::Values),
    ("byte", PseudoOp::Values),
    ("cbm", PseudoOp::Cbm),
    ("continue", PseudoOp::Break),
    ("convtab", PseudoOp::ConversionTable),
    ("cpu", PseudoOp::Cpu),
    ("ct", PseudoOp::ConversionTable),
    ("debug", PseudoOp::ValueThenValues),
    ("do", PseudoOp::Do),
    ("endoffile", PseudoOp::EndOfFile),
    ("eof", PseudoOp::EndOfFile),
    ("error", PseudoOp::Values),
    ("fi", PseudoOp::Fill),
    ("fill", PseudoOp::Fill),
    ("for", PseudoOp::For),
    ("h", PseudoOp::Hex),
    ("hex", PseudoOp::Hex),
    ("if", PseudoOp::If),
    ("ifdef", PseudoOp::IfDef),
    ("ifndef", PseudoOp::IfNotDef),
    ("info", PseudoOp::Values),
    ("initmem", PseudoOp::Value),
    ("le16", PseudoOp::Values),
    ("le24", PseudoOp::Values),
    ("le32", PseudoOp::Values),
    ("macro", PseudoOp::Macro),
    ("nowarn", PseudoOp::Prefix),
    ("outfilelimit", PseudoOp::Nothing),
    ("outfilestart", PseudoOp::Nothing),
    ("outfilestop", PseudoOp::Nothing),
    ("pet", PseudoOp::Values),
    ("pseudopc", PseudoOp::PseudoPc),
    ("raw", PseudoOp::Values),
    ("realpc", PseudoOp::RealPc),
    ("return", PseudoOp::Return),
    ("rl", PseudoOp::LongRegisters),
    ("rs", PseudoOp::ShortRegisters),
    ("scr", PseudoOp::Values),
    ("scrxor", PseudoOp::ValueThenValues),
    ("serious", PseudoOp::Values),
    ("set", PseudoOp::Set),
    ("skip", PseudoOp::Value),
    ("sl", PseudoOp::SymbolList),
    ("source", PseudoOp::Source),
    ("src", PseudoOp::Source),
    ("subzone", PseudoOp::Subzone),
    ("symbollist", PseudoOp::SymbolList),
    ("sz", PseudoOp::Subzone),
    ("text", PseudoOp::Values),
    ("to", PseudoOp::To),
    ("tx", PseudoOp::Values),
    ("txt", PseudoOp::Values),
    ("warn", PseudoOp::Values),
    ("while", PseudoOp::While),
    ("wo", PseudoOp::Values),
    ("word", PseudoOp::Values),
    ("xor", PseudoOp::Xor),
    ("zn", PseudoOp::Zone),
    ("zone", PseudoOp::Zone),
];

/// Finds a pseudo opcode by its name, without the `!`. Capital letters do not matter.
pub(crate) fn find(name: &str) -> Option<PseudoOp> {
    NAMES
        .iter()
        .find(|(one, _)| one.eq_ignore_ascii_case(name))
        .map(|&(_, op)| op)
}

/// Returns the name of every pseudo opcode that ACME 0.97 accepts, without its `!`, in
/// alphabetical order.
///
/// ```
/// assert!(lang198x_acme::pseudo_ops().any(|name| name == "byte"));
/// ```
pub fn pseudo_ops() -> impl Iterator<Item = &'static str> {
    NAMES
        .iter()
        .filter(|(_, op)| !matches!(op, PseudoOp::Cbm | PseudoOp::RealPc | PseudoOp::Subzone))
        .map(|&(name, _)| name)
}

/// Returns the name of every function, such as `sin`, in alphabetical order.
pub fn functions() -> impl Iterator<Item = &'static str> {
    crate::parser::FUNCTIONS.iter().copied()
}

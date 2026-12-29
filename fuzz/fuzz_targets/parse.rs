//! Parses any text, and works out every expression in it. That must neither panic nor lose any
//! of the text.
#![no_main]

use lang198x_acme::ast::{Expr, View};
use lang198x_acme::value::{Encoding, Layout};
use lang198x_acme::{Context, Profile, Value, evaluate, parse};
use libfuzzer_sys::fuzz_target;

/// Gives some names a value of each kind.
struct Symbols;

impl Context for Symbols {
    fn symbol(&mut self, name: &str) -> Option<Value> {
        match name.len() % 4 {
            0 => None,
            1 => Some(i32::MIN.into()),
            2 => Some(name.into()),
            _ => Some(0.5.into()),
        }
    }
}

fuzz_target!(|text: &str| {
    let found = parse(text, Profile::ACME_0_97).expect("a tree");
    assert_eq!(found.tree().text(), text);
    let nodes = found.tree().root().descendants();
    // Each expression has others in it, so this is enough for a long one.
    for expression in nodes
        .filter_map(|one| one.into_node())
        .filter_map(Expr::cast)
        .take(50)
    {
        let value = evaluate(&expression, &mut Symbols).into_value();
        let _ = value.to_message();
        let _ = Layout::little_endian(2).write(&value, &Encoding::Petscii);
    }
});

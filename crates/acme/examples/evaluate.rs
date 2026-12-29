//! Works out the expression on each line of a file, and prints what ACME's `!warn` would.
//!
//! ```text
//! cargo run --example evaluate -- expressions.txt
//! ```
//!
//! Each line gives `ok` or `refused`, the number of each warning, the size and the addresses
//! of a number, and the value. `scripts/acme-values.py` compares them with ACME.

use lang198x_acme::ast::{Item, SourceFile, View};
use lang198x_acme::syntax::DiagnosticKind;
use lang198x_acme::value::Number;
use lang198x_acme::{Context, Profile, Value, evaluate, parse};

/// The symbols that the script gives to ACME.
struct Symbols;

impl Context for Symbols {
    fn symbol(&mut self, name: &str) -> Option<Value> {
        Some(match name {
            "five" => 5.into(),
            "half" => 2.5.into(),
            "word" => "abc".into(),
            "list" => Value::List(vec![1.into(), "x".into(), 2.5.into()]),
            "here" => Number::from(0x1000).as_address().into(),
            "wide" => Number::from(7).with_size(Some(2)).into(),
            _ => return None,
        })
    }

    fn program_counter(&mut self) -> Option<Number> {
        Some(Number::from(0x1000).as_address())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("give a file of expressions")?;
    for line in std::fs::read_to_string(path)?.lines() {
        let found = parse(&format!("v = {line}\n"), Profile::ACME_0_97)?;
        let is_valid = |found: &[lang198x_acme::syntax::Diagnostic]| {
            found
                .iter()
                .all(|one| one.kind() != DiagnosticKind::Invalid)
        };
        let value = SourceFile::cast(found.tree().root())
            .and_then(|file| file.statements().next())
            .and_then(|statement| statement.items().next())
            .and_then(|item| match item {
                Item::Assignment(assignment) => assignment.value(),
                _ => None,
            });
        let Some(value) = value.filter(|_| is_valid(found.diagnostics())) else {
            println!("refused\t0 0 0\t- -\t");
            continue;
        };
        let result = evaluate(&value, &mut Symbols);
        let is_ok = is_valid(result.diagnostics()) && !result.is_undefined();
        let count = |text: &str| {
            let warnings = result.warnings().iter();
            warnings.filter(|one| one.message().contains(text)).count()
        };
        let number = match result.value() {
            Value::Number(number) => {
                format!("{} {}", number.size().unwrap_or(0), number.address_count())
            }
            _ => "- -".to_owned(),
        };
        println!(
            "{}\t{} {} {}\t{number}\t{}",
            if is_ok { "ok" } else { "refused" },
            count("binary number"),
            count("decimal point"),
            count("EOR"),
            String::from_utf8_lossy(&result.value().to_message()).escape_debug(),
        );
    }
    Ok(())
}

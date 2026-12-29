//! Values, against the answers that ACME 0.97 gave.
//!
//! `scripts/acme-values.py` wrote `values.txt`. It has a line for each expression, and one
//! for each value that `!byte` or one of its relatives writes.

use lang198x_acme::ast::{Expr, Item, SourceFile, View};
use lang198x_acme::syntax::{CharSet, Diagnostic, DiagnosticKind};
use lang198x_acme::value::{Encoding, Layout, Number};
use lang198x_acme::{Context, Evaluation, NoPseudopc, Profile, Value, evaluate, parse};

/// The symbols that the script gives to ACME.
#[derive(Default)]
struct Symbols {
    encoding: Encoding,
    char_set: Option<CharSet>,
}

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

    fn anonymous(&mut self, name: &str) -> Option<Value> {
        (name == "-").then(|| 0x1234.into())
    }

    fn program_counter(&mut self) -> Option<Number> {
        Some(Number::from(0x1000).as_address())
    }

    /// `here` and `*` are in one block, which adds $100.
    fn pseudopc(&mut self, name: Option<&str>, levels: usize) -> Result<i32, NoPseudopc> {
        match (name, levels) {
            (Some("here") | None, 1) => Ok(0x100),
            (Some("here") | None, _) => Err(NoPseudopc::NoBlock),
            _ => Err(NoPseudopc::NotAnAddress),
        }
    }

    fn encoding(&self) -> &Encoding {
        &self.encoding
    }

    fn char_set(&self) -> Option<CharSet> {
        self.char_set
    }
}

fn is_valid(found: &[Diagnostic]) -> bool {
    found
        .iter()
        .all(|one| one.kind() != DiagnosticKind::Invalid)
}

/// Returns the values after `!by`, or nothing if the parser refuses them.
fn values(text: &str) -> Option<Vec<Expr>> {
    let found = parse(&format!("!by {text}\n"), Profile::ACME_0_97).expect("it is short");
    if !is_valid(found.diagnostics()) {
        return None;
    }
    let file = SourceFile::cast(found.tree().root()).expect("the root is a program");
    match file.statements().next()?.items().next()? {
        Item::PseudoOp(op) => Some(op.values().collect()),
        _ => None,
    }
}

fn value(text: &str) -> Evaluation {
    let values = values(text).unwrap_or_else(|| panic!("`{text}` is a value"));
    evaluate(&values[0], &mut Symbols::default())
}

fn message(text: &str) -> String {
    let found = value(text);
    assert_eq!(found.diagnostics().len(), 1, "{text}");
    found.diagnostics()[0].message().to_owned()
}

/// Whether two printed values are the same. The last digits of a sine depend on the computer.
fn is_same(ours: &str, theirs: &str) -> bool {
    match (ours.parse::<f64>(), theirs.parse::<f64>()) {
        (Ok(a), Ok(b)) if a.is_finite() => (a - b).abs() <= b.abs() * 1e-12,
        _ => ours == theirs,
    }
}

fn check_value(expression: &str, answer: &[&str]) -> Result<(), String> {
    let Some(found) = values(expression) else {
        return if answer == ["refused"] {
            Ok(())
        } else {
            Err("the parser refuses it".to_owned())
        };
    };
    let result = evaluate(&found[0], &mut Symbols::default());
    let is_ok = is_valid(result.diagnostics()) && !result.is_undefined();
    let [state, counts, length, is_address, is_plain, value] = answer else {
        return if is_ok {
            Err("ACME refuses it".to_owned())
        } else {
            Ok(())
        };
    };
    if !is_ok {
        return Err(format!("{state} in ACME: {:?}", result.diagnostics()));
    }
    let count = |text: &str| {
        let warnings = result.warnings().iter();
        warnings.filter(|one| one.message().contains(text)).count()
    };
    let ours = [count("binary number"), count("decimal point"), count("EOR")];
    if ours.map(|one| one.to_string()).join(" ") != *counts {
        return Err(format!("{counts} warnings, not {ours:?}"));
    }
    let text = String::from_utf8_lossy(&result.value().to_message()).replace('\t', "\\t");
    if !is_same(&text, value) {
        return Err(format!("{value}, not {text}"));
    }
    if let (Ok(length), Value::Number(number)) = (length.parse::<u8>(), result.value()) {
        let needed = match number.to_integer() {
            0..=0xff => 1,
            0x100..=0xffff => 2,
            _ => 3,
        };
        if number.size().unwrap_or(needed) != length {
            return Err(format!("{length} bytes, not {:?}", number.size()));
        }
    }
    if let Value::Number(number) = result.value() {
        let has = |count: i32| match count {
            0 => *is_plain,
            _ => *is_address,
        };
        for (count, is) in [(0, has(0)), (1, has(1))] {
            if is != "None" && (number.address_count() == count) != (is == "True") {
                return Err(format!("{} addresses", number.address_count()));
            }
        }
    }
    Ok(())
}

fn check_data(directive: &str, text: &str, answer: &str) -> Result<(), String> {
    let (table, directive) = match directive.split_once(" : ") {
        Some((table, directive)) => (table, directive),
        None => ("", directive),
    };
    let encoding = match (table, directive) {
        (_, "!raw") => Encoding::Raw,
        ("!convtab pet", _) | (_, "!pet") => Encoding::Petscii,
        ("!convtab scr", _) | (_, "!scr" | "!scrxor $80,") => Encoding::Screen,
        _ => Encoding::Raw,
    };
    let layout = match directive {
        "!byte" => Layout::little_endian(1),
        "!16" => Layout::little_endian(2),
        "!be16" => Layout::big_endian(2),
        "!24" => Layout::little_endian(3),
        "!be24" => Layout::big_endian(3),
        "!32" => Layout::little_endian(4),
        "!be32" => Layout::big_endian(4),
        "!scrxor $80," => Layout::text(0x80),
        _ => Layout::text(0),
    };
    let mut symbols = Symbols {
        encoding,
        char_set: None,
    };
    let mut bytes = String::new();
    for value in values(text).ok_or("the parser refuses it")? {
        let result = evaluate(&value, &mut symbols);
        let written = layout.write(result.value(), &symbols.encoding);
        if !written.problems().is_empty() {
            bytes = "refused".to_owned();
            break;
        }
        for byte in written.bytes() {
            bytes += &format!("{byte:02x}");
        }
    }
    if bytes == answer {
        Ok(())
    } else {
        Err(format!("{answer}, not {bytes}"))
    }
}

#[test]
fn values_are_the_ones_that_acme_gives() {
    let mut wrong = Vec::new();
    let (mut numbers, mut data) = (0, 0);
    for line in include_str!("values.txt").lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let result = match fields[..] {
            ["value", expression, ref answer @ ..] => {
                numbers += 1;
                check_value(expression, answer)
            }
            ["data", directive, text, answer] => {
                data += 1;
                check_data(directive, text, answer)
            }
            _ => Err("this line has the wrong parts".to_owned()),
        };
        if let Err(why) = result {
            wrong.push(format!("{line}\n    {why}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(numbers > 700 && data > 500, "{numbers} and {data}");
}

#[test]
fn a_mistake_says_what_is_wrong() {
    for (text, expected) in [
        ("1 / 0", "ACME cannot divide by zero"),
        (
            "2 ^ -1",
            "A whole number cannot have a negative power, but a decimal can",
        ),
        ("arcsin(2)", "`arcsin` needs a number from -1 to 1"),
        ("LEN(5)", "`len` cannot work on this number"),
        ("-word", "`-` cannot work on this string"),
        ("dec(half)", "`dec` cannot work on this number"),
        ("word + 1", "`+` cannot work on a string and a number"),
        ("list < list", "`<` cannot work on two lists"),
        ("5[0]", "Only a string or a list can have `[` after it"),
        (
            "word[word]",
            "The item needs a number between `[` and `]`, not a string",
        ),
        ("word[3]", "There is no item with this number"),
        (
            "&half",
            "`&` works only on addresses, but this is a decimal",
        ),
        ("&word", "`&` works only on numbers, but this is a string"),
        ("&five", "`&` works only on labels and `*`"),
        (
            "&&here",
            "This address is in fewer `!pseudopc` blocks than there are `&`",
        ),
    ] {
        assert_eq!(message(text), expected, "{text}");
    }
}

#[test]
fn a_mistake_is_where_the_value_is() {
    let found = value("1 + (word * 2)");
    let range = found.diagnostics()[0].range();
    assert_eq!(range.start().to_usize(), "!by 1 + (".len());
    assert_eq!(range.end().to_usize(), "!by 1 + (word * 2".len());
}

#[test]
fn an_unknown_symbol_is_not_a_mistake() {
    let found = value("later + 1");
    assert!(found.is_undefined());
    assert_eq!(found.diagnostics()[0].kind(), DiagnosticKind::Unknown);
    assert_eq!(found.diagnostics()[0].message(), "`later` has no value yet");
    assert_eq!(found.into_value().to_message(), b"<UNDEFINED NUMBER>");

    // The symbol is not known, but the value is.
    let found = value("[later, 1][1]");
    assert!(!found.is_undefined());
    assert_eq!(found.value(), &Value::from(1));

    // ACME makes an empty string, and reads the program again.
    let found = value("hex(later)");
    assert!(found.is_undefined());
    assert_eq!(found.value(), &Value::from(""));

    let found = value("word[later]");
    let last = found.diagnostics().last().expect("there is one");
    assert_eq!(
        last.message(),
        "The number between `[` and `]` is not known yet"
    );
}

#[test]
fn a_number_remembers_that_it_was_unknown() {
    let number = |text: &str| match value(text).into_value() {
        Value::Number(number) => number,
        other => panic!("{other:?} is not a number"),
    };
    assert!(number("later * 2").was_undefined());
    assert!(!number("later * 2").fits_byte());
    assert!(number("<later").fits_byte());
    assert!(number("later < 2").fits_byte());
    assert!(!number("-(<later)").fits_byte());
    assert!(!number("sin(<later)").fits_byte());
    assert_eq!(number("wide + later").size(), Some(2));
    assert_eq!(number("<wide").size(), None);
    assert_eq!(number("here - later").address_count(), 1);
    assert_eq!(number("later").to_integer(), 0);
}

#[test]
fn an_address_has_another_one_outside_pseudopc() {
    assert_eq!(value("&here").value().to_message(), b"3840 (0xf00)");
    assert_eq!(value("&*").value().to_message(), b"3840 (0xf00)");
    assert_eq!(value("(-) + 1").value(), &Value::from(0x1235));
}

#[test]
fn characters_have_the_bytes_of_the_file() {
    assert_eq!(value("\"é\"").value(), &Value::String(vec![0xc3, 0xa9]));
    let message = message("'é'");
    assert_eq!(message, "This character has more than one byte in the file");

    let mut latin = Symbols {
        char_set: Some(CharSet::Latin1),
        ..Symbols::default()
    };
    let found = values("\"é\", 'é'").expect("the parser allows both");
    let value = evaluate(&found[0], &mut latin);
    assert_eq!(value.value(), &Value::String(vec![0xe9]));
    let value = evaluate(&found[1], &mut latin);
    assert_eq!(value.value(), &Value::from(0xe9));
    assert!(value.diagnostics().is_empty());
}

#[test]
fn a_value_becomes_a_whole_number() {
    let whole = |value: Value| {
        value
            .to_whole(&Encoding::Petscii)
            .map(|one| one.to_integer())
    };
    assert_eq!(whole(Value::from(-1.9)), Ok(-1));
    assert_eq!(whole(Value::from("a")), Ok(0x41));
    assert_eq!(
        whole(Value::from("ab")).map_err(|error| error.to_string()),
        Err("Only a string of one character can be a number".to_owned())
    );
    assert_eq!(
        whole(Value::List(Vec::new())).map_err(|error| error.to_string()),
        Err("A list cannot be a number".to_owned())
    );
}

#[test]
fn a_symbol_can_change_only_to_the_same_value() {
    assert!(!Value::from(1).differs(&Value::from(1.0)));
    assert!(!Value::from(1.0).differs(&Value::from(1)));
    assert!(!Value::from(1).differs(&Value::UNDEFINED));
    assert!(Value::from(1).differs(&Value::from("1")));
    let list = |last: i32| Value::List(vec![1.into(), last.into()]);
    assert!(!list(2).differs(&list(2)));
    assert!(list(2).differs(&list(3)));
}

#[test]
fn a_table_gives_a_number_for_each_byte() {
    let mut table = Box::new([0; 256]);
    table[usize::from(b'a')] = 0x99;
    let written = Layout::text(0).write(&"ab".into(), &Encoding::Table(table));
    assert_eq!(written.bytes(), [0x99, 0]);
}

#[test]
fn what_does_not_fit_says_so() {
    let written = Layout::little_endian(1).write(&256.into(), &Encoding::Raw);
    assert_eq!(written.bytes(), [0]);
    let problem = written.problems()[0].to_string();
    assert_eq!(problem, "The number does not fit in 8 bits");
    let written = Layout::little_endian(2).write(&"ab".into(), &Encoding::Raw);
    let problem = written.problems()[0].to_string();
    assert_eq!(problem, "Only a string of one character can be here");
}

#[test]
fn a_symbol_in_a_name_must_be_replaced_first() {
    let found = value("table?five");
    assert!(found.is_undefined());
    assert_eq!(found.diagnostics()[0].kind(), DiagnosticKind::Unsupported);
}

#[test]
fn a_very_long_sum_has_a_value() {
    let text = format!("0{}", " + 1".repeat(5_000));
    assert_eq!(value(&text).value(), &Value::from(5_000));
}

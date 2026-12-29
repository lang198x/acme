//! Checks ACME programs, and prints what is wrong in each.
//!
//! ```text
//! cargo run --example check -- program.a more.a
//! ```

use std::process::ExitCode;

use lang198x_acme::syntax::{CharSet, DiagnosticKind, decode};
use lang198x_acme::{Profile, parse};

fn main() -> ExitCode {
    let mut all_valid = true;
    for path in std::env::args().skip(1) {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("{path}: {error}");
                all_valid = false;
                continue;
            }
        };
        // Older programs have one byte for each character.
        let text = String::from_utf8(bytes)
            .or_else(|error| decode(error.as_bytes(), CharSet::Latin1).map(|one| one.into_text()));
        let Ok(text) = text else {
            eprintln!("{path}: not text");
            all_valid = false;
            continue;
        };
        match parse(&text, Profile::ACME_0_97) {
            Ok(found) => {
                assert_eq!(found.tree().text(), text, "the tree holds the whole text");
                for one in found.diagnostics() {
                    let before = &text[..one.range().start().to_usize()];
                    let line = before.matches('\n').count() + 1;
                    println!("{path}:{line}: {:?}: {}", one.kind(), one.message());
                    all_valid &= one.kind() != DiagnosticKind::Invalid;
                }
            }
            Err(error) => {
                eprintln!("{path}: {error}");
                all_valid = false;
            }
        }
    }
    if all_valid {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

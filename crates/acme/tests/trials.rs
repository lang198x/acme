//! Compares the parser with what ACME 0.97 says about short programs.
//!
//! `trials.txt` has the programs and ACME's answers, and `scripts/acme-trials.py` asks it
//! again.

use lang198x_acme::syntax::DiagnosticKind;
use lang198x_acme::{Profile, parse};

#[test]
fn acme_agrees() {
    let mut wrong = Vec::new();
    for line in include_str!("trials.txt").lines() {
        let (answer, rest) = line.split_once('\t').expect("an answer and a program");
        let program = rest.split('\t').next().unwrap_or(rest).replace(" / ", "\n") + "\n";
        let found = parse(&program, Profile::ACME_0_97).expect("a tree");
        assert_eq!(found.tree().text(), program);
        let is_invalid = found
            .diagnostics()
            .iter()
            .any(|one| one.kind() == DiagnosticKind::Invalid);
        let should_be = match answer {
            "accepted" | "later" => false,
            "refused" | "strict" => true,
            _ => panic!("{line}"),
        };
        if is_invalid != should_be {
            wrong.push(format!("{line} {:?}", found.diagnostics()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

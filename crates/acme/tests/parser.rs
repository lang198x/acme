//! What the parser makes of short programs.

use lang198x_acme::ast::{Expr, Item, SourceFile, View};
use lang198x_acme::syntax::{DiagnosticKind, SyntaxKind};
use lang198x_acme::{Cpu, Mode, Profile, functions, kinds, parse, pseudo_ops};
use proptest::prelude::*;

type Problems = Vec<(DiagnosticKind, String)>;

fn found_with(source: &str, profile: Profile) -> (SourceFile, Problems) {
    let result = parse(source, profile).expect("a tree");
    assert_eq!(result.tree().text(), source);
    let problems = result.diagnostics().iter();
    let problems = problems.map(|one| (one.kind(), one.message().to_owned()));
    let file = SourceFile::cast(result.tree().root()).expect("a program");
    (file, problems.collect())
}

fn problems(source: &str) -> Problems {
    found_with(source, Profile::ACME_0_97).1
}

/// The parts of every statement outside blocks, in a program that is right.
fn items(source: &str) -> Vec<Item> {
    let (file, problems) = found_with(source, Profile::ACME_0_97);
    assert_eq!(problems, [], "{source}");
    file.statements()
        .flat_map(|one| one.items().collect::<Vec<_>>())
        .collect()
}

fn item(source: &str) -> Item {
    let mut items = items(source);
    assert_eq!(items.len(), 1, "{source}");
    items.remove(0)
}

fn text(view: Option<impl View>) -> String {
    view.map_or("none".to_owned(), |one| one.syntax().text().to_owned())
}

/// A value with brackets round every part.
fn grouped(value: &Expr) -> String {
    let show = |value: Option<Expr>| value.map_or("?".to_owned(), |value| grouped(&value));
    let sign = |token: Option<_>| -> String {
        let token: lang198x_acme::syntax::SyntaxToken = token.expect("an operator");
        token.text().to_owned()
    };
    match value {
        Expr::Binary(one) => format!(
            "({} {} {})",
            show(one.left()),
            sign(one.operator()),
            show(one.right())
        ),
        Expr::Unary(one) => format!("({} {})", sign(one.operator()), show(one.value())),
        Expr::Paren(one) => show(one.value()),
        Expr::Index(one) => format!("{}[{}]", show(one.base()), show(one.index())),
        Expr::Call(one) => format!("{}<{}>", sign(one.function()), show(one.argument())),
        Expr::List(one) => {
            let items: Vec<_> = one.items().map(|one| grouped(&one)).collect();
            format!("[{}]", items.join(" "))
        }
        other => other.syntax().text().to_owned(),
    }
}

fn value(source: &str) -> String {
    let Item::Assignment(one) = item(&format!("x = {source}\n")) else {
        panic!("{source}")
    };
    grouped(&one.value().expect("a value"))
}

#[test]
fn operators_group_as_in_acme() {
    for (source, expected) in [
        ("1 + 2 * 3", "(1 + (2 * 3))"),
        ("10 - 2 - 3", "((10 - 2) - 3)"),
        ("2 ^ 3 ^ 2", "(2 ^ (3 ^ 2))"),
        ("-2 ^ 2", "(- (2 ^ 2))"),
        ("<$1234 + 1", "(< ($1234 + 1))"),
        (">a << 4", "(> (a << 4))"),
        ("1 | 2 XOR 3 & 4", "(1 | (2 XOR (3 & 4)))"),
        ("a = b + 1", "(a = (b + 1))"),
        ("a = b != c < d", "(a = (b != (c < d)))"),
        ("a = 1 = 2", "((a = 1) = 2)"),
        ("NOT a & b", "((NOT a) & b)"),
        ("16 >>> 1 LSL 2", "((16 >>> 1) LSL 2)"),
        ("l[1][0] + 1", "(l[1][0] + 1)"),
        ("-l[0]", "(- l[0])"),
        ("sin(x) * [1, 2][0]", "(sin<x> * [1 2][0])"),
        ("len([])", "len<[]>"),
        ("(1 + 2) * 3", "((1 + 2) * 3)"),
        ("5 %101", "(5 % 101)"),
        ("5 & &17", "(5 & &17)"),
        ("* - 2", "(* - 2)"),
        ("---5", "(--- 5)"),
        ("3 - -2", "(3 - (- 2))"),
    ] {
        assert_eq!(value(source), expected, "{source}");
    }
}

#[test]
fn each_operand_has_its_mode() {
    use Mode::{
        Absolute, AbsoluteX, AbsoluteY, AbsoluteZ, Immediate, Implied, Indirect, IndirectX,
        IndirectY, IndirectZ, Long, LongY, LongZ, Stack, StackIndirectY,
    };
    for (cpu, source, mode) in [
        (Cpu::Mos6502, "asl", Implied),
        (Cpu::Mos6502, "lda #1", Immediate),
        (Cpu::Mos6502, "lda 1", Absolute),
        (Cpu::Mos6502, "lda (1)+1", Absolute),
        (Cpu::Mos6502, "lda 1,X", AbsoluteX),
        (Cpu::Mos6502, "ldx 1 , y", AbsoluteY),
        (Cpu::Mega65, "lda ($12),z", IndirectZ),
        (Cpu::Mega65, "lda [$12],z", LongZ),
        (Cpu::Csg4502, "ldz $1234,x", AbsoluteX),
        (Cpu::W65816, "lda 1,s", Stack),
        (Cpu::W65816, "lda (1,sp),y", StackIndirectY),
        (Cpu::W65816, "lda [1]", Long),
        (Cpu::W65816, "lda [1],y", LongY),
        (Cpu::Mos6502, "jmp (1)", Indirect),
        (Cpu::Mos6502, "lda (1,x)", IndirectX),
        (Cpu::Mos6502, "lda (1),y", IndirectY),
        (Cpu::Mos6502, "lda ((1)),y", IndirectY),
    ] {
        let (file, problems) = found_with(source, Profile::ACME_0_97.with_cpu(cpu));
        assert_eq!(problems, [], "{source}");
        let statement = file.statements().next().expect("a statement");
        let Some(Item::Instruction(one)) = statement.items().next() else {
            panic!("{source}")
        };
        assert_eq!(one.mode(), Some(mode), "{source}");
    }
    // No processor has this one, but it can be written.
    let (file, problems) = found_with("lda 1,z", Profile::ACME_0_97);
    assert_eq!(problems[0].1, "`lda` cannot take this operand");
    let Some(Item::Instruction(one)) = file.statements().next().unwrap().items().next() else {
        panic!()
    };
    assert_eq!(one.mode(), Some(AbsoluteZ));
}

#[test]
fn instructions_have_names_sizes_and_operands() {
    let Item::Instruction(one) = item("lda+2 $12,x ; c\n") else {
        panic!()
    };
    assert_eq!(one.mnemonic().unwrap().text(), "lda");
    assert_eq!(one.size(), Some(2));
    assert_eq!(text(one.operands().next().unwrap().value()), "$12");

    let all = items("!cpu r65c02 : bbr0 $12, *\n");
    let [Item::PseudoOp(cpu), Item::Instruction(one)] = &all[..] else {
        panic!()
    };
    assert_eq!(cpu.cpu(), Some(Cpu::R65C02));
    assert_eq!(one.operands().count(), 2);
    assert_eq!(one.mode(), None);

    let (file, _) = found_with("lda (1,y)", Profile::ACME_0_97);
    let Some(Item::Instruction(one)) = file.statements().next().unwrap().items().next() else {
        panic!()
    };
    assert_eq!(one.mode(), None);
}

#[test]
fn labels_and_symbols() {
    let all = items("loop+2 nop\n-- dex : .a = 5 : v+1 = $12 : a?i\n");
    let [
        Item::Label(name),
        Item::Instruction(_),
        Item::Label(dashes),
        Item::Instruction(_),
        Item::Assignment(local),
        Item::Assignment(sized),
        Item::Label(spliced),
    ] = &all[..]
    else {
        panic!("{all:?}")
    };
    assert_eq!(name.name().unwrap().text(), "loop");
    assert_eq!(name.size(), Some(2));
    assert_eq!(dashes.name().unwrap().text(), "--");
    assert_eq!(text(local.target()), ".a");
    assert_eq!(local.size(), None);
    assert_eq!(sized.size(), Some(1));
    assert_eq!(text(sized.value()), "$12");
    assert!(spliced.name().is_none());
}

#[test]
fn macros_have_parameters_and_arguments() {
    let all = items("!macro m a, ~.b { !byte a }\n+m 1 + 2, ~ c\n");
    let [Item::MacroDefinition(one), Item::MacroCall(call)] = &all[..] else {
        panic!()
    };
    assert_eq!(text(one.name()), "m");
    let parameters: Vec<_> = one.parameters().map(|one| one.text().to_owned()).collect();
    assert_eq!(parameters, ["a", "~.b"]);
    assert_eq!(one.block().unwrap().statements().count(), 1);
    assert_eq!(text(call.name()), "m");
    let arguments: Vec<_> = call.arguments().collect();
    assert_eq!(arguments.len(), 2);
    let reference = lang198x_acme::ast::Reference::cast(arguments[1].clone());
    assert_eq!(text(reference.and_then(|one| one.name())), "c");
}

#[test]
fn conditions_have_branches() {
    let Item::If(one) = item("!if a { nop } else ifdef b { rts } else { brk }\n") else {
        panic!()
    };
    let branches: Vec<_> = one
        .branches()
        .map(|one| (text(one.condition()), text(one.block())))
        .collect();
    let expected = [("a", "{ nop }"), ("b", "{ rts }"), ("none", "{ brk }")];
    assert_eq!(
        branches,
        expected.map(|(a, b)| (a.to_owned(), b.to_owned()))
    );

    // Without a block, the rest of the statement is not part of it.
    let all = items("!ifndef a nop\n");
    assert!(
        matches!(&all[..], [Item::If(one), Item::Instruction(_)] if one.branches().next().unwrap().block().is_none())
    );
}

#[test]
fn loops_have_counters_and_conditions() {
    let Item::For(one) = item("!for i, 1, 3 { nop }") else {
        panic!()
    };
    assert_eq!(text(one.counter()), "i");
    assert_eq!(one.values().count(), 2);
    assert!(one.block().is_some());
    let Item::Do(one) = item("!do while a { nop } until b") else {
        panic!()
    };
    let conditions: Vec<_> = one
        .conditions()
        .map(|one| (one.keyword().unwrap().text().to_owned(), text(one.value())))
        .collect();
    assert_eq!(conditions[0], ("while".to_owned(), "a".to_owned()));
    assert_eq!(conditions[1], ("until".to_owned(), "b".to_owned()));
    assert!(one.block().is_some());
    let Item::While(one) = item("!while a < 3 { nop }") else {
        panic!()
    };
    assert_eq!(text(one.condition()), "a < 3");
    assert!(one.block().is_some());
}

#[test]
fn pseudo_opcodes_have_values_and_blocks() {
    let Item::PseudoOp(one) = item("!xor $ff { !byte 1 }") else {
        panic!()
    };
    assert_eq!(one.name().unwrap().text(), "!xor");
    assert_eq!(one.values().count(), 1);
    assert_eq!(one.cpu(), None);
    assert_eq!(one.block().unwrap().statements().count(), 1);
    let Item::PseudoOp(one) = item("!set a = 5") else {
        panic!()
    };
    assert_eq!(text(one.assignment().unwrap().value()), "5");
    let Item::SetPc(one) = item("*= $c000, overlay") else {
        panic!()
    };
    assert_eq!(text(one.value()), "$c000");
}

#[test]
fn the_processor_decides_what_is_an_instruction() {
    use DiagnosticKind::{Invalid, Unknown};
    // On a 6502 this is a label.
    assert!(matches!(item("phx"), Item::Label(_)));
    let first = |source: &str| problems(source).into_iter().next().map(|(kind, _)| kind);
    assert_eq!(first("bra there"), Some(Invalid));
    assert_eq!(first("!cpu 65c02 : bra *"), None);
    assert_eq!(first("!cpu 65c02 { bra * } : bra *"), Some(Invalid));
    // The other file can have a `!cpu`.
    assert_eq!(first("!src \"x\" : bra *"), Some(Unknown));
    assert_eq!(first("!src \"x\" : inc"), Some(Unknown));
    assert_eq!(first("!src \"x\" : !cpu 6502 : bra *"), Some(Invalid));
    // A macro runs with the processor of the place that uses it.
    assert_eq!(first("!macro m { bra * }"), Some(Unknown));
    assert_eq!(first("!macro m { nop } : +m : bra *"), Some(Invalid));
    assert_eq!(first("!macro m { !cpu 65c02 } : +m : bra *"), Some(Unknown));
    // A branch may not run.
    assert_eq!(first("!if a { !cpu 65c02 } : bra *"), Some(Unknown));
    assert_eq!(first("!if a { nop } : bra *"), Some(Invalid));
    assert_eq!(first("!cpu 65?a : bra *"), Some(Unknown));
    assert_eq!(first("!al"), Some(Invalid));
    assert_eq!(first("!cpu m65 : nop"), Some(Invalid));
}

#[test]
fn what_a_splice_decides_is_unknown() {
    for source in [
        "ld?r #1",
        "!b?t 1",
        "!byte 1 ?op 2",
        "!byte 1 a?b 2",
        "lda 1,?r",
        "!to \"x\", ?f",
        "nop ?x",
        "!hex ?h",
        "?b nop",
        "!byte 1 é?b",
    ] {
        let found = problems(source);
        assert_eq!(found.len(), 1, "{source} {found:?}");
        assert_eq!(found[0].0, DiagnosticKind::Unknown, "{source}");
    }
    assert_eq!(problems("a?b = 1 : lda #$1?(b)0 : ?(b)c = 2 : !cpu ?p"), []);
    // One byte or two, depending on how the file is saved.
    assert_eq!(problems("!byte 'é'")[0].0, DiagnosticKind::Unknown);
}

#[test]
fn a_mistake_does_not_hide_what_follows() {
    let source = "!foo { nop\n rts } nop \"}\" 'x\n lda #\n dex\n";
    let (file, problems) = found_with(source, Profile::ACME_0_97);
    assert_eq!(problems.len(), 2, "{problems:?}");
    let last = file.statements().last().unwrap();
    assert_eq!(last.syntax().text(), "dex");
    // The block after an unknown name has its statements.
    let blocks = file
        .syntax()
        .descendants()
        .filter(|one| one.kind() == kinds::BLOCK)
        .count();
    assert_eq!(blocks, 1);
}

#[test]
fn some_text_is_only_kept() {
    let has = |source: &str, kind: SyntaxKind| {
        let found = parse(source, Profile::ACME_0_97).unwrap();
        assert_eq!(found.tree().text(), source);
        assert_eq!(found.diagnostics(), [], "{source}");
        let mut all = found.tree().root().descendants();
        all.any(|one| one.kind() == kind)
    };
    assert!(has("\u{feff} nop", kinds::BYTE_ORDER_MARK));
    assert!(has("#!/usr/bin/acme\n nop", SyntaxKind::COMMENT));
    assert!(has("!eof\n } ( \"", SyntaxKind::VERBATIM));
    assert!(has(" nop\r\n nop\r nop\n", SyntaxKind::NEWLINE));
}

#[test]
fn deep_nesting_is_unsupported() {
    for source in [
        "x = ".to_owned() + &"(".repeat(5000),
        "x = ".to_owned() + &"-!".repeat(5000),
        "x = ".to_owned() + &"1^".repeat(5000) + "1",
        "!if 1 {".repeat(5000),
        "!zone {".repeat(5000) + "; }\n \"}\"" + &"}".repeat(5000),
    ] {
        let found = problems(&source);
        let is_deep = |kind| kind == DiagnosticKind::Unsupported;
        assert!(found.iter().any(|one| is_deep(one.0)), "{}", &source[..20]);
    }
    assert_eq!(problems(&("x = 1".to_owned() + &"+1".repeat(5000))), []);
}

#[test]
fn names_can_be_listed() {
    assert_eq!(kinds::name(kinds::BINARY), Some("BINARY"));
    assert_eq!(kinds::name(SyntaxKind::NEWLINE), Some("NEWLINE"));
    let beyond = SyntaxKind::language(SyntaxKind::FIRST_LANGUAGE + 5000).unwrap();
    assert_eq!(kinds::name(beyond), None);
    assert!(pseudo_ops().any(|one| one == "pet") && pseudo_ops().all(|one| one != "cbm"));
    assert!(functions().any(|one| one == "arctan"));
    let names: Vec<_> = pseudo_ops().collect();
    assert!(names.is_sorted());
    for cpu in Cpu::ALL {
        assert_eq!(Cpu::from_name(cpu.name()), Some(*cpu));
        assert!(cpu.instructions().any(|one| one == "lda"));
        assert!(cpu.instructions().is_sorted());
    }
    assert_eq!(Cpu::from_name("6510"), Some(Cpu::Nmos6502));
    assert_eq!(Profile::ACME_0_97.cpu(), Cpu::Mos6502);
}

proptest! {
    #[test]
    fn any_text_has_a_tree(source in any::<String>()) {
        problems(&source);
    }

    #[test]
    fn something_like_acme_has_a_tree(
        source in "(![a-z]{2}|!if|!ifdef|!for|!do|!while|!macro|!cpu|!eof|!set|!zone|!hex|!bin|!ct|!src|else|elif|until|in|65816|65c02|m65|lda|mvn|bbr0|jmp|nop|a|_b|sin|NOT|MOD|1|2[.]|[$%&]1|\"|'|<|>|=|[-+*/^|.,;:#?@~!\\\\ \r\né(){}]|\\[|\\]){0,40}"
    ) {
        problems(&source);
    }
}

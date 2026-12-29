//! Runs whole programs, and compares the results with ACME's.

mod host;

use std::collections::{BTreeSet, HashMap};

use host::{Assembler, Files};
use lang198x_acme::run::{
    Event, File, FileRequest, Format, Host, Instruction, Message, Program, Runner, Severity,
};
use lang198x_acme::syntax::TextRange;
use lang198x_acme::{Cpu, Mode, Profile, Value};

fn assembler() -> Assembler {
    let table: Vec<u8> = (0..=255).rev().collect();
    Assembler::new(Files::Given(HashMap::from([
        ("bin", b"abcd".to_vec()),
        ("inc.a", b" nop\n".to_vec()),
        ("tab", table),
        ("set.a", b"q = 7\n.r = 8\nin !by q\n".to_vec()),
        ("eof.a", b" nop\n!eof\n junk junk\n".to_vec()),
        ("sub/one.a", b"!src \"two.a\"\n".to_vec()),
        ("sub/two.a", b"!by 2\n".to_vec()),
        ("open.a", b"!if 1 {\n nop\n".to_vec()),
    ])))
}

fn run(source: &str) -> Program {
    Runner::new(Profile::ACME_0_97).run("p.a", source.as_bytes(), &mut assembler())
}

fn texts(program: &Program) -> Vec<&str> {
    program.messages().iter().map(Message::text).collect()
}

fn text_at(source: &str, range: TextRange) -> &str {
    &source[range.start().to_usize()..range.end().to_usize()]
}

/// Returns the lines of a file with a message of one of these kinds.
fn lines(program: &Program, source: &str, kinds: &[Severity]) -> BTreeSet<usize> {
    program
        .messages()
        .iter()
        .filter(|one| kinds.contains(&one.severity()))
        .filter_map(Message::location)
        .map(|one| {
            let start = one.range().start().to_usize();
            let text = if one.file() == "p.a" { source } else { "" };
            text.get(..start).unwrap_or_default().matches('\n').count() + 1
        })
        .collect()
}

#[test]
fn programs_do_what_acme_does() {
    let mut recorded = include_str!("runs.txt")
        .lines()
        .filter(|line| !line.starts_with('#'));
    let mut wrong = Vec::new();
    let mut count = 0;
    while let (Some(line), Some(answer)) = (recorded.next(), recorded.next()) {
        count += 1;
        let source = line.replace(" / ", "\n") + "\n";
        let program = run(&source);
        let mut words = answer.split(' ').skip(1);
        let mut word = || words.next().unwrap_or_default();
        let numbers = |text: &str| -> BTreeSet<usize> {
            text.split(',').filter_map(|one| one.parse().ok()).collect()
        };
        let (first, second, third) = (word(), word(), word());
        let mine = if program.is_accepted() {
            let (address, bytes) = program.bytes();
            let bytes: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            if bytes.is_empty() {
                ("0000".to_owned(), "-".to_owned())
            } else {
                (format!("{:04x}", address & 0xffff), bytes)
            }
        } else {
            ("refused".to_owned(), String::new())
        };
        let is_right = if first == "refused" {
            // A block with no end is reported where it starts, not at the end of the file.
            let errors = lines(
                &program,
                &source,
                &[Severity::Invalid, Severity::Unsupported],
            );
            mine.0 == first
                && (texts(&program).contains(&"This `{` has no `}`")
                    || numbers(second).is_subset(&errors))
        } else {
            (mine.0.as_str(), mine.1.as_str()) == (first, second)
                && numbers(third) == lines(&program, &source, &[Severity::Warning])
        };
        if !is_right {
            wrong.push(format!(
                "{line}\n  {answer}\n  {mine:?} {:?}",
                texts(&program)
            ));
        }
    }
    assert!(count > 500, "{count} programs");
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn every_opcode_of_the_table_is_used() {
    // Each form in the opcode list must be one that the runner asks for.
    let operand = |mode: &str| match mode {
        "Immediate" => "#1",
        "Absolute" => "1",
        "AbsoluteX" => "1,x",
        "AbsoluteY" => "1,y",
        "AbsoluteZ" => "1,z",
        "Stack" => "1,s",
        "Indirect" => "(1)",
        "IndirectX" => "(1,x)",
        "IndirectY" => "(1),y",
        "IndirectZ" => "(1),z",
        "StackIndirectY" => "(1,s),y",
        "Long" => "[1]",
        "LongY" => "[1],y",
        "LongZ" => "[1],z",
        _ => "",
    };
    let mut assembler = assembler();
    for line in include_str!("opcodes.txt").lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let [name, mode, size, code, cpus] = words[..] else {
            continue;
        };
        if line.starts_with('#') {
            continue;
        }
        for cpu in cpus.split(',') {
            let source = match (mode, size) {
                ("-" | "Implied", "0") => format!("{name}\n"),
                ("-", "1") if name.starts_with('b') => format!("{name} *\n"),
                ("-", "1") => format!("{name} 1\n"),
                ("-", _) if name.starts_with("mv") => format!("{name} 1,2\n"),
                ("-", _) if name.starts_with("bb") => format!("{name} 1,*\n"),
                ("-", _) => format!("{name} *\n"),
                _ => format!("{name}+{size} {}\n", operand(mode)),
            };
            let source = format!("!cpu {cpu}\n*=$1000\n {source}");
            let runner = Runner::new(Profile::ACME_0_97);
            let program = runner.run("p.a", source.as_bytes(), &mut assembler);
            let bytes: String = program
                .bytes()
                .1
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert!(bytes.starts_with(code), "{source}{:?}", texts(&program));
            assert_eq!(
                bytes.len(),
                code.len() + 2 * size.parse::<usize>().unwrap_or(9)
            );
        }
    }
}

#[test]
fn a_message_says_where_it_is() {
    let source = "*=$1000\n!macro m .a {\n !by .a\n}\n+m 300\n";
    let program = run(source);
    let [message] = program.messages() else {
        panic!("{:?}", program.messages());
    };
    assert_eq!(message.severity(), Severity::Invalid);
    let location = message.location().expect("a place");
    assert_eq!(text_at(source, location.range()), ".a");
    let call = location.called_from().expect("a macro");
    assert_eq!(text_at(source, call.range()), "+m 300");
    assert_eq!((call.file(), call.called_from()), ("p.a", None));
}

#[test]
fn a_message_about_replaced_text_is_at_the_question_mark() {
    let source = "*=$1000\nn = 3\n!by ?(n)00\n!by 9, 300\n";
    let program = run(source);
    let found: Vec<&str> = program
        .messages()
        .iter()
        .filter_map(Message::location)
        .map(|one| text_at(source, one.range()))
        .collect();
    assert_eq!(found, ["?(n)00", "300"], "{:?}", texts(&program));
}

#[test]
fn chunks_say_what_wrote_them() {
    let source = "*=$1000\n!pseudopc $2000 {\n nop\n !by 1, 2\n}\n";
    let program = run(source);
    let chunks: Vec<_> = program
        .chunks()
        .iter()
        .map(|one| {
            let text = text_at(source, one.location().range());
            (one.address(), one.program_counter(), one.bytes(), text)
        })
        .collect();
    let expected: [(u32, i32, &[u8], &str); 3] = [
        (0x1000, 0x2000, &[0xea], "nop"),
        (0x1001, 0x2001, &[1], "1"),
        (0x1002, 0x2002, &[2], "2"),
    ];
    assert_eq!(chunks, expected);
    assert_eq!(program.range(), 0x1000..0x1003);
}

#[test]
fn a_program_can_choose_its_files() {
    let program =
        run("*=$1000\n!to \"game\", plain\n!sl \"names\"\n!initmem $ff\nnop\n!skip 2\nnop\n");
    let file = program.output_file().expect("a file");
    assert_eq!((file.name(), file.format()), ("game", Format::Plain));
    assert_eq!(program.symbol_list(), Some("names"));
    assert_eq!(program.empty_byte(), 0xff);
    assert_eq!(program.bytes().1, [0xea, 0xff, 0xff, 0xea]);
    let format = |word| {
        let source = format!("!to \"x\"{word}\n");
        run(&source)
            .output_file()
            .map(lang198x_acme::run::OutputFile::format)
    };
    assert_eq!(format(", apple"), Some(Format::Apple));
    assert_eq!(format(", cbm"), Some(Format::Cbm));
    assert_eq!(format(""), Some(Format::Cbm));
}

#[test]
fn symbols_have_their_last_values() {
    let program =
        run("*=$1000\nfoo nop\n!set bar = 1\n!set bar = \"x\"\n.no = 1\n@no = 2\njmp foo\n");
    let symbols: Vec<_> = program
        .symbols()
        .iter()
        .map(|one| (one.name(), one.is_used()))
        .collect();
    assert_eq!(symbols, [("bar", false), ("foo", true)]);
    assert_eq!(program.symbols()[0].value(), &Value::from("x"));
}

#[test]
fn symbols_can_come_from_outside() {
    let source = b"*=$1000\n!ifdef DEBUG { !by DEBUG }\n!by speed\n";
    let program = Runner::new(Profile::ACME_0_97)
        .with_symbol("DEBUG", 7)
        .with_symbol("speed", 2.9)
        .run("p.a", source, &mut assembler());
    assert_eq!(program.bytes().1, [7, 2], "{:?}", texts(&program));
}

#[test]
fn older_text_keeps_its_bytes() {
    let mut source =
        b"*=$1000\nn\xe9 = 1\ns = \"\xe9\"\n!raw s, \"\xff\" ; \xa9\n!by n?s\n".to_vec();
    let program = Runner::new(Profile::ACME_0_97).run("p.a", &source, &mut assembler());
    assert_eq!(program.bytes().1, [0xe9, 0xff, 1], "{:?}", texts(&program));
    source.extend(b"!warn s\n");
    let program = Runner::new(Profile::ACME_0_97).run("p.a", &source, &mut assembler());
    assert_eq!(texts(&program), ["é"]);
}

#[test]
fn a_loop_without_an_end_stops() {
    for source in [
        "!while 1 { }\n",
        "*=0\n!do { !by 1 }\n",
        "!set a = [1]\n!while 1 { !set a = [a, a] }\n",
        "!set a = \"x\"\n!while 1 { !set a = a + a }\n",
        "!for i, 1, $7fffffff { }\n",
        "!set a = 1\n!while 1 {\n!set a = a + 1\nx?a = 1\n}\n",
    ] {
        let program = Runner::new(Profile::ACME_0_97).with_max_steps(100_000).run(
            "p.a",
            source.as_bytes(),
            &mut assembler(),
        );
        assert!(!program.is_accepted(), "{source}");
        let last = program.messages().last().expect("a reason");
        assert_eq!(last.severity(), Severity::Unsupported, "{source}");
    }
}

#[test]
fn deep_nesting_stops() {
    let macros = "!macro m .n {\n+m .n + 1\n}\n+m 1\n";
    assert_eq!(
        texts(&run(macros)),
        ["Only 64 macros can be inside each other. Does this one use itself?"]
    );
    let blocks = format!(
        "!macro m .n {{\n{}+m .n + 1\n{}}}\n+m 1\n",
        "!if 1 {\n".repeat(50),
        "}\n".repeat(50)
    );
    let program = run(&blocks);
    assert_eq!(
        texts(&program),
        ["Blocks, macros and files can nest only 250 deep here"]
    );
}

#[test]
fn files_cannot_include_themselves() {
    struct Loop;
    impl Host for Loop {
        fn opcode(&mut self, _: &Instruction<'_>) -> Option<Vec<u8>> {
            None
        }
        fn read(&mut self, request: &FileRequest<'_>) -> Option<File> {
            assert_eq!((request.name(), request.is_library()), ("a", true));
            assert!(["p.a", "lib/a"].contains(&request.from()));
            Some(File::new("lib/a", "!src <a>\n"))
        }
    }
    let program = Runner::new(Profile::ACME_0_97).run("p.a", b"!src <a>\n", &mut Loop);
    assert_eq!(texts(&program), ["Only 64 files can be inside each other"]);
    let program = Runner::new(Profile::ACME_0_97).run("p.a", b"*=0\nnop\n", &mut Loop);
    assert_eq!(program.messages()[0].severity(), Severity::Unsupported);
}

#[test]
fn a_host_learns_the_form_of_an_instruction() {
    struct Forms(Vec<(String, Cpu, Option<Mode>, usize)>);
    impl Host for Forms {
        fn opcode(&mut self, one: &Instruction<'_>) -> Option<Vec<u8>> {
            let form = (
                one.name().to_owned(),
                one.cpu(),
                one.mode(),
                one.operand_size(),
            );
            self.0.push(form);
            Some(vec![0])
        }
        fn read(&mut self, _: &FileRequest<'_>) -> Option<File> {
            None
        }
    }
    let mut forms = Forms(Vec::new());
    let source = b"*=0\n!cpu 65816 { LDA ($12),y }\nbne *\n";
    let program =
        Runner::new(Profile::ACME_0_97.with_cpu(Cpu::Nmos6502)).run("p.a", source, &mut forms);
    assert_eq!(program.bytes().1, [0, 0x12, 0, 0xfe]);
    let last = &forms.0[forms.0.len() - 2..];
    assert_eq!(
        last[0],
        ("lda".to_owned(), Cpu::W65816, Some(Mode::IndirectY), 1)
    );
    assert_eq!(last[1], ("bne".to_owned(), Cpu::Nmos6502, None, 1));
}

/// Returns one line of text for each event of a program.
fn events(source: &str) -> Vec<String> {
    let program = run(source);
    assert!(program.is_accepted(), "{:?}", program.messages());
    program
        .events()
        .map(|event| match event {
            Event::Write(one) => {
                let form = one.instruction().map_or_else(String::new, |form| {
                    format!(" {} {:?}", form.name(), form.mode())
                });
                let (at, pc) = (one.address(), one.program_counter());
                format!("{at:x} {pc:x} write {:x?}{form}", one.bytes())
            }
            Event::Skip(one) => {
                let (at, pc) = (one.address(), one.program_counter());
                format!("{at:x} {pc:x} skip {}", one.size())
            }
            Event::Define(one) => {
                let zone = one.zone().map_or_else(String::new, |zone| {
                    format!(" in {} {:?}", zone.number(), zone.title())
                });
                format!(
                    "{} = {:?} at {:x?}{zone}",
                    one.name(),
                    one.value(),
                    one.address()
                )
            }
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn events_are_in_the_order_of_the_program() {
    let source = "*=$1000\nsize = 2\n!set n = 1\n!set n = 2\nsize = 2\n!for i, 1, 2 { }\n\
        - lda end\nbne -\n!skip size\n!pseudopc $2000 {\nthere !by 1\n!skip 1\n}\nend\n";
    let found = events(source);
    let names: Vec<&str> = found
        .iter()
        .filter_map(|one| one.split_once(" = ").map(|(name, _)| name))
        .collect();
    assert_eq!(names, ["size", "there", "end"]);
    let others: Vec<&str> = found
        .iter()
        .map(String::as_str)
        .filter(|one| !one.contains(" = "))
        .collect();
    assert_eq!(
        others,
        [
            "1000 1000 write [ad, 9, 10] lda Some(Absolute)",
            "1003 1003 write [d0, fb] bne None",
            "1005 1005 skip 2",
            "1007 2000 write [1]",
            "1008 2001 skip 1",
        ]
    );
    assert!(
        found
            .iter()
            .any(|one| one.starts_with("there") && one.contains("at Some(1007)"))
    );
    assert!(
        found
            .iter()
            .any(|one| one.starts_with("end") && one.contains("at Some(1009)"))
    );
    assert!(
        found
            .iter()
            .any(|one| one.starts_with("size") && one.contains("at None"))
    );
}

#[test]
fn a_local_name_has_a_zone() {
    let source = "*=$1000\n.a nop\n!zone\n.a nop\n!zone one {\n.a nop\n}\n.b nop\n\
        !macro m { .a nop }\n+m\nmain nop\n@c nop\n";
    let program = run(source);
    let zones: Vec<(&str, u32, Option<&str>)> = program
        .events()
        .filter_map(|event| match event {
            Event::Define(one) => {
                let zone = one.zone()?;
                Some((one.name(), zone.number(), zone.title()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        zones,
        [
            (".a", 0, None),
            (".a", 1, None),
            (".a", 2, Some("one")),
            (".b", 1, None),
            (".a", 3, Some("m")),
            ("@c", 2, Some("main")),
        ]
    );
}

#[test]
fn a_place_in_a_macro_says_which_one() {
    let source = "*=$1000\n!macro in { nop }\n!macro out { +in }\n+out\n";
    let program = run(source);
    let [chunk] = program.chunks() else {
        panic!("{:?}", program.chunks());
    };
    let inner = chunk.location().macro_use().expect("a macro");
    let outer = inner.location().macro_use().expect("another macro");
    assert_eq!((inner.name(), outer.name()), ("in", "out"));
    assert_eq!(
        text_at(source, inner.definition().range()),
        "!macro in { nop }"
    );
    assert_eq!(text_at(source, outer.location().range()), "+out");
    assert_eq!(outer.location().macro_use(), None);
}

#[test]
fn a_host_learns_what_asks_for_a_file() {
    struct Asks(Vec<(String, bool, String)>, &'static str);
    impl Host for Asks {
        fn opcode(&mut self, _: &Instruction<'_>) -> Option<Vec<u8>> {
            None
        }
        fn read(&mut self, request: &FileRequest<'_>) -> Option<File> {
            let place = text_at(self.1, request.range()).to_owned();
            self.0
                .push((request.name().to_owned(), request.is_source(), place));
            Some(File::new(request.name(), "; nothing"))
        }
    }
    let source = "*=0\n!src \"a\"\n!bin \"a\"\n!ct \"b\"\n";
    let mut asks = Asks(Vec::new(), source);
    let _ = Runner::new(Profile::ACME_0_97).run("p.a", source.as_bytes(), &mut asks);
    let found: Vec<(&str, bool, &str)> = asks
        .0
        .iter()
        .map(|(name, is_source, place)| (name.as_str(), *is_source, place.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("a", true, "!src \"a\""),
            ("a", false, "!bin \"a\""),
            ("b", false, "!ct \"b\""),
        ]
    );
}

#[test]
fn a_refused_program_has_no_events() {
    assert_eq!(run("*=$1000\na nop\n!by 300\n").events().count(), 0);
}

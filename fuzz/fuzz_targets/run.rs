//! Runs any program, with files that hold the same text. It must neither panic nor go on for
//! ever.
#![no_main]

use lang198x_acme::Profile;
use lang198x_acme::run::{File, FileRequest, Host, Instruction, Runner};
use libfuzzer_sys::fuzz_target;

struct Assembler<'a>(&'a [u8]);

impl Host for Assembler<'_> {
    fn opcode(&mut self, instruction: &Instruction<'_>) -> Option<Vec<u8>> {
        (instruction.name() != "brk").then(|| vec![0xea])
    }

    fn read(&mut self, request: &FileRequest<'_>) -> Option<File> {
        // Half of the text is another program.
        let half = self.0.len() / 2;
        (request.name().len() < 9).then(|| File::new(request.name(), &self.0[half..]))
    }
}

fuzz_target!(|source: &[u8]| {
    let runner = Runner::new(Profile::ACME_0_97).with_max_steps(20_000);
    let program = runner.run("a", source, &mut Assembler(source));
    let (start, bytes) = program.bytes();
    assert_eq!(program.range(), start..start + bytes.len() as u32);
    for message in program.messages() {
        let _ = message.location().map(|one| one.range().len());
    }
});

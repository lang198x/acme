//! What a program needs to become bytes: ACME's opcodes, and files.

use std::collections::HashMap;

use lang198x_acme::run::{File, FileRequest, Host, Instruction};

/// Where files come from.
pub enum Files {
    /// The disk, from the current folder.
    #[allow(dead_code, reason = "each user of this module needs one of them")]
    Disk,
    /// Names and what they hold.
    #[allow(dead_code, reason = "each user of this module needs one of them")]
    Given(HashMap<&'static str, Vec<u8>>),
}

type Form<'a> = (&'a str, &'a str, String, String);

/// Uses the opcodes that `scripts/acme-opcodes.py` gets from ACME.
pub struct Assembler {
    files: Files,
    opcodes: HashMap<Form<'static>, Vec<u8>>,
}

impl Assembler {
    pub fn new(files: Files) -> Self {
        let mut opcodes = HashMap::new();
        for line in include_str!("../opcodes.txt").lines() {
            let mut words = line.split(' ').filter(|_| !line.starts_with('#'));
            let mut word = || words.next().unwrap_or_default();
            let (name, mode, size, code) = (word(), word(), word(), word());
            let code: Vec<u8> = (0..code.len() / 2)
                .filter_map(|at| u8::from_str_radix(&code[at * 2..at * 2 + 2], 16).ok())
                .collect();
            for cpu in word().split(',') {
                let form = (name, mode, size.to_owned(), cpu.to_owned());
                opcodes.insert(form, code.clone());
            }
        }
        Self { files, opcodes }
    }
}

impl Host for Assembler {
    fn opcode(&mut self, one: &Instruction<'_>) -> Option<Vec<u8>> {
        let mode = one
            .mode()
            .map_or_else(|| "-".to_owned(), |mode| format!("{mode:?}"));
        let size = one.operand_size().to_string();
        let form = (one.name(), mode.as_str(), size, one.cpu().name().to_owned());
        self.opcodes.get(&form).cloned()
    }

    fn read(&mut self, request: &FileRequest<'_>) -> Option<File> {
        if request.is_library() {
            return None;
        }
        match &self.files {
            Files::Given(files) => {
                let bytes = files.get(request.name())?;
                Some(File::new(request.name(), bytes.clone()))
            }
            Files::Disk => {
                let bytes = std::fs::read(request.name()).ok()?;
                Some(File::new(request.name(), bytes))
            }
        }
    }
}

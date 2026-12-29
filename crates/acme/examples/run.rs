//! Runs an ACME program, and prints its bytes, its symbols and what is wrong in it.
//!
//! ```text
//! cargo run --example run -- program.a
//! ```

#[path = "../tests/host/mod.rs"]
mod host;

use std::process::ExitCode;

use lang198x_acme::Profile;
use lang198x_acme::run::Runner;

fn main() -> ExitCode {
    let mut is_accepted = true;
    for path in std::env::args().skip(1) {
        let source = match std::fs::read(&path) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("{path}: {error}");
                is_accepted = false;
                continue;
            }
        };
        let mut assembler = host::Assembler::new(host::Files::Disk);
        let program = Runner::new(Profile::ACME_0_97).run(&path, &source, &mut assembler);
        is_accepted &= program.is_accepted();
        for message in program.messages() {
            let place = message.location().map(|location| {
                let text = std::fs::read(location.file()).unwrap_or_default();
                let start = location.range().start().to_usize().min(text.len());
                let line = text[..start].iter().filter(|&&byte| byte == b'\n').count() + 1;
                format!("{}:{line}: ", location.file())
            });
            let place = place.unwrap_or_default();
            println!("{:?}: {place}{}", message.severity(), message.text());
        }
        if program.is_accepted() {
            let (address, bytes) = program.bytes();
            let bytes: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            println!("bytes {address:04x} {bytes}");
            for symbol in program.symbols() {
                println!(
                    "symbol {} = {}",
                    symbol.name(),
                    String::from_utf8_lossy(&symbol.value().to_message())
                );
            }
        }
    }
    if is_accepted {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

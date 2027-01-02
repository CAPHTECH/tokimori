//! Prints, checks or writes a generated Rust test file.
//!
//! ```text
//! cargo run --example generate --features generate -- outbox
//! cargo run --example generate --features generate -- outbox --check tests/generated/outbox_spec.rs
//! cargo run --example generate --features generate -- outbox --write tests/generated/outbox_spec.rs
//! ```
//!
//! `--check` fails unless the file is current. `--write` refuses to replace a file that was
//! written or edited by hand. Copy this command into a project and supply your own inputs.

use std::fs;
use std::io::{ErrorKind, Write};
use std::process::ExitCode;

use tokimori::generate::{generate, status, Status};

#[path = "../tests/support/generate.rs"]
mod inputs;

const USAGE: &str = "usage: generate <worker|outbox|xiryu> [--check <file> | --write <file>]";

fn run(arguments: &[&str]) -> Result<(), String> {
    let (name, action) = arguments.split_first().ok_or(USAGE)?;
    let (inventory, mapping, config) = match *name {
        "worker" => inputs::worker(),
        "outbox" => inputs::outbox(),
        #[cfg(feature = "xiryu")]
        "xiryu" => inputs::xiryu(),
        _ => return Err(USAGE.into()),
    };
    let generated = generate(&inventory, &mapping, &config).map_err(|diagnostics| {
        let lines: Vec<_> = diagnostics.iter().map(ToString::to_string).collect();
        lines.join("\n")
    })?;

    let (write, path) = match *action {
        [] => {
            print!("{generated}");
            return Ok(());
        }
        ["--check", path] => (false, path),
        ["--write", path] => (true, path),
        _ => return Err(USAGE.into()),
    };
    let existing = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        // This includes a file that is not UTF-8. Leave it alone.
        Err(error) => return Err(format!("{path}: {error}")),
    };
    let found = status(existing.as_deref(), &generated);
    match (write, found) {
        (_, Status::Current) => println!("{path}: current"),
        (true, Status::Missing) => {
            // Fail if another process created the file in the meantime.
            fs::File::create_new(path)
                .and_then(|mut file| file.write_all(generated.as_bytes()))
                .map_err(|error| format!("{path}: {error}"))?;
            println!("{path}: created");
        }
        (true, _) if found.may_write() => {
            fs::write(path, generated).map_err(|error| format!("{path}: {error}"))?;
            println!("{path}: updated");
        }
        (true, _) => return Err(format!("{path}: {found:?}, not replaced")),
        (false, _) => return Err(format!("{path}: {found:?}, expected the generated text")),
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

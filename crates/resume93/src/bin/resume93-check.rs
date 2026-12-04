#![forbid(unsafe_code)]

use resume93::{Decision, MAX_JSON_BYTES, evaluate_resume_json};
use std::env;
use std::io::{self, Read, Write};
use std::process::ExitCode;

fn check() -> Result<ExitCode, Box<dyn std::error::Error>> {
    if env::args_os().len() != 1 {
        return Err("expected a JSON document on standard input and no arguments".into());
    }
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_JSON_BYTES {
        return Err("input exceeds the JSON byte limit".into());
    }
    let result = evaluate_resume_json(std::str::from_utf8(&bytes)?);
    let mut output = io::stdout().lock();
    serde_json::to_writer(&mut output, &result)?;
    writeln!(output)?;
    Ok(if result.decision == Decision::Hold {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    })
}

fn main() -> ExitCode {
    check().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::from(2)
    })
}

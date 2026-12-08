#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! sigmaos-configcheck — config file validator CLI.
//!
//! Usage: sigmaos-configcheck <file> [file...]
//! Exit 1 if any file has issues.

use configuration_file_validation as lib;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: sigmaos-configcheck <file> [file...]");
        return ExitCode::from(2);
    }
    let mut bad = 0;
    for f in &args[1..] {
        match std::fs::read_to_string(f) {
            Ok(text) => {
                let r = lib::validate(f, &text);
                let name = match r.format {
                    lib::Format::Ini => "ini",
                    lib::Format::Json => "json",
                    lib::Format::Shell => "shell",
                    lib::Format::Sysctl => "sysctl",
                    lib::Format::Fstab => "fstab",
                    lib::Format::Hosts => "hosts",
                    lib::Format::Sshd => "sshd",
                    lib::Format::Unknown => "unknown",
                };
                if r.issues.is_empty() {
                    println!("{f}: OK ({name})");
                } else {
                    bad += 1;
                    println!("{f}: {} issue(s) ({name})", r.issues.len());
                    for i in &r.issues {
                        println!("  line {:<5} {}", i.line, i.message);
                    }
                }
            }
            Err(e) => {
                eprintln!("{f}: {e}");
                bad += 1;
            }
        }
    }
    if bad > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

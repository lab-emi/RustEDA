// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Product adapter for the canonical shared workspace command.
pub use rusteda_cli_shared::*;

/// Retain this product's command version while sharing the implementation.
pub fn command() -> clap::Command {
    command_with_version(env!("CARGO_PKG_VERSION"))
        .subcommand(clap::Command::new("flow").about("Run and inspect revisioned design flows"))
        .subcommand(
            clap::Command::new("abstract")
                .about("Estimate, negotiate, promote and inspect analog macro abstracts"),
        )
        .subcommand(
            clap::Command::new("sync")
                .about("Inspect, plan and apply hash-based mixed-signal ECO synchronization"),
        )
        .subcommand(clap::Command::new("studio").about("Open the RustEDA workbench"))
}

/// Run the shared CLI using this product's version in output and history.
pub fn run(args: Vec<std::ffi::OsString>) -> std::process::ExitCode {
    // Scan past global root flags (e.g., `-w ws`, `--device auto`, `--format text`, `-q`, `-v`)
    // so `rusteda -w ws flow ...` and `rusteda --device auto flow run ...` dispatch identically
    // to `rusteda flow -w ws ...`.
    let mut prefix: Vec<std::ffi::OsString> = Vec::new();
    let mut idx = 1usize;
    let mut dispatched: Option<(&'static str, usize)> = None;
    let mut saw_root_help = false;

    while idx < args.len() {
        let Some(token) = args[idx].to_str() else {
            break;
        };
        if token == "--" {
            break;
        }
        if matches!(
            token,
            "-w" | "--workspace" | "--format" | "--threads" | "--device" | "--color" | "--progress"
        ) {
            prefix.push(args[idx].clone());
            if let Some(val) = args.get(idx + 1) {
                prefix.push(val.clone());
                idx += 2;
                continue;
            }
            break;
        }
        if token.starts_with("--workspace=")
            || token.starts_with("--format=")
            || token.starts_with("--threads=")
            || token.starts_with("--device=")
            || token.starts_with("--color=")
            || token.starts_with("--progress=")
            || matches!(token, "-q" | "--quiet" | "-v" | "--verbose")
        {
            prefix.push(args[idx].clone());
            idx += 1;
            continue;
        }
        if token == "--help" || token == "-h" {
            saw_root_help = true;
            break;
        }
        if token.starts_with('-') {
            break;
        }
        if token == "flow" {
            dispatched = Some(("flow", idx));
        } else if token == "abstract" {
            dispatched = Some(("abstract", idx));
        } else if token == "sync" {
            dispatched = Some(("sync", idx));
        } else if token == "studio" {
            dispatched = Some(("studio", idx));
        }
        break;
    }

    if let Some((command, cmd_idx)) = dispatched {
        let mut forwarded = Vec::with_capacity(args.len());
        forwarded.push(std::ffi::OsString::from(format!("rusteda {command}")));
        forwarded.extend(prefix);
        forwarded.extend(args.into_iter().skip(cmd_idx + 1));
        return if command == "flow" {
            rusteda_flow::cli::run(forwarded)
        } else if command == "abstract" {
            rusteda_flow::cli::run_abstract(forwarded)
        } else if command == "sync" {
            rusteda_flow::cli::run_sync(forwarded)
        } else {
            rusteda_studio::cli::run(forwarded)
        };
    }

    if saw_root_help && prefix.is_empty() {
        let _ = command().print_help();
        return std::process::ExitCode::SUCCESS;
    }

    run_with_version(args, env!("CARGO_PKG_VERSION"))
}

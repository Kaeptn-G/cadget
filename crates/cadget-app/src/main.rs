//! `cadget [FILE.cadget] [--mcp-port N] [--no-mcp]` — open the desktop app;
//!     it serves MCP over HTTP on 127.0.0.1 (see the Agent menu)
//! `cadget mcp [--file FILE]` — headless MCP server on stdio
//! `cadget --licenses` — the licenses of the libraries in the program

// No console window next to the app on Windows; see `console`.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
#[cfg(test)]
mod bench;
mod color_choice;
mod config;
mod console;
mod devshot;
mod dialog;
mod hotkeys;
mod icons;
mod import;
mod input;
mod lang;
mod outliner;
mod recent;
mod slide;
mod templates;
mod theme;
mod tools;
mod touchpad;
mod updates;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod wayland_drop;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cadget_agent::Session;

use crate::config::McpOptions;

const USAGE: &str = "usage: cadget [FILE.cadget] [--mcp-port N] [--no-mcp]\n       cadget mcp [--file FILE.cadget]\n       cadget --licenses";

/// The licenses of everything in the program that others made, written by
/// `packaging/licenses.sh`.
const LICENSES: &str = include_str!("../assets/licenses.txt");

fn main() -> std::process::ExitCode {
    console::attach_parent();
    if let Some(folder) = config::template_folder() {
        cadget_agent::set_template_folder(folder);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("mcp") => run_mcp(&args[1..]),
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some("--licenses") => {
            // Not `println`, which panics when `cadget --licenses | head` has enough.
            let _ = std::io::stdout().write_all(LICENSES.as_bytes());
            Ok(())
        }
        _ => parse_app_args(&args)
            .map_err(Into::into)
            .and_then(|(file, mcp)| app::run(file, mcp).map_err(|e| e.to_string().into())),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            console::report_error(&e.to_string());
            std::process::ExitCode::FAILURE
        }
    }
}

fn parse_app_args(args: &[String]) -> Result<(Option<PathBuf>, McpOptions), String> {
    let mut file = None;
    let mut mcp = McpOptions::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--no-mcp" => mcp.enabled = false,
            "--mcp-port" => {
                mcp.port = it
                    .next()
                    .and_then(|p| p.parse().ok())
                    .ok_or(format!("--mcp-port needs a port number\n{USAGE}"))?;
            }
            f if !f.starts_with('-') && file.is_none() => file = Some(PathBuf::from(f)),
            other => return Err(format!("unknown argument '{other}'\n{USAGE}")),
        }
    }
    Ok((file, mcp))
}

fn run_mcp(args: &[String]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let session = match args {
        [] => Session::default(),
        [flag, path] if flag == "--file" => Session::open_or_new(PathBuf::from(path))?,
        _ => return Err("usage: cadget mcp [--file FILE.cadget]".into()),
    };
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(cadget_agent::mcp::serve_stdio(Arc::new(Mutex::new(
        session,
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn app_arguments() {
        assert_eq!(parse_app_args(&[]).unwrap(), (None, McpOptions::default()));
        let (f, m) = parse_app_args(&args(&["part.cadget", "--mcp-port", "9000"])).unwrap();
        assert_eq!(f, Some(PathBuf::from("part.cadget")));
        assert_eq!(m.port, 9000);
        assert!(!parse_app_args(&args(&["--no-mcp"])).unwrap().1.enabled);
        assert!(parse_app_args(&args(&["--mcp-port"])).is_err());
        assert!(parse_app_args(&args(&["--bogus"])).is_err());
    }

    #[test]
    fn the_list_of_licenses_has_every_library() {
        let mut tree = std::process::Command::new(env!("CARGO"));
        tree.args(["tree", "-p", "cadget-app", "-e", "normal", "--locked"]);
        tree.args(["--prefix", "none", "--format", "{p}"]);
        // The ones releases are built for, see dist-workspace.toml.
        for target in [
            "aarch64-apple-darwin",
            "aarch64-unknown-linux-gnu",
            "x86_64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "x86_64-pc-windows-msvc",
        ] {
            tree.args(["--target", target]);
        }
        let out = tree.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let listed: std::collections::HashSet<(&str, &str)> = LICENSES
            .lines()
            .filter_map(|l| {
                let mut words = l.strip_prefix("  ")?.split_whitespace();
                Some((words.next()?, words.next()?))
            })
            .collect();
        let tree = String::from_utf8(out.stdout).unwrap();
        let mut count = 0;
        for line in tree.lines().filter(|l| !l.is_empty()) {
            let (name, rest) = line.split_once(" v").unwrap();
            let version = rest.split(' ').next().unwrap();
            if name.starts_with("cadget-") {
                continue;
            }
            count += 1;
            assert!(
                listed.contains(&(name, version)),
                "{name} {version} is missing: run packaging/licenses.sh"
            );
        }
        assert!(count > 100);
    }
}

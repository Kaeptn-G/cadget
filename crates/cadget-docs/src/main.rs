//! cargo run -p cadget-docs [-- OUT_DIR]   (default: target/site)
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::env::args_os()
        .nth(1)
        .map_or_else(|| root.join("target/site"), PathBuf::from);
    match cadget_docs::build(&root.join("docs/site"), &out) {
        Ok(pages) => {
            let index = out.join("index.html");
            let index = index.canonicalize().unwrap_or(index);
            println!("{pages} pages, open {}", index.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#![forbid(unsafe_code)]
//! sigmaos-emacs-config-directory — Emacs configuration CLI.
//!
//! Commands:
//!   packages <archive-contents>   list packages from an elisp package index
//!   init [--out FILE]             generate init.el (packages via --pkg NAME[:VER])
//!   quote <string>                elisp-quote a string
//!   keywords <archive-contents>   list packages matching a keyword

use sigmaos_emacs_config_directory::{
    elisp_quote, generate_init_el, index_by_name, parse_archive_contents, PackageSpec,
};
use std::io::Write;
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!("usage: sigmaos-emacs-config-directory <command> [args]");
    eprintln!("commands:");
    eprintln!("  packages <file>              list name+version from archive-contents");
    eprintln!("  keywords <file> <keyword>    filter packages by keyword");
    eprintln!("  init [--pkg NAME[:VER]]... [--out FILE]");
    eprintln!("  quote <string>               elisp-quote a string");
    std::process::exit(2);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    match args[0].as_str() {
        "packages" => {
            let Some(path) = args.get(1) else { usage() };
            match run_packages(path, None) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "keywords" => {
            let (Some(path), Some(kw)) = (args.get(1), args.get(2)) else {
                usage()
            };
            match run_packages(path, Some(kw)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "init" => run_init(&args[1..]),
        "quote" => {
            let Some(s) = args.get(1) else { usage() };
            println!("{}", elisp_quote(s));
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown command: {other}");
            usage();
        }
    }
}

fn run_packages(path: &str, keyword: Option<&str>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let pkgs = parse_archive_contents(&text).map_err(|e| format!("parse: {e}"))?;
    let idx = index_by_name(&pkgs);
    let mut entries: Vec<_> = idx.values().collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    for p in entries {
        if let Some(kw) = keyword {
            if !p.keywords.iter().any(|k| k == kw) {
                continue;
            }
        }
        println!("{}\t{}", p.name, p.version);
    }
    Ok(())
}

fn run_init(args: &[String]) -> ExitCode {
    let mut packages = Vec::new();
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pkg" => {
                let Some(spec) = args.get(i + 1) else { usage() };
                let (name, ver) = match spec.split_once(':') {
                    Some((n, v)) => (n.to_string(), Some(v.to_string())),
                    None => (spec.clone(), None),
                };
                packages.push(PackageSpec { name, version: ver });
                i += 2;
            }
            "--out" => {
                let Some(p) = args.get(i + 1) else { usage() };
                out_path = Some(p.clone());
                i += 2;
            }
            _ => usage(),
        }
    }
    let el = generate_init_el(&packages, &["https://elpa.gnu.org/packages/"], "");
    match out_path {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, el) {
                eprintln!("error: {p}: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        None => {
            print!("{el}");
            let _ = std::io::stdout().flush();
            ExitCode::SUCCESS
        }
    }
}

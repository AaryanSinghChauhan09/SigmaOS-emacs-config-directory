//! emacs-config-directory — INI config file CLI.
//!
//! Commands: get <section> <key> | set <section> <key> <value> | unset <section> <key>
//!           list [section] | render | stats | check <file>
//! File: positional FILE or --file PATH | $SIGMAOS_EMACS_CONFIG_DIRECTORY_FILE |
//!       $XDG_CONFIG_HOME/emacs-config-directory.conf (~/.config/emacs-config-directory.conf)

use sigmaos_emacs_config_directory::IniConfig;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn config_path(args: &[String]) -> PathBuf {
    if let Some(i) = args.iter().position(|a| a == "--file") {
        if let Some(p) = args.get(i + 1) {
            return PathBuf::from(p);
        }
    }
    if let Some(p) = args.iter().find(|a| !a.starts_with('-') && *a != "--file") {
        // first non-flag arg that isn't the command — handled by caller;
        // here only env/default resolution
        let _ = p;
    }
    if let Ok(p) = std::env::var("SIGMAOS_EMACS_CONFIG_DIRECTORY_FILE") {
        return PathBuf::from(p);
    }
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config")
        });
    base.join("emacs-config-directory.conf")
}

fn load(path: &Path) -> Result<IniConfig, String> {
    if path.exists() {
        IniConfig::load_from(path).map_err(|e| format!("{}: {}", path.display(), e))
    } else {
        Ok(IniConfig::new())
    }
}

fn save(cfg: &IniConfig, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    cfg.save_to(path)
        .map_err(|e| format!("{}: {}", path.display(), e))
}

fn out(s: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{s}");
}

fn positional(args: &[String]) -> Vec<String> {
    let mut pos = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--file" {
            it.next();
            continue;
        }
        if !a.starts_with('-') {
            pos.push(a.clone());
        }
    }
    pos
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pos = positional(&args);
    if pos.is_empty() {
        eprintln!(
            "usage: emacs-config-directory get|set|unset|list|render|stats|check ... [--file PATH]"
        );
        return ExitCode::from(2);
    }
    let cmd = pos[0].as_str();
    // `check` validates an explicit file without touching the store
    if cmd == "check" {
        let file = pos
            .get(1)
            .cloned()
            .unwrap_or_else(|| config_path(&args).to_string_lossy().into_owned());
        return match IniConfig::load_from(std::path::Path::new(&file)) {
            Ok(cfg) => {
                out(&format!("{file}: ok ({} sections)", cfg.section_count()));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {file}: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // optional trailing FILE override for data commands: last positional if it
    // names an existing .conf file is ambiguous — require --file instead.
    let path = config_path(&args);
    match cmd {
        "get" => {
            if pos.len() < 3 {
                eprintln!("usage: emacs-config-directory get <section> <key>");
                return ExitCode::from(2);
            }
            let sec = if pos[1] == "-" { "" } else { pos[1].as_str() };
            match load(&path) {
                Ok(cfg) => match cfg.get(sec, &pos[2]) {
                    Some(v) => {
                        out(v);
                        ExitCode::SUCCESS
                    }
                    None => {
                        eprintln!("not set: {}.{}", sec, pos[2]);
                        ExitCode::FAILURE
                    }
                },
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "set" => {
            if pos.len() < 4 {
                eprintln!("usage: emacs-config-directory set <section> <key> <value>");
                return ExitCode::from(2);
            }
            let sec = if pos[1] == "-" { "" } else { pos[1].as_str() };
            match load(&path) {
                Ok(mut cfg) => match cfg.set(sec, &pos[2], pos[3..].join(" ")) {
                    Ok(()) => match save(&cfg, &path) {
                        Ok(()) => {
                            out("set");
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("error: {e}");
                            ExitCode::FAILURE
                        }
                    },
                    Err(e) => {
                        eprintln!("error: {e}");
                        ExitCode::FAILURE
                    }
                },
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "unset" => {
            if pos.len() < 3 {
                eprintln!("usage: emacs-config-directory unset <section> <key>");
                return ExitCode::from(2);
            }
            let sec = if pos[1] == "-" { "" } else { pos[1].as_str() };
            match load(&path) {
                Ok(mut cfg) => {
                    if cfg.remove(sec, &pos[2]).is_none() {
                        eprintln!("not set: {}.{}", sec, pos[2]);
                        return ExitCode::FAILURE;
                    }
                    match save(&cfg, &path) {
                        Ok(()) => {
                            out("unset");
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("error: {e}");
                            ExitCode::FAILURE
                        }
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "list" => match load(&path) {
            Ok(cfg) => {
                if let Some(sec) = pos.get(1) {
                    let s = if sec == "-" { "" } else { sec.as_str() };
                    for (k, v) in cfg.keys_in(s) {
                        out(&format!("{k} = {v}"));
                    }
                } else {
                    for g in cfg.keys_in("") {
                        out(&format!("# global: {} = {}", g.0, g.1));
                    }
                    for s in cfg.section_names() {
                        out(&format!("[{s}]"));
                        for (k, v) in cfg.keys_in(s) {
                            out(&format!("{k} = {v}"));
                        }
                    }
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
        "render" => match load(&path) {
            Ok(cfg) => {
                print!("{}", cfg.render());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
        "stats" => match load(&path) {
            Ok(cfg) => {
                out(&format!(
                    "sections={} file={}",
                    cfg.section_count(),
                    path.display()
                ));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("unknown command: {cmd}");
            ExitCode::from(2)
        }
    }
}

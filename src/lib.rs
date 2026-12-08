#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-emacs — Emacs configuration and package management.
//!
//! Reads Emacs `archive-contents` package indexes (elisp s-expressions),
//! extracts package name/version/keywords, and generates `init.el`
//! configuration. Std-only, no placeholder behavior.

use std::collections::BTreeMap;
use std::fmt;

// ── Minimal elisp reader ────────────────────────────────────────────

/// Parsed elisp value.
#[derive(Debug, Clone, PartialEq)]
pub enum Lisp {
    Atom(String),
    Str(String),
    List(Vec<Lisp>),
    Dotted(Vec<Lisp>, Box<Lisp>),
}

/// Elisp read errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LispError {
    UnexpectedEof,
    UnbalancedParen,
    BadString,
    Empty,
}

impl fmt::Display for LispError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of input"),
            Self::UnbalancedParen => write!(f, "unbalanced parenthesis"),
            Self::BadString => write!(f, "unterminated string"),
            Self::Empty => write!(f, "empty input"),
        }
    }
}

impl std::error::Error for LispError {}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && (self.b[self.i] as char).is_whitespace() {
            self.i += 1;
        }
        // line comments
        while self.i + 1 < self.b.len() && self.b[self.i] == b';' {
            while self.i < self.b.len() && self.b[self.i] != b'\n' {
                self.i += 1;
            }
            while self.i < self.b.len() && (self.b[self.i] as char).is_whitespace() {
                self.i += 1;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn parse(&mut self) -> Result<Lisp, LispError> {
        self.ws();
        match self.peek() {
            None => Err(LispError::UnexpectedEof),
            Some(b'(') => self.list(),
            Some(b'"') => self.string(),
            Some(b'\'') | Some(b'`') => {
                self.i += 1;
                let v = self.parse()?;
                Ok(Lisp::List(vec![Lisp::Atom("quote".into()), v]))
            }
            Some(_) => self.atom(),
        }
    }

    fn list(&mut self) -> Result<Lisp, LispError> {
        self.i += 1; // consume '('
        let mut items = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                None => return Err(LispError::UnbalancedParen),
                Some(b')') => {
                    self.i += 1;
                    return Ok(Lisp::List(items));
                }
                Some(b'.') => {
                    // dotted pair: (a b . tail)
                    self.i += 1;
                    self.ws();
                    let tail = self.parse()?;
                    self.ws();
                    if self.peek() != Some(b')') {
                        return Err(LispError::UnbalancedParen);
                    }
                    self.i += 1;
                    return Ok(Lisp::Dotted(items, Box::new(tail)));
                }
                _ => items.push(self.parse()?),
            }
        }
    }

    fn string(&mut self) -> Result<Lisp, LispError> {
        self.i += 1; // consume '"'
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'"' => return Ok(Lisp::Str(out)),
                b'\\' => match self.peek() {
                    Some(b'n') => {
                        self.i += 1;
                        out.push('\n');
                    }
                    Some(b't') => {
                        self.i += 1;
                        out.push('\t');
                    }
                    Some(b'\\') => {
                        self.i += 1;
                        out.push('\\');
                    }
                    Some(b'"') => {
                        self.i += 1;
                        out.push('"');
                    }
                    Some(other) => {
                        out.push('\\');
                        out.push(other as char);
                        self.i += 1;
                    }
                    None => return Err(LispError::BadString),
                },
                _ => out.push(c as char),
            }
        }
        Err(LispError::BadString)
    }

    fn atom(&mut self) -> Result<Lisp, LispError> {
        let start = self.i;
        while let Some(c) = self.peek() {
            if (c as char).is_whitespace() || matches!(c, b'(' | b')' | b'"' | b';') {
                break;
            }
            self.i += 1;
        }
        if start == self.i {
            return Err(LispError::Empty);
        }
        Ok(Lisp::Atom(
            String::from_utf8_lossy(&self.b[start..self.i]).into_owned(),
        ))
    }
}

/// Parse all top-level elisp forms in `text`.
pub fn read_all(text: &str) -> Result<Vec<Lisp>, LispError> {
    let mut r = Reader {
        b: text.as_bytes(),
        i: 0,
    };
    let mut out = Vec::new();
    loop {
        r.ws();
        if r.peek().is_none() {
            return Ok(out);
        }
        out.push(r.parse()?);
    }
}

// ── archive-contents ────────────────────────────────────────────────

/// A package entry extracted from archive-contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageEntry {
    pub name: String,
    pub version: String,
    pub keywords: Vec<String>,
}

fn atom_str(l: &Lisp) -> Option<String> {
    match l {
        Lisp::Atom(s) | Lisp::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// Split a Lisp list/dotted form into (items, optional tail).
fn list_parts(l: &Lisp) -> (Vec<Lisp>, Option<Lisp>) {
    match l {
        Lisp::List(v) => (v.clone(), None),
        Lisp::Dotted(v, t) => (v.clone(), Some((**t).clone())),
        _ => (Vec::new(), None),
    }
}

/// Extract (name . versions) pairs from an archive-contents top-level list.
/// Real format: `((pkg . [ (ver . ((key . val) ...)) ... ]) ...)`.
pub fn parse_archive_contents(text: &str) -> Result<Vec<PackageEntry>, LispError> {
    let forms = read_all(text)?;
    let mut out = Vec::new();
    for form in &forms {
        let Lisp::List(items) = form else { continue };
        for item in items {
            let (head, tail) = list_parts(item);
            if head.is_empty() {
                continue;
            }
            let Some(name) = atom_str(&head[0]) else {
                continue;
            };
            // version entries: head[1..] plus tail list items
            let mut versions: Vec<Lisp> = head[1..].to_vec();
            if let Some(Lisp::List(t)) = &tail {
                versions.extend(t.iter().cloned());
            } else if let Some(t) = &tail {
                versions.push(t.clone());
            }
            let mut latest = PackageEntry {
                name,
                version: String::new(),
                keywords: Vec::new(),
            };
            for ver in &versions {
                let (vh, vt) = list_parts(ver);
                if vh.is_empty() {
                    continue;
                }
                let Some(ver_name) = atom_str(&vh[0]) else {
                    continue;
                };
                if latest.version.is_empty() {
                    latest.version = ver_name;
                }
                // props: vh[1..] + optional tail
                let mut props: Vec<Lisp> = vh[1..].to_vec();
                match &vt {
                    Some(Lisp::List(t)) => props.extend(t.iter().cloned()),
                    Some(t) => props.push(t.clone()),
                    None => {}
                }
                for p in &props {
                    // prop = (key . value) or (key value)
                    let (ph, pt) = list_parts(p);
                    let key = ph.first().and_then(atom_str);
                    let val = match (&ph.get(1), &pt) {
                        (Some(v), _) => atom_str(v),
                        (None, Some(t)) => atom_str(t),
                        _ => None,
                    };
                    if let (Some("keywords"), Some(v)) = (key.as_deref(), val) {
                        latest.keywords = v.split_whitespace().map(String::from).collect();
                    }
                }
            }
            out.push(latest);
        }
    }
    Ok(out)
}

// ── init.el generation ──────────────────────────────────────────────

/// A package to install via package.el.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageSpec {
    pub name: String,
    pub version: Option<String>,
}

/// Generate init.el content: package-refresh + installs + custom elisp.
pub fn generate_init_el(packages: &[PackageSpec], archives: &[&str], extra_elisp: &str) -> String {
    let mut out = String::new();
    out.push_str(";;; init.el — generated by SigmaOS-emacs\n\n");
    out.push_str(";; Package archives\n(require 'package)\n");
    for url in archives {
        out.push_str(&format!(
            "(add-to-list 'package-archives '(\"gnu-elpa\" . \"{url}\"))\n"
        ));
    }
    out.push_str("(package-initialize)\n\n;; Installed packages\n");
    for p in packages {
        match &p.version {
            Some(v) => out.push_str(&format!(
                "(package-install '{name} \"{v}\")\n",
                name = p.name
            )),
            None => out.push_str(&format!("(package-install '{name})\n", name = p.name)),
        }
    }
    if !extra_elisp.trim().is_empty() {
        out.push_str("\n;; User configuration\n");
        out.push_str(extra_elisp.trim());
        out.push('\n');
    }
    out
}

/// Escape a string for elisp double-quoted context.
pub fn elisp_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Index packages by name for lookup.
pub fn index_by_name(entries: &[PackageEntry]) -> BTreeMap<String, PackageEntry> {
    entries
        .iter()
        .map(|e| (e.name.clone(), e.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrange_act_assert_lisp_reader() {
        // Arrange / Act
        let forms = read_all("(a b \"str ing\" (c . d)) ; comment\n'x").unwrap();
        // Assert
        assert_eq!(forms.len(), 2);
        assert_eq!(
            forms[0],
            Lisp::List(vec![
                Lisp::Atom("a".into()),
                Lisp::Atom("b".into()),
                Lisp::Str("str ing".into()),
                Lisp::Dotted(
                    vec![Lisp::Atom("c".into())],
                    Box::new(Lisp::Atom("d".into()))
                ),
            ])
        );
        assert_eq!(
            forms[1],
            Lisp::List(vec![Lisp::Atom("quote".into()), Lisp::Atom("x".into())])
        );
    }

    #[test]
    fn archive_contents_extracts_packages() {
        // Arrange — simplified archive-contents shape
        let text = "((magit . ((4.3.8 . ((keywords . \"vc git\"))))) (evil . ((1.15.0 . ((keywords . \"emulation\"))))))";
        // Act
        let pkgs = parse_archive_contents(text).unwrap();
        // Assert
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs[0].name, "magit");
        assert_eq!(pkgs[0].version, "4.3.8");
        assert_eq!(pkgs[0].keywords, vec!["vc", "git"]);
        let idx = index_by_name(&pkgs);
        assert!(idx.contains_key("evil"));
    }

    #[test]
    fn init_el_generation_deterministic() {
        // Arrange
        let pkgs = vec![
            PackageSpec {
                name: "magit".into(),
                version: None,
            },
            PackageSpec {
                name: "evil".into(),
                version: Some("1.15.0".into()),
            },
        ];
        // Act
        let el = generate_init_el(
            &pkgs,
            &["https://elpa.gnu.org/packages/"],
            "(setq frame-title-format \"%b\")",
        );
        // Assert
        assert!(el.contains("(package-install 'magit)"));
        assert!(el.contains("(package-install 'evil \"1.15.0\")"));
        assert!(el.contains("frame-title-format"));
        assert_eq!(
            el,
            generate_init_el(
                &pkgs,
                &["https://elpa.gnu.org/packages/"],
                "(setq frame-title-format \"%b\")"
            )
        );
    }

    #[test]
    fn elisp_quote_escapes() {
        // Arrange / Act / Assert
        assert_eq!(elisp_quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn malformed_lisp_rejected() {
        // Arrange / Act / Assert
        assert!(read_all("(unclosed").is_err());
        assert!(read_all("\"unterminated").is_err());
    }
}

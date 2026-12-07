// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-emacs-config-directory — SigmaOS emacs-config-directory component SigmaOS-native component
//!
//! INI-style config file model (GTK/KDE/SigmaOS): sections, key=value, comments, deterministic render.
//! Principles: single responsibility, fail-fast, defensive programming,
//! component isolation, stable API, deterministic tests.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

/// Errors for `IniError` operations. Fail-fast: invalid input is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IniError {
    /// Config key must not be empty
    EmptyKey,
    /// Section name must not be empty
    EmptySection,
    /// Section header is malformed
    BadSection(String),
    /// Key already set in this section
    DuplicateKey(String),
    /// A line is not a section header, key=value pair, or comment
    BadLine(String),
}

impl fmt::Display for IniError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKey => write!(f, "config key must not be empty"),
            Self::EmptySection => write!(f, "section name must not be empty"),
            Self::BadSection(x) => write!(f, "section header is malformed: {x}"),
            Self::DuplicateKey(x) => write!(f, "key already set in this section: {x}"),
            Self::BadLine(x) => write!(f, "malformed config line: {x}"),
        }
    }
}

impl std::error::Error for IniError {}

/// An INI-style configuration file: `[section]` headers, `key = value` pairs.
#[derive(Debug, Default)]
pub struct IniConfig {
    /// Keys before any section header (section name is empty string).
    globals: BTreeMap<String, String>,
    sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl IniConfig {
    /// Empty config.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a global (pre-section) key.
    pub fn set_global(&mut self, key: &str, value: impl Into<String>) -> Result<(), IniError> {
        self.put("", key, value)
    }

    /// Set `key = value` inside `section`; creates the section if needed.
    pub fn set(
        &mut self,
        section: &str,
        key: &str,
        value: impl Into<String>,
    ) -> Result<(), IniError> {
        if section.is_empty() {
            return self.set_global(key, value);
        }
        if section.starts_with('[') || section.contains(']') || section.contains('=') {
            return Err(IniError::BadSection(section.to_string()));
        }
        self.put(section, key, value)
    }

    fn put(&mut self, section: &str, key: &str, value: impl Into<String>) -> Result<(), IniError> {
        if key.trim().is_empty() {
            return Err(IniError::EmptyKey);
        }
        let map = if section.is_empty() {
            &mut self.globals
        } else {
            self.sections.entry(section.to_string()).or_default()
        };
        if map.insert(key.to_string(), value.into()).is_some() {
            return Err(IniError::DuplicateKey(format!("{section}.{key}")));
        }
        Ok(())
    }

    /// Get a value; `section` may be `""` for globals.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        if section.is_empty() {
            self.globals.get(key).map(String::as_str)
        } else {
            self.sections.get(section)?.get(key).map(String::as_str)
        }
    }

    /// Remove a key; returns the old value.
    pub fn remove(&mut self, section: &str, key: &str) -> Option<String> {
        let map = if section.is_empty() {
            &mut self.globals
        } else {
            self.sections.get_mut(section)?
        };
        map.remove(key)
    }

    /// Number of sections (excluding globals).
    pub fn section_count(&self) -> usize {
        self.sections.len()
    }

    /// Render deterministic INI text: globals first, then sections sorted.
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (k, v) in &self.globals {
            out.push_str(&format!("{k} = {v}\n"));
        }
        for (sec, map) in &self.sections {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            out.push_str(&format!("[{sec}]\n"));
            for (k, v) in map {
                out.push_str(&format!("{k} = {v}\n"));
            }
        }
        out
    }
}

impl IniConfig {
    /// Parse INI text: `[section]` headers, `key = value` (or `key: value`),
    /// `#`/`;` comments, blank lines ignored. Keys before any header are globals.
    /// Fails fast on malformed lines, bad section headers, and duplicate keys.
    pub fn parse(text: &str) -> Result<Self, IniError> {
        let mut cfg = Self::new();
        let mut section = String::new();
        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let bad = |l: &str| IniError::BadLine(format!("line {}: {l}", lineno + 1));
            if line.starts_with('[') {
                let end = line.find(']').ok_or_else(|| bad(line))?;
                let name = line[1..end].trim();
                let rest = line[end + 1..].trim();
                if name.is_empty()
                    || name.contains('=')
                    || (!rest.is_empty() && !rest.starts_with('#') && !rest.starts_with(';'))
                {
                    return Err(IniError::BadSection(line.to_string()));
                }
                section = name.to_string();
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .or_else(|| line.split_once(':'))
                .ok_or_else(|| bad(line))?;
            let key = key.trim();
            let value = value.trim();
            // strip trailing comment only when preceded by whitespace
            let value = match value.find(" #").or_else(|| value.find(" ;")) {
                Some(i) => value[..i].trim_end(),
                None => value,
            };
            cfg.put(&section, key, value).map_err(|e| match e {
                IniError::EmptyKey => bad(line),
                other => other,
            })?;
        }
        Ok(cfg)
    }

    /// Load and parse an INI file.
    pub fn load_from(path: &std::path::Path) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::parse(&text)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
    }

    /// Write the rendered config to `path`.
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(path, self.render())
    }

    /// Iterate section names in sorted order.
    pub fn section_names(&self) -> impl Iterator<Item = &str> {
        self.sections.keys().map(String::as_str)
    }

    /// Iterate `(key, value)` pairs within `section` ("" = globals).
    pub fn keys_in(&self, section: &str) -> impl Iterator<Item = (&str, &str)> {
        let map = if section.is_empty() {
            Some(&self.globals)
        } else {
            self.sections.get(section)
        };
        map.into_iter()
            .flat_map(|m| m.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_remove() {
        let mut c = IniConfig::new();
        c.set("gtk", "theme-name", "Adwaita").unwrap();
        c.set_global("encoding", "UTF-8").unwrap();
        assert_eq!(c.get("gtk", "theme-name"), Some("Adwaita"));
        assert_eq!(c.get("", "encoding"), Some("UTF-8"));
        assert_eq!(c.remove("gtk", "theme-name").as_deref(), Some("Adwaita"));
        assert_eq!(c.get("gtk", "theme-name"), None);
    }

    #[test]
    fn render_orders_sections() {
        let mut c = IniConfig::new();
        c.set("zeta", "k", "1").unwrap();
        c.set("alpha", "k", "2").unwrap();
        let text = c.render();
        assert!(text.find("[alpha]").unwrap() < text.find("[zeta]").unwrap());
        assert!(text.contains("k = 2"));
    }

    #[test]
    fn duplicate_key_fails() {
        let mut c = IniConfig::new();
        c.set("s", "k", "1").unwrap();
        assert!(matches!(
            c.set("s", "k", "2"),
            Err(IniError::DuplicateKey(_))
        ));
    }

    #[test]
    fn bad_section_fails() {
        let mut c = IniConfig::new();
        assert!(matches!(
            c.set("[bad]", "k", "v"),
            Err(IniError::BadSection(_))
        ));
        assert!(matches!(
            c.set("s=1", "k", "v"),
            Err(IniError::BadSection(_))
        ));
    }

    #[test]
    fn empty_key_fails() {
        let mut c = IniConfig::new();
        assert!(matches!(c.set("s", "  ", "v"), Err(IniError::EmptyKey)));
    }
}

/// Backwards-compatible component handle (kept for existing callers/tests).
#[derive(Debug, Default)]
pub struct Component {
    name: &'static str,
}

impl Component {
    /// Create the component handle.
    pub fn new() -> Self {
        Self {
            name: "SigmaOS Component",
        }
    }

    /// Component label.
    pub fn name(&self) -> &'static str {
        self.name
    }
}

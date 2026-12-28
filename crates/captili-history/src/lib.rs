//! Platform-free search index for Captili's History window.
//!
//! The shells own OCR and file I/O; this crate owns the shape of the index and
//! the rules for searching it. That keeps the tricky parts — Unicode folding,
//! token matching, stale-entry pruning, filename sanitising — testable on any
//! OS, and keeps the two shells from drifting apart.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Index format version. Bump when the entry shape changes incompatibly.
pub const INDEX_VERSION: u32 = 1;

/// What we know about one capture. Paths are relative to the capture folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// 0 = image · 1 = video · 2 = gif.
    pub kind: u8,
    pub modified_ms: i64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub ocr: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// The whole on-disk index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub entries: HashMap<String, Entry>,
}

const fn default_version() -> u32 {
    INDEX_VERSION
}

impl Index {
    /// Parse an index from JSON. A wrong version is treated as empty rather
    /// than as a crash: re-indexing is cheap, a broken startup is not.
    #[must_use]
    pub fn from_json(s: &str) -> Self {
        serde_json::from_str::<Self>(s)
            .ok()
            .filter(|i| i.version == INDEX_VERSION)
            .unwrap_or_default()
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Drop entries whose capture file no longer exists. `existing` holds
    /// relative path strings present in the capture folder.
    pub fn prune(&mut self, existing: &[String]) {
        let keep: std::collections::HashSet<&str> = existing.iter().map(String::as_str).collect();
        self.entries.retain(|k, _| keep.contains(k.as_str()));
    }

    /// Search tokens (AND) across the relative path, OCR lines and tags.
    /// Results are ordered by token hits, then by recency.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<(String, usize)> {
        let tokens = tokens(query);
        if tokens.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(String, usize)> = self
            .entries
            .iter()
            .filter_map(|(path, entry)| {
                let haystack = haystack(path, entry);
                let score = tokens
                    .iter()
                    .map(|t| haystack.match_indices(t).count())
                    .filter(|n| *n > 0)
                    .sum::<usize>();
                (score == tokens.len()).then(|| (path.clone(), score))
            })
            .collect();
        hits.sort_by(|a, b| {
            b.1.cmp(&a.1).then_with(|| {
                self.entries
                    .get(&b.0)
                    .map_or(0, |e| e.modified_ms)
                    .cmp(&self.entries.get(&a.0).map_or(0, |e| e.modified_ms))
            })
        });
        hits
    }

    /// A matching OCR line for the snippet, preferring one that contains the
    /// first query token. The shell highlights the token in the UI.
    #[must_use]
    pub fn snippet(&self, path: &str, query: &str) -> String {
        let Some(entry) = self.entries.get(path) else {
            return String::new();
        };
        let first = tokens(query).into_iter().next().unwrap_or_default();
        let pick = entry
            .ocr
            .iter()
            .find(|line| !first.is_empty() && folded(line).contains(first.as_str()))
            .or_else(|| entry.ocr.first());
        pick.map_or_else(|| entry.tags.join(", "), |s| s.chars().take(140).collect())
    }
}

fn folded(s: &str) -> String {
    s.to_lowercase()
}

fn tokens(query: &str) -> Vec<String> {
    folded(query)
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

fn haystack(path: &str, entry: &Entry) -> String {
    let mut s = folded(path);
    for line in &entry.ocr {
        s.push(' ');
        s.push_str(&folded(line));
    }
    for tag in &entry.tags {
        s.push(' ');
        s.push_str(&folded(tag));
    }
    s
}

/// Build a safe filename stem from the first meaningful OCR line.
///
/// Keeps Unicode letters (Arabic included), replaces illegal Windows filename
/// characters and whitespace runs with a single `-`, and caps the length so
/// the result never surprises Explorer.
#[must_use]
pub fn filename_stem(text: &str, max_len: usize) -> String {
    let mut stem = String::new();
    let mut last_dash = false;
    for ch in text.chars() {
        let ok = !ch.is_control()
            && !matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '.')
            && !ch.is_whitespace();
        if ok {
            stem.push(ch);
            last_dash = false;
        } else if !last_dash && !stem.is_empty() {
            stem.push('-');
            last_dash = true;
        }
        if stem.chars().count() >= max_len {
            break;
        }
    }
    let trimmed = stem.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "capture".to_owned()
    } else {
        trimmed
    }
}

/// Resolve a filename collision by appending `-2`, `-3`, … before the suffix.
#[must_use]
pub fn unique_path(folder: &Path, stem: &str, ext: &str) -> std::path::PathBuf {
    let candidate = |n: u32| {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        folder.join(name)
    };
    let mut n = 1;
    while candidate(n).exists() {
        n += 1;
    }
    candidate(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        let mut i = Index::default();
        i.entries.insert("a.png".into(), Entry {
            ocr: vec!["Invoice total is 42".into(), "second line".into()],
            tags: vec!["billing".into()],
            modified_ms: 100,
            ..Entry::default()
        });
        i.entries.insert("b.png".into(), Entry {
            ocr: vec!["Nothing here".into()],
            modified_ms: 200,
            ..Entry::default()
        });
        i
    }

    #[test]
    fn search_matches_path_ocr_and_tags() {
        let idx = index();
        assert_eq!(idx.search("invoice").len(), 1);
        assert_eq!(idx.search("billing").len(), 1);
        assert_eq!(idx.search("a.png").len(), 1);
        assert_eq!(idx.search("missing").len(), 0);
        assert_eq!(idx.search("invoice total").len(), 1); // AND across tokens
    }

    #[test]
    fn snippet_prefers_a_matching_line() {
        let idx = index();
        assert_eq!(idx.snippet("a.png", "total"), "Invoice total is 42");
    }

    #[test]
    fn prune_drops_missing_entries() {
        let mut idx = index();
        idx.prune(&["b.png".into()]);
        assert_eq!(idx.entries.len(), 1);
        assert!(idx.entries.contains_key("b.png"));
    }

    #[test]
    fn version_mismatch_starts_empty() {
        let mut idx = index();
        idx.version = 99;
        let json = idx.to_json();
        assert!(Index::from_json(&json).entries.is_empty());
    }

    #[test]
    fn filename_stem_keeps_arabic_and_sanitises() {
        assert_eq!(filename_stem("  فاتورة: 42/2026?  ", 40), "فاتورة-42-2026");
        assert_eq!(filename_stem("***", 40), "capture");
        assert!(filename_stem("abc def ghi", 5).len() <= 5);
    }
}

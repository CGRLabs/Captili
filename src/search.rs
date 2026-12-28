//! History search index: OCR on capture, local JSON persistence, smart names.
//!
//! The rules (matching, sanitising, pruning) live in captili-history so they
//! can be tested off Windows. This module owns the shell-side pieces: running
//! OCR, choosing file names, and writing the index atomically.

use captili_history::{filename_stem, unique_path, Entry, Index};
use std::path::{Path, PathBuf};

/// Where the local index lives: next to settings.json, never in the cloud.
pub fn index_path() -> PathBuf {
    captili_settings::settings_path().with_file_name("history-index.json")
}

fn load() -> Index {
    std::fs::read_to_string(index_path())
        .map(|s| Index::from_json(&s))
        .unwrap_or_default()
}

fn save(index: &Index) {
    let path = index_path();
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp, index.to_json()) {
        tracing::warn!(error = %e, "write history index");
        return;
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        tracing::warn!(error = %e, "commit history index");
    }
}

/// Extract OCR text from a saved image. JPEGs are decoded and re-encoded to
/// PNG in memory because Windows.Media.Ocr is handed PNG bytes.
fn ocr_lines(path: &Path) -> Vec<String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(error = %e, "read for OCR");
            return Vec::new();
        }
    };
    let png = if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        bytes
    } else {
        let img = match image::load_from_memory(&bytes) {
            Ok(i) => i.to_rgba8(),
            Err(e) => {
                tracing::warn!(error = %e, "decode for OCR");
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        if let Err(e) = image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png) {
            tracing::warn!(error = %e, "encode PNG for OCR");
            return Vec::new();
        }
        out
    };
    match captili_capture::extract_text_from_png(&png) {
        Ok(text) => text.lines.into_iter().map(|l| l.text).filter(|s| !s.trim().is_empty()).collect(),
        Err(e) => {
            tracing::warn!(error = %e, "OCR");
            Vec::new()
        }
    }
}

/// Index a capture after save. `kind`: 0 image · 1 video · 2 gif.
/// Returns the OCR lines (empty when OCR is off or unavailable).
pub fn index_capture(path: &Path, kind: u8) -> Vec<String> {
    let settings = captili_settings::load_settings();
    if !settings.index_ocr_enabled() || kind != 0 {
        return Vec::new();
    }
    let lines = ocr_lines(path);
    let mut index = load();
    let key = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if key.is_empty() {
        return lines;
    }
    let meta = std::fs::metadata(path).ok();
    let entry = index.entries.entry(key).or_insert_with(|| Entry {
        kind,
        ..Entry::default()
    });
    entry.kind = kind;
    entry.ocr.clone_from(&lines);
    entry.modified_ms = meta.and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    save(&index);
    lines
}

/// If smart filenames are on, rename a PNG capture from its first OCR line.
/// Returns the path actually used, so callers keep acting on the right file.
pub fn maybe_smart_rename(path: PathBuf, ext: &str) -> PathBuf {
    let settings = captili_settings::load_settings();
    if !settings.smart_filenames || ext != "png" {
        return path;
    }
    let lines = ocr_lines(&path);
    let Some(first) = lines.first() else { return path };
    let stem = filename_stem(first, 60);
    if stem == "capture" {
        return path;
    }
    let Some(folder) = path.parent() else { return path };
    let renamed = unique_path(folder, &stem, ext);
    if std::fs::rename(&path, &renamed).is_err() {
        return path;
    }
    // Thumbnail sidecar follows the capture, so History does not regenerate it.
    let old_thumb = crate::thumb_path(&path);
    let new_thumb = crate::thumb_path(&renamed);
    if old_thumb.exists() {
        let _ = std::fs::rename(old_thumb, new_thumb);
    }
    renamed
}

/// Drop index entries whose capture files have gone away.
pub fn prune_missing(entries: &[PathBuf]) {
    let mut index = load();
    let existing: Vec<String> = entries.iter().filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned()).collect();
    index.prune(&existing);
    save(&index);
}

/// Search the index; results are file names (relative to the capture folder).
#[must_use]
pub fn search(query: &str) -> Vec<String> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    load().search(query).into_iter().map(|(path, _)| path).collect()
}

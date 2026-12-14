//! Screen recording: bitrate heuristic + starting a capture session.
use crate::capture_path;
use crate::settings::load_settings;
use captili_capture::{VideoConfig, VideoRecorder};
use captili_core::Rect;
use std::path::PathBuf;

/// Convert an MP4 to a sibling `.gif` via the ffmpeg sidecar — 15 fps, native
/// resolution capped at 1080 px, one global 128-colour palette + bayer dither.
/// The single global palette is what keeps GIFs small (it compresses far better
/// than a per-frame palette), so the resolution can be generous without the file
/// ballooning. Returns the .gif path; `Err` if ffmpeg isn't found (GIF is an
/// optional, ffmpeg-gated feature). Blocking.
pub fn export_gif(src: &std::path::Path) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000; // no console flash
    let ffmpeg = captili_capture::locate_ffmpeg().ok_or("ffmpeg not found")?;
    let dst = src.with_extension("gif");
    let filter = "fps=15,scale=w='min(1080,iw)':h=-1:flags=lanczos,split[s0][s1];\
                  [s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer";
    let status = std::process::Command::new(&ffmpeg)
        .arg("-y")
        .arg("-i")
        .arg(src)
        .arg("-vf")
        .arg(filter)
        .arg(&dst)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("spawn ffmpeg: {e}"))?;
    if !status.success() {
        return Err(format!("ffmpeg exited with {status}"));
    }
    Ok(dst)
}

/// True when the ffmpeg sidecar is available (so the GIF action can show).
pub fn gif_available() -> bool {
    captili_capture::locate_ffmpeg().is_some()
}

pub use captili_core::recording_bitrate;


/// Recover recordings a crash left behind.
///
/// The recorder writes `<name>.tmp.mp4` and only publishes `<name>.mp4` once
/// the MP4 is finalized, so a leftover temp file is exactly "a recording that
/// never finished". If the writer had finalized (a crash during the audio mux),
/// an ffmpeg remux recovers it losslessly; if the moov atom was never written,
/// ffmpeg fails and the file is left in place rather than silently deleted.
/// Runs off the UI thread at startup. Returns how many were recovered.
pub fn recover_orphaned_recordings() -> usize {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000; // no console flash
    let dir = crate::capture_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else { return 0 };
    let Some(ffmpeg) = captili_capture::locate_ffmpeg() else { return 0 };
    let mut recovered = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".tmp.mp4") else { continue };
        let final_path = dir.join(format!("{stem}.mp4"));
        if final_path.exists() {
            continue; // a finished recording already owns the name
        }
        let ok = std::process::Command::new(&ffmpeg)
            .args(["-y", "-err_detect", "ignore_err", "-i"])
            .arg(&path)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(&final_path)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .is_ok_and(|s| s.success());
        if ok && final_path.metadata().is_ok_and(|m| m.len() > 0) {
            let _ = std::fs::remove_file(&path);
            // The PCM sidecars are left alone on purpose: they are the only
            // copy of the audio, and deleting them is not a recovery's call.
            recovered += 1;
        } else {
            let _ = std::fs::remove_file(&final_path);
            tracing::warn!(file = %path.display(), "recording recovery failed; temp file kept");
        }
    }
    recovered
}


/// Start recording `rect` (system audio on, mic off) → (recorder, path, rect).
/// Shared by the record trigger and Restart.
pub fn begin_recording(rect: Rect) -> Option<(VideoRecorder, PathBuf, Rect)> {
    let s = load_settings();
    let fps = s.fps();
    let path = capture_path("mp4");
    let cfg = VideoConfig {
        rect,
        output: path.clone(),
        fps,
        bitrate_bps: recording_bitrate(rect.width, rect.height, fps),
        capture_audio: s.audio_enabled(),
        capture_mic: s.capture_mic,
        show_cursor: s.record_cursor_enabled(),
        show_clicks: s.highlight_cursor,
        // Hardware encoder unless a past crash (or the user) forced software.
        crash_sentinel: (!s.software_encoder).then(crate::settings::encoder_sentinel_path),
    };
    match VideoRecorder::start(cfg) {
        Ok(rec) => Some((rec, path, rect)),
        Err(e) => {
            tracing::error!(error = %e, "recording start");
            None
        }
    }
}

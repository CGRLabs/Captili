//! The Windows shell's side of the recording export pass.
//!
//! Argument building and progress parsing live in captili-export; this module
//! only spawns the bundled ffmpeg sidecar, relays progress to the UI, and
//! keeps a handle so Cancel can kill the child.

use crate::ExportUiJob;
use captili_export::{parse_progress_line, Crop, ExportFormat, ExportJob, Progress};
use std::cell::RefCell;
use std::io::BufRead;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

thread_local! {
    /// The in-flight export, if any. Cancel kills it rather than leaving an
    /// orphaned ffmpeg writing a half-finished file in the capture folder.
    static RUNNING: RefCell<Option<Child>> = const { RefCell::new(None) };
}

/// True while an export is running (used to decide whether Cancel kills it).
pub fn is_running() -> bool {
    RUNNING.with(|r| r.borrow().is_some())
}

/// Cancel the in-flight export.
pub fn cancel() {
    RUNNING.with(|r| {
        if let Some(mut child) = r.borrow_mut().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    });
}

fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() { None } else { s.parse().ok() }
}

/// Run an export described by the dialog, reporting progress into `w`.
pub fn run(w: slint::Weak<crate::ExportWindow>, job: ExportUiJob, source: PathBuf) {
    if is_running() {
        return;
    }
    let Some(ffmpeg) = captili_capture::locate_ffmpeg() else {
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(window) = w.upgrade() {
                window.set_status("ffmpeg not found — install it next to captili.exe".into());
                window.set_busy(false);
            }
        });
        return;
    };

    let start = number(&job.trim_start).unwrap_or(0.0).max(0.0);
    let end = number(&job.trim_end);
    let format = if job.format_idx == 1 { ExportFormat::Gif } else { ExportFormat::Mp4 };
    let crop = if job.crop {
        let (x, y, cw, ch) = (
            number(&job.crop_x).unwrap_or(0.0) as u32,
            number(&job.crop_y).unwrap_or(0.0) as u32,
            number(&job.crop_w).unwrap_or(0.0) as u32,
            number(&job.crop_h).unwrap_or(0.0) as u32,
        );
        Some(Crop { x, y, width: cw, height: ch })
    } else {
        None
    };
    let scale_width = match job.scale_idx {
        1 => Some(1280),
        2 => Some(1920),
        _ => None,
    };
    let fps = [10_u32, 15, 20].get(usize::try_from(job.gif_fps_idx).unwrap_or(1)).copied().unwrap_or(15);

    let ext = if format == ExportFormat::Gif { "gif" } else { "mp4" };
    let stem = source.file_stem()
        .map_or_else(|| "capture".to_owned(), |s| s.to_string_lossy().into_owned());
    let output = source.with_file_name(format!("{stem}-edited.{ext}"));
    let input = source.as_os_str();
    let out = output.as_os_str();

    let spec = ExportJob {
        input,
        output: out,
        trim_start: start,
        trim_end: end,
        crop,
        scale_width,
        fps,
        format,
    };
    let args = match spec.args() {
        Ok(a) => a,
        Err(e) => {
            let msg = e.to_string();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = w.upgrade() {
                    window.set_status(msg.into());
                    window.set_busy(false);
                }
            });
            return;
        }
    };

    let mut cmd = Command::new(ffmpeg);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = e.to_string();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = w.upgrade() {
                    window.set_status(msg.into());
                    window.set_busy(false);
                }
            });
            return;
        }
    };
    let stdout = child.stdout.take();
    RUNNING.with(|r| *r.borrow_mut() = Some(child));

    let total = end.map_or(0.0, |e| (e - start).max(0.0));
    let progress_w = w.clone();
    let status_w = w.clone();
    let out_path = output.clone();
    // Read progress in the worker; the UI is touched only via the event loop.
    std::thread::spawn(move || {
        if let Some(out) = stdout {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if let Progress::OutTimeMs(ms) = parse_progress_line(&line) {
                    let pct = if total > 0.0 {
                        ((ms as f64 / (total * 1000.0)) * 100.0).clamp(0.0, 99.0) as i32
                    } else {
                        0
                    };
                    let weak = progress_w.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(window) = weak.upgrade() { window.set_progress(pct); }
                    });
                }
            }
        }
        let result: Result<Option<std::process::ExitStatus>, std::io::Error> =
            RUNNING.with(|r| match r.borrow_mut().take() {
                Some(mut child) => child.wait().map(Some),
                None => Ok(None),
            });
        let (ok, message) = match result {
            Ok(Some(status)) if status.success() => (true, format!("Saved {}", out_path.display())),
            Ok(Some(status)) => (false, format!("ffmpeg exited with {status}")),
            Ok(None) => (false, "export was cancelled".to_owned()),
            Err(e) => (false, e.to_string()),
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(window) = status_w.upgrade() {
                window.set_busy(false);
                if ok { window.set_progress(100); }
                window.set_status(message.into());
            }
        });
    });
}

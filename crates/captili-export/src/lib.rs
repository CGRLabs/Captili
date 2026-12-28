//! Pure ffmpeg argument building and progress parsing for Captili's export pass.
//!
//! Nothing here spawns a process or touches the filesystem. That split is the
//! point: the exact command line is the part that is easy to get subtly wrong,
//! and this way it can be tested on any OS. Each shell owns the spawn (and the
//! Windows `CREATE_NO_WINDOW` flag) and the bundled ffmpeg sidecar lookup.

use std::ffi::{OsStr, OsString};

/// Output format for an export job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// H.264 MP4 with AAC audio when the source has it.
    Mp4,
    /// Animated GIF using the same palette settings as the existing GIF export.
    Gif,
}

/// A crop in source-video pixels. Kept even (the recorder already enforces it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A complete export job. Times are seconds from the start of the recording.
#[derive(Debug, Clone)]
pub struct ExportJob<'a> {
    pub input: &'a OsStr,
    pub output: &'a OsStr,
    pub trim_start: f64,
    /// `None` means "to the end".
    pub trim_end: Option<f64>,
    pub crop: Option<Crop>,
    /// Target width; height is derived from the aspect ratio. `None` = original.
    pub scale_width: Option<u32>,
    pub fps: u32,
    pub format: ExportFormat,
}

/// Validation errors that can be shown to the user before spawning ffmpeg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    TrimBackwards,
    CropTooSmall,
    CropOddDimensions,
    BadFps,
    BadScale,
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            Self::TrimBackwards => "trim end must be after trim start",
            Self::CropTooSmall => "crop must be at least 2×2 pixels",
            Self::CropOddDimensions => "crop width and height must be even",
            Self::BadFps => "fps must be between 1 and 60",
            Self::BadScale => "scale width must be greater than zero",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for ExportError {}

impl ExportJob<'_> {
    /// Check the job before building a command line.
    pub fn validate(&self) -> Result<(), ExportError> {
        if let Some(end) = self.trim_end
            && end <= self.trim_start
        {
            return Err(ExportError::TrimBackwards);
        }
        if let Some(c) = self.crop {
            if c.width < 2 || c.height < 2 {
                return Err(ExportError::CropTooSmall);
            }
            if c.width % 2 != 0 || c.height % 2 != 0 {
                return Err(ExportError::CropOddDimensions);
            }
        }
        if !(1..=60).contains(&self.fps) {
            return Err(ExportError::BadFps);
        }
        if self.scale_width == Some(0) {
            return Err(ExportError::BadScale);
        }
        Ok(())
    }

    /// Build the argument vector passed to ffmpeg (excluding the executable).
    ///
    /// `-ss` before `-i` is a fast input seek; for an accurate trim we put a
    /// second `-ss` after the input so decoding starts from the keyframe before
    /// the requested point. `-t` gives the duration rather than an absolute
    /// end time, which works identically with both seeks.
    pub fn args(&self) -> Result<Vec<OsString>, ExportError> {
        self.validate()?;
        let mut a: Vec<OsString> = Vec::new();
        let push = |a: &mut Vec<OsString>, s: &str| a.push(OsString::from(s));

        if self.trim_start > 0.0 {
            push(&mut a, "-ss");
            a.push(format!("{:.3}", self.trim_start).into());
        }
        push(&mut a, "-i");
        a.push(self.input.to_os_string());
        if self.trim_start > 0.0 {
            // Accurate seek after the fast one.
            push(&mut a, "-ss");
            a.push(format!("{:.3}", self.trim_start).into());
        }
        if let Some(end) = self.trim_end {
            push(&mut a, "-t");
            a.push(format!("{:.3}", (end - self.trim_start).max(0.0)).into());
        }

        let mut filters: Vec<String> = Vec::new();
        if let Some(c) = self.crop {
            filters.push(format!("crop={}:{}:{}:{}", c.width, c.height, c.x, c.y));
        }
        if let Some(w) = self.scale_width {
            filters.push(format!("scale={w}:-2")); // -2 keeps the height even
        }
        match self.format {
            ExportFormat::Mp4 => {
                if !filters.is_empty() {
                    push(&mut a, "-vf");
                    push(&mut a, &filters.join(","));
                }
                push(&mut a, "-c:v");
                push(&mut a, "libx264");
                push(&mut a, "-preset");
                push(&mut a, "veryfast");
                push(&mut a, "-crf");
                push(&mut a, "23");
                push(&mut a, "-c:a");
                push(&mut a, "aac");
                push(&mut a, "-movflags");
                push(&mut a, "+faststart");
            }
            ExportFormat::Gif => {
                // Reuse the same filter chain as the existing GIF export: fps,
                // a size cap, one global palette with Bayer dither. Any crop
                // and scale from the dialog are prepended to that chain.
                let mut chain = filters;
                chain.push(format!("fps={}", self.fps));
                chain.push("scale=w='min(1080,iw)':h=-1:flags=lanczos".into());
                chain.push("split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer".into());
                push(&mut a, "-vf");
                push(&mut a, &chain.join(","));
                push(&mut a, "-an");
                push(&mut a, "-loop");
                push(&mut a, "0");
            }
        }
        push(&mut a, "-progress");
        push(&mut a, "pipe:1");
        push(&mut a, "-nostdin");
        push(&mut a, "-y");
        a.push(self.output.to_os_string());
        Ok(a)
    }
}

/// Parsed line from `ffmpeg -progress pipe:1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    OutTimeMs(u64),
    Frame(u64),
    Other,
}

/// Parse one `key=value` progress line. Times look like `00:00:03.45`.
#[must_use]
pub fn parse_progress_line(line: &str) -> Progress {
    let Some((key, value)) = line.trim().split_once('=') else {
        return Progress::Other;
    };
    match key {
        "frame" => value.trim().parse().map_or(Progress::Other, Progress::Frame),
        "out_time" => parse_timestamp(value.trim()).map_or(Progress::Other, Progress::OutTimeMs),
        _ => Progress::Other,
    }
}

/// Parse an `HH:MM:SS.fraction` ffmpeg progress timestamp into milliseconds.
/// Keeping the arithmetic integer avoids float precision loss on long videos.
fn parse_timestamp(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: u64 = parts[0].parse().ok()?;
    let m: u64 = parts[1].parse().ok()?;
    let (sec_str, frac_str) = parts[2].split_once('.').unwrap_or((parts[2], ""));
    let secs: u64 = sec_str.parse().ok()?;
    // ffmpeg emits centiseconds ("03.45"); pad/truncate to milliseconds.
    let mut frac = frac_str.chars().take(3).collect::<String>();
    while frac.len() < 3 {
        frac.push('0');
    }
    let millis: u64 = frac.parse().ok()?;
    (h.checked_mul(3600)?.checked_add(m.checked_mul(60)?)?.checked_add(secs)?)
        .checked_mul(1000)?
        .checked_add(millis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn job<'a>(format: ExportFormat) -> ExportJob<'a> {
        ExportJob {
            input: OsStr::new("in.mp4"),
            output: OsStr::new("out.mp4"),
            trim_start: 0.0,
            trim_end: None,
            crop: None,
            scale_width: None,
            fps: 15,
            format,
        }
    }

    #[test]
    fn mp4_args_are_complete_and_ordered() {
        let a = job(ExportFormat::Mp4).args().unwrap();
        let v: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(v[0], "-i");
        assert_eq!(v[1], "in.mp4");
        assert!(v.contains(&"libx264".to_string()));
        assert!(v.contains(&"+faststart".to_string()));
        assert_eq!(v.last().unwrap(), "out.mp4");
    }

    #[test]
    fn trim_adds_both_seeks_and_a_duration() {
        let mut j = job(ExportFormat::Mp4);
        j.trim_start = 3.0;
        j.trim_end = Some(10.5);
        let v: Vec<String> = j.args().unwrap().iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(v.iter().filter(|s| *s == "-ss").count(), 2);
        let t = v.iter().position(|s| s == "-t").unwrap();
        assert_eq!(v[t + 1], "7.500");
    }

    #[test]
    fn crop_and_scale_are_one_filter_chain() {
        let mut j = job(ExportFormat::Mp4);
        j.crop = Some(Crop { x: 10, y: 20, width: 640, height: 360 });
        j.scale_width = Some(1280);
        let v: Vec<String> = j.args().unwrap().iter().map(|s| s.to_string_lossy().into_owned()).collect();
        let i = v.iter().position(|s| s == "-vf").unwrap();
        assert_eq!(v[i + 1], "crop=640:360:10:20,scale=1280:-2");
    }

    #[test]
    fn gif_keeps_the_existing_palette_chain() {
        let v: Vec<String> = job(ExportFormat::Gif).args().unwrap().iter().map(|s| s.to_string_lossy().into_owned()).collect();
        let i = v.iter().position(|s| s == "-vf").unwrap();
        let filter = &v[i + 1];
        assert!(filter.contains("fps=15"));
        assert!(filter.contains("palettegen"));
        assert!(filter.contains("paletteuse"));
        assert!(v.contains(&"-an".to_string()));
    }

    #[test]
    fn rejects_bad_jobs_before_spawning() {
        let mut j = job(ExportFormat::Mp4);
        j.trim_end = Some(0.0);
        assert_eq!(j.validate(), Err(ExportError::TrimBackwards));
        j.trim_end = None;
        j.crop = Some(Crop { x: 0, y: 0, width: 641, height: 360 });
        assert_eq!(j.validate(), Err(ExportError::CropOddDimensions));
    }

    #[test]
    fn parses_progress_timestamps() {
        assert_eq!(parse_progress_line("out_time=00:00:03.45"), Progress::OutTimeMs(3450));
        assert_eq!(parse_progress_line("frame=42"), Progress::Frame(42));
        assert_eq!(parse_progress_line("junk"), Progress::Other);
    }
}

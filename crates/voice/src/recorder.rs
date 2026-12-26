//! Native zero-overhead voice & Go Live audio recorder + 30-second rolling clip buffer.
//!
//! Taps the 20 ms (960-sample, 48 kHz mono) voice + watched Go Live mix directly
//! inside `transport.rs` using `try_lock()` and a bounded background writer channel so
//! the real-time voice loop never blocks on disk I/O.
//!
//! On macOS, finished recordings and clips are automatically transcoded to compact
//! `.m4a` (AAC 192 kbps) via the built-in `/usr/bin/afconvert` tool, falling back
//! gracefully to `.wav` if conversion is unavailable.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const SAMPLE_RATE: u32 = 48_000;
const FRAME_SAMPLES: usize = 960; // 20 ms @ 48 kHz
const CLIP_MAX_FRAMES: usize = 1_500; // 30.0 seconds @ 50 frames/sec

#[derive(Clone, Copy, Debug, Default)]
pub struct RecorderStatus {
    pub recording: bool,
    pub elapsed_secs: u64,
    pub clip_secs: f32,
}

struct ActiveRecording {
    tx: SyncSender<[i16; FRAME_SAMPLES]>,
    started_at: Instant,
    wav_path: PathBuf,
}

struct RecorderState {
    ring: VecDeque<[i16; FRAME_SAMPLES]>,
    active: Option<ActiveRecording>,
    notifications: VecDeque<Result<PathBuf, String>>,
}

impl Default for RecorderState {
    fn default() -> Self {
        Self {
            ring: VecDeque::with_capacity(CLIP_MAX_FRAMES),
            active: None,
            notifications: VecDeque::new(),
        }
    }
}

static STATE: OnceLock<Mutex<RecorderState>> = OnceLock::new();

fn state() -> &'static Mutex<RecorderState> {
    STATE.get_or_init(|| Mutex::new(RecorderState::default()))
}

fn push_notification(res: Result<PathBuf, String>) {
    if let Ok(mut s) = state().lock() {
        s.notifications.push_back(res);
    }
}

/// Called every 20 ms from the voice transport loop. Never blocks.
pub(crate) fn feed(local: Option<&[f32; FRAME_SAMPLES]>, remote: Option<&[f32; FRAME_SAMPLES]>) {
    let mut pcm = [0i16; FRAME_SAMPLES];
    for i in 0..FRAME_SAMPLES {
        let m = local.map_or(0.0, |f| if f[i].is_finite() { f[i] } else { 0.0 });
        let r = remote.map_or(0.0, |f| if f[i].is_finite() { f[i] } else { 0.0 });
        let sum = m + r;
        let shaped = if sum.abs() > 0.95 { sum.tanh() } else { sum };
        pcm[i] = (shaped.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    }

    let Ok(mut s) = state().try_lock() else {
        return;
    };
    if s.ring.len() >= CLIP_MAX_FRAMES {
        s.ring.pop_front();
    }
    s.ring.push_back(pcm);
    if let Some(active) = s.active.as_ref() {
        let _ = active.tx.try_send(pcm);
    }
}

/// Clear the rolling 30s ring buffer (called when disconnecting from a call).
pub fn clear_buffer() {
    if let Ok(mut s) = state().lock() {
        s.ring.clear();
    }
}

pub fn status() -> RecorderStatus {
    let Ok(s) = state().lock() else {
        return RecorderStatus::default();
    };
    let (recording, elapsed_secs) = match &s.active {
        Some(a) => (true, a.started_at.elapsed().as_secs()),
        None => (false, 0),
    };
    RecorderStatus {
        recording,
        elapsed_secs,
        clip_secs: s.ring.len() as f32 * 0.02,
    }
}

pub fn take_notification() -> Option<Result<PathBuf, String>> {
    state().lock().ok()?.notifications.pop_front()
}

fn timestamp_slug() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Compact sortable UTC-ish or local-safe slug using civil breakdown without extra deps.
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02}_{h:02}-{m:02}-{s:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

fn sanitize_label(label: &str) -> String {
    let clean: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .take(28)
        .collect();
    let trimmed = clean.trim_matches('-');
    if trimmed.is_empty() {
        "call".to_string()
    } else {
        trimmed.to_string()
    }
}

fn write_wav_header<W: Write>(w: &mut W, data_bytes: u32) -> std::io::Result<()> {
    let channels: u16 = 1;
    let bits: u16 = 16;
    let byte_rate: u32 = SAMPLE_RATE * u32::from(channels) * u32::from(bits / 8);
    let block_align: u16 = channels * (bits / 8);
    w.write_all(b"RIFF")?;
    w.write_all(&(36u32.saturating_add(data_bytes)).to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&SAMPLE_RATE.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&bits.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}

/// Convert `.wav` to `.m4a` (AAC 192 kbps) via macOS's built-in `afconvert`.
/// Returns the final saved path (`.m4a` on success, or the original `.wav` fallback).
fn finalize_audio(wav_path: PathBuf) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let m4a_path = wav_path.with_extension("m4a");
        let ok = std::process::Command::new("/usr/bin/afconvert")
            .args(["-f", "m4af", "-d", "aac", "-b", "192000"])
            .arg(&wav_path)
            .arg(&m4a_path)
            .status()
            .is_ok_and(|st| st.success());
        if ok && m4a_path.metadata().is_ok_and(|m| m.len() > 0) {
            let _ = std::fs::remove_file(&wav_path);
            return m4a_path;
        }
    }
    wav_path
}

/// Start live continuous recording of the call & watched stream audio to `dir`.
pub fn start_recording(dir: PathBuf, label: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create clips folder: {e}"))?;
    let mut s = state()
        .lock()
        .map_err(|_| "Recorder state unavailable".to_string())?;
    if s.active.is_some() {
        return Err("Already recording".to_string());
    }

    let stem = format!("recording-{}-{}", sanitize_label(label), timestamp_slug());
    let wav_path = dir.join(format!("{stem}.wav"));
    let mut file = File::create(&wav_path).map_err(|e| format!("Could not create file: {e}"))?;
    write_wav_header(&mut file, 0).map_err(|e| format!("Could not write WAV header: {e}"))?;

    let (tx, rx) = sync_channel::<[i16; FRAME_SAMPLES]>(256);
    let writer_path = wav_path.clone();
    std::thread::Builder::new()
        .name("rustcord-recorder".into())
        .spawn(move || {
            let mut writer = BufWriter::new(file);
            let mut total_bytes: u64 = 0;
            let mut buf = [0u8; FRAME_SAMPLES * 2];
            while let Ok(frame) = rx.recv() {
                for (i, sample) in frame.iter().enumerate() {
                    let b = sample.to_le_bytes();
                    buf[i * 2] = b[0];
                    buf[i * 2 + 1] = b[1];
                }
                if writer.write_all(&buf).is_ok() {
                    total_bytes += buf.len() as u64;
                }
            }
            let _ = writer.flush();
            if let Ok(mut f) = writer.into_inner() {
                let data_u32 = total_bytes.min(u32::MAX as u64) as u32;
                let _ = f.seek(SeekFrom::Start(0));
                let _ = write_wav_header(&mut f, data_u32);
                let _ = f.flush();
            }
            let final_path = finalize_audio(writer_path);
            push_notification(Ok(final_path));
        })
        .map_err(|e| format!("Could not start recorder thread: {e}"))?;

    s.active = Some(ActiveRecording {
        tx,
        started_at: Instant::now(),
        wav_path: wav_path.clone(),
    });
    Ok(wav_path)
}

/// Stop live recording; background thread finalizes WAV and converts to `.m4a`.
pub fn stop_recording() -> bool {
    let Ok(mut s) = state().lock() else {
        return false;
    };
    if let Some(active) = s.active.take() {
        let _ = active.wav_path;
        drop(active.tx);
        true
    } else {
        false
    }
}

/// Save up to the last 30 seconds of voice & Go Live audio immediately.
pub fn save_clip(dir: PathBuf, label: &str) -> Result<f32, String> {
    let frames: Vec<[i16; FRAME_SAMPLES]> = {
        let s = state()
            .lock()
            .map_err(|_| "Recorder state unavailable".to_string())?;
        if s.ring.is_empty() {
            return Err("No call audio buffered yet.".to_string());
        }
        s.ring.iter().copied().collect()
    };

    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create clips folder: {e}"))?;
    let secs = frames.len() as f32 * 0.02;
    let stem = format!("clip-{}-{}", sanitize_label(label), timestamp_slug());
    let wav_path = dir.join(format!("{stem}.wav"));

    std::thread::Builder::new()
        .name("rustcord-clip-save".into())
        .spawn(move || {
            let res = write_clip_file(&wav_path, &frames).map(|()| finalize_audio(wav_path));
            push_notification(res);
        })
        .map_err(|e| format!("Could not start clip writer: {e}"))?;

    Ok(secs)
}

fn write_clip_file(path: &Path, frames: &[[i16; FRAME_SAMPLES]]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("Could not create clip file: {e}"))?;
    let mut writer = BufWriter::new(file);
    let data_bytes = (frames.len() * FRAME_SAMPLES * 2).min(u32::MAX as usize) as u32;
    write_wav_header(&mut writer, data_bytes).map_err(|e| e.to_string())?;
    let mut buf = [0u8; FRAME_SAMPLES * 2];
    for frame in frames {
        for (i, sample) in frame.iter().enumerate() {
            let b = sample.to_le_bytes();
            buf[i * 2] = b[0];
            buf[i * 2 + 1] = b[1];
        }
        writer.write_all(&buf).map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(())
}

//! Local, opt-in subtitle alignment. Decode the selected streams only. No
//! recognition service, temporary audio file or transcript is involved.
use crate::webvtt::{self, Cue};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const SAMPLE_RATE: usize = 8_000;
const BIN_MS: usize = 40;
const BIN: usize = SAMPLE_RATE * BIN_MS / 1000;
const WINDOW: usize = 100;
const LAG: isize = (12_000 / BIN_MS) as isize;

#[derive(Clone)]
pub struct Source {
    pub path: String,
    /// The absolute FFmpeg stream index from the current native player.
    pub index: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum AnalysisError {
    #[error("Choose a text subtitle and a seekable video.")]
    Source,
    #[error("Could not read the selected track. Try a local subtitle file.")]
    Decode,
    #[error("The selected subtitle is too large.")]
    Limit,
    #[error("Reading the tracks took too long.")]
    Timeout,
    #[error("No clear match. Try a scene with more dialogue.")]
    Uncertain,
}

type Result<T> = std::result::Result<T, AnalysisError>;

impl Source {
    fn input(&self, start: Option<usize>) -> Result<Command> {
        let mut cmd = Command::new(crate::tool_path("ffmpeg"));
        cmd.args(["-nostdin", "-v", "error", "-threads", "1"]);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        if std::path::Path::new(&self.path).is_absolute() {
            cmd.args(["-protocol_whitelist", "file"]);
        } else if self.path.starts_with("http://") || self.path.starts_with("https://") {
            cmd.args([
                "-protocol_whitelist",
                "http,https,tcp,tls",
                "-rw_timeout",
                "8000000",
            ]);
        } else {
            return Err(AnalysisError::Source);
        }
        // Never follow external playlists or use one file as an instruction
        // to open another. These are the formats we can sample independently.
        cmd.args(["-format_whitelist",
            "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,avi,mpeg,mpegts,flv,ogg,asf,mp3,flac,wav,aac,ac3,srt,webvtt,ass,microdvd,subviewer"]);
        if let Some(from) = start {
            if from > 0 {
                cmd.arg("-ss").arg(from.to_string());
            }
            cmd.arg("-t").arg(WINDOW.to_string());
        }
        cmd.arg("-i").arg(&self.path);
        if start.is_some() {
            cmd.arg("-t").arg(WINDOW.to_string());
        }
        cmd.args(["-map_metadata", "-1", "-map_chapters", "-1"]);
        Ok(cmd)
    }

    async fn audio(&self, from: usize) -> Result<Vec<f32>> {
        let mut cmd = self.input(Some(from))?;
        cmd.arg("-map")
            .arg(
                self.index
                    .map_or_else(|| "0:a:0".into(), |i| format!("0:{i}")),
            )
            .args([
                "-vn",
                "-sn",
                "-dn",
                "-ac",
                "1",
                "-ar",
                "8000",
                "-c:a",
                "pcm_s16le",
                "-f",
                "s16le",
                "pipe:1",
            ]);
        let pcm = read(cmd, (WINDOW + 1) * SAMPLE_RATE * 2).await?;
        Ok(activity(&pcm))
    }

    /// Whole track for an explicitly requested translation, or just a
    /// short, zero-based scene to compare against the matching audio.
    pub async fn cues(&self, from: Option<usize>) -> Result<Vec<Cue>> {
        let mut cmd = self.input(from)?;
        // A cue can straddle the input seek. Discard its negative start
        // instead of letting the muxer shift *all* later cues forward.
        cmd.args(["-ss", "0"]);
        cmd.arg("-map")
            .arg(
                self.index
                    .map_or_else(|| "0:s:0".into(), |i| format!("0:{i}")),
            )
            .args([
                "-vn", "-an", "-dn", "-c:s", "webvtt", "-f", "webvtt", "pipe:1",
            ]);
        let bytes = read(cmd, 4 * 1024 * 1024).await?;
        let cues = webvtt::cues(&bytes);
        if cues.is_empty() {
            return Err(AnalysisError::Decode);
        }
        if cues.len() > 6000 {
            return Err(AnalysisError::Limit);
        }
        Ok(cues)
    }
}

async fn read(mut cmd: Command, limit: usize) -> Result<Vec<u8>> {
    cmd.kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null());
    let mut child = tokio::task::spawn_blocking(move || crate::spawn(&mut cmd))
        .await
        .map_err(|_| AnalysisError::Decode)?
        .map_err(|_| AnalysisError::Decode)?;
    let mut bytes = vec![];
    child
        .stdout
        .take()
        .ok_or(AnalysisError::Decode)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| AnalysisError::Decode)?;
    if bytes.len() > limit {
        return Err(AnalysisError::Limit);
    }
    if !child.wait().await.is_ok_and(|status| status.success()) {
        return Err(AnalysisError::Decode);
    }
    Ok(bytes)
}

/// Suppress bass and normalise log energy to the scene. Clipping the high
/// tail prevents a loud effect from dominating a passage of quiet speech.
fn activity(pcm: &[u8]) -> Vec<f32> {
    let (mut low, mut band) = (0_f32, 0_f32);
    let mut envelope: Vec<f32> = pcm
        .as_chunks::<{ 2 * BIN }>()
        .0
        .iter()
        .map(|samples| {
            let mut power = 0_f32;
            for pair in samples.as_chunks::<2>().0 {
                let x = i16::from_le_bytes([pair[0], pair[1]]) as f32;
                low += 0.15 * (x - low);
                band += 0.83 * (x - low - band);
                power += band * band;
            }
            (power / BIN as f32 + 1.).log10()
        })
        .collect();
    if envelope.is_empty() {
        return envelope;
    }
    let mut sorted = envelope.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 6];
    let span = (sorted[sorted.len() * 9 / 10] - floor).max(0.5);
    for value in &mut envelope {
        *value = ((*value - floor) / span).clamp(0., 1.);
    }
    envelope
}

/// Normalised cross-correlation with the *same* centre of the audio
/// window at every offset. A shifted cue can enter or leave either edge.
fn compare(voice: &[f32], cues: &[Cue]) -> Result<i64> {
    let n = voice.len();
    let margin = ((n / 5) as isize).min(LAG);
    if n < 20_000 / BIN_MS || cues.len() < 5 {
        return Err(AnalysisError::Uncertain);
    }
    let mut text = vec![false; n];
    for cue in cues {
        let start = (cue.start / BIN_MS as u64).min(n as u64) as usize;
        let end = (cue.end / BIN_MS as u64).min(n as u64) as usize;
        if let Some(range) = text.get_mut(start..end) {
            range.fill(true);
        }
    }
    let voice = &voice[margin as usize..n - margin as usize];
    let samples = voice.len() as f32;
    let mean = voice.iter().sum::<f32>() / samples;
    let centered: Vec<_> = voice.iter().map(|v| v - mean).collect();
    let variance = centered.iter().map(|v| v * v).sum::<f32>();
    if variance < 0.003 * samples {
        return Err(AnalysisError::Uncertain);
    }
    let mut scores = Vec::new();
    for lag in -margin..=margin {
        let start = (margin - lag) as usize;
        let mut on = 0.;
        let mut dot = 0.;
        for (&cue, &v) in text[start..start + voice.len()].iter().zip(&centered) {
            if cue {
                on += 1.;
                dot += v;
            }
        }
        if on < 0.05 * samples || on > 0.95 * samples {
            continue;
        }
        let score = dot / (variance * on * (1. - on / samples)).sqrt();
        scores.push((lag, score));
    }
    let &(lag, best) = scores
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or(AnalysisError::Uncertain)?;
    // Reject a search boundary, repeated patterns, noise and flat music.
    let other = scores
        .iter()
        .filter(|(i, _)| (i - lag).abs() >= 20)
        .map(|s| s.1)
        .fold(-1., f32::max);
    if lag.abs() == margin || best < 0.25 || best - other < 0.055 {
        return Err(AnalysisError::Uncertain);
    }
    Ok(lag as i64 * BIN_MS as i64)
}

/// Absolute subtitle delay in milliseconds. Input seeks avoid playing
/// through the preceding part of a long file.
pub async fn suggest(
    audio: &Source,
    subtitles: &Source,
    position: f64,
    duration: Option<f64>,
) -> Result<i64> {
    let last = (duration.unwrap_or(f64::MAX) - WINDOW as f64).max(0.);
    let from = (position - 35.).clamp(0., last) as usize;
    tokio::time::timeout(Duration::from_secs(30), async {
        let (voice, text) = tokio::try_join!(audio.audio(from), subtitles.cues(Some(from)))?;
        compare(&voice, &text)
    })
    .await
    .map_err(|_| AnalysisError::Timeout)?
}

#[cfg(test)]
mod tests;

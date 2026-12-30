use super::*;

#[test]
fn rejects_silence_repeating_patterns_missing_dialogue_and_non_media_protocols() {
    let repeated: Vec<_> = (0..20)
        .map(|i| Cue {
            start: i * 5000,
            end: i * 5000 + 2000,
            text: "test".into(),
        })
        .collect();
    let periodic: Vec<_> = (0..2500)
        .map(|i| if i % 125 < 50 { 1. } else { 0. })
        .collect();
    assert!(matches!(
        compare(&periodic, &repeated),
        Err(AnalysisError::Uncertain)
    ));
    assert!(compare(&vec![0.4; 2500], &repeated).is_err());
    assert!(compare(&periodic, &repeated[..2]).is_err());
    for path in ["pipe:0", "concat:one|two", "relative.srt", "-i"] {
        assert!(
            Source {
                path: path.into(),
                index: None
            }
            .input(None)
            .is_err()
        );
    }
}

#[tokio::test]
async fn recognises_early_and_late_tracks_mid_episode_with_real_ffmpeg() {
    let dir = tempfile::tempdir().unwrap();
    let samples = dir.path().join("voice.raw");
    let mut pcm = vec![0_u8; 190 * SAMPLE_RATE * 2];
    let speech = [
        (87, 89),
        (92, 95),
        (99, 100),
        (102, 105),
        (110, 111),
        (114, 118),
        (119, 121),
        (126, 128),
        (131, 133),
        (134, 136),
        (144, 146),
        (150, 154),
        (156, 157),
        (161, 164),
        (167, 168),
        (173, 175),
    ];
    for (a, b) in speech {
        for i in a * SAMPLE_RATE..b * SAMPLE_RATE {
            let value = (6000. * (i as f64 * 0.4).sin()) as i16;
            pcm[i * 2..i * 2 + 2].copy_from_slice(&value.to_le_bytes());
        }
    }
    std::fs::write(&samples, pcm).unwrap();
    for offset in [-1640_i64, 3280] {
        let path = dir.path().join(format!("test-{offset}.srt"));
        let stamp = |s: usize| {
            let ms = s as i64 * 1000 - offset;
            format!(
                "00:{:02}:{:02},{:03}",
                ms / 60000,
                ms / 1000 % 60,
                ms % 1000
            )
        };
        let mut srt = String::new();
        for (i, (a, b)) in speech.iter().enumerate() {
            srt.push_str(&format!(
                "{}\n{} --> {}\nSample {}\n\n",
                i + 1,
                stamp(*a),
                stamp(*b),
                i + 1
            ));
        }
        std::fs::write(&path, srt).unwrap();
        let mkv = dir.path().join(format!("media-{offset}.mkv"));
        assert!(
            std::process::Command::new(crate::tool_path("ffmpeg"))
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "s16le",
                    "-ar",
                    "8000",
                    "-ac",
                    "1",
                    "-i"
                ])
                .arg(&samples)
                .arg("-i")
                .arg(&path)
                .args(["-c:a", "flac", "-c:s", "srt"])
                .arg(&mkv)
                .status()
                .unwrap()
                .success()
        );
        let audio = Source {
            path: mkv.to_string_lossy().into(),
            index: Some(0),
        };
        let text = Source {
            path: audio.path.clone(),
            index: Some(1),
        };
        let external = Source {
            path: path.to_string_lossy().into(),
            index: None,
        };
        for source in [text, external] {
            let cues = source.cues(None).await.unwrap();
            assert_eq!(cues.len(), speech.len());
            assert_eq!(cues[0].start, (87_000 - offset) as u64);
            let delay = suggest(&audio, &source, 120., Some(190.)).await.unwrap();
            assert!(
                (delay - offset).abs() <= 40,
                "expected {offset}, found {delay} for {:?}",
                source.index
            );
        }
    }
}

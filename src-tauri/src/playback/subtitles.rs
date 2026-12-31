//! Capture the exact native session before slow subtitle work. A location
//! alone is not enough when the user has replaced the source or pressed replay.
use super::{Inner, PlaybackService};
use crate::{AppState, CommandError, CommandResult};
use kinora_playback::{PlaybackSnapshot, Player};
use serde::Deserialize;
use std::sync::Weak;

#[derive(Deserialize)]
pub struct SubtitleSelection {
    pub location: String,
    pub secondary: bool,
}

pub struct Target {
    owner: Weak<()>,
    pub selection: SubtitleSelection,
    pub snapshot: PlaybackSnapshot,
}

fn changed() -> CommandError {
    CommandError::Playback("Playback or the selected track changed. Try again.".into())
}

fn active<'a>(
    inner: &'a Inner,
    location: &str,
) -> CommandResult<(&'a Player, PlaybackSnapshot, Weak<()>)> {
    let owner = inner
        .session
        .as_ref()
        .filter(|s| s.location == location && !s.handed_off)
        .ok_or_else(changed)?;
    let player = inner
        .player
        .as_ref()
        .filter(|p| p.is_alive())
        .ok_or_else(changed)?;
    let snapshot = player.snapshot();
    if inner.cast.is_some()
        || snapshot.idle
        || snapshot.checking_resume
        || snapshot.location.as_deref() != Some(location)
    {
        return Err(changed());
    }
    Ok((player, snapshot, std::sync::Arc::downgrade(&owner.identity)))
}

impl PlaybackService {
    pub fn subtitle_target(&self, selection: SubtitleSelection) -> CommandResult<Target> {
        let (_, snapshot, owner) = active(&self.lock(), &selection.location)?;
        if selection.secondary && snapshot.subtitle_track.is_none() {
            return Err(CommandError::Invalid(
                "Choose a primary subtitle first.".into(),
            ));
        }
        Ok(Target {
            owner,
            selection,
            snapshot,
        })
    }

    fn check_target<'a>(inner: &'a Inner, target: &Target) -> CommandResult<&'a Player> {
        let (player, current, owner) = active(inner, &target.selection.location)?;
        let before = &target.snapshot;
        if !owner.ptr_eq(&target.owner)
            || before.subtitle_track != current.subtitle_track
            || before.secondary_subtitle_track != current.secondary_subtitle_track
            || before.audio_track != current.audio_track
        {
            return Err(changed());
        }
        Ok(player)
    }

    pub async fn attach_subtitle(
        &self,
        state: &AppState,
        target: &Target,
        path: &str,
    ) -> CommandResult<()> {
        {
            let inner = self.lock();
            Self::check_target(&inner, target)?
                .add_subtitle_as(path, target.selection.secondary)
                .map_err(|e| CommandError::Playback(e.to_string()))?;
        }
        state
            .db
            .remember_stream_subtitle(&target.selection.location, path)
            .await?;
        Ok(())
    }
}

/// Resolve track paths in the native process. The WebView supplies a queue
/// key and selected IDs, never a path for FFmpeg or a stream credential.
impl PlaybackService {
    pub fn subtitle_source(
        &self,
        target: &Target,
        audio: bool,
    ) -> CommandResult<kinora_media::caption_sync::Source> {
        use kinora_playback::TrackKind;
        let inner = self.lock();
        Self::check_target(&inner, target)?;
        let state = &target.snapshot;
        let (kind, id) = if audio {
            (TrackKind::Audio, state.audio_track)
        } else {
            (TrackKind::Subtitle, state.subtitle_track)
        };
        let track = state
            .tracks
            .iter()
            .find(|t| t.kind == kind && Some(t.id) == id)
            .ok_or_else(|| {
                CommandError::Invalid("Select a subtitle and an audio track first.".into())
            })?;
        if !audio
            && track
                .codec
                .as_deref()
                .is_some_and(kinora_cast::bitmap_subtitle)
        {
            return Err(CommandError::Invalid(
                "Choose text subtitles instead of a picture track.".into(),
            ));
        }
        let (path, index) = if track.external {
            let path = track
                .external_filename
                .as_ref()
                .filter(|s| std::path::Path::new(s).is_absolute())
                .ok_or_else(|| CommandError::Invalid("Choose a local subtitle file.".into()))?;
            (path.clone(), None)
        } else {
            if inner.transcoded.is_some() {
                return Err(CommandError::Invalid(
                    "Choose the original video for audio analysis.".into(),
                ));
            }
            let (_, source) = inner
                .source
                .as_ref()
                .filter(|(key, _)| key == &target.selection.location)
                .ok_or_else(changed)?;
            let index = track
                .ff_index
                .ok_or_else(|| CommandError::Invalid("This track has no file index.".into()))?;
            (source.url().to_string(), Some(index))
        };
        Ok(kinora_media::caption_sync::Source { path, index })
    }

    pub fn verify_subtitle_target(&self, target: &Target) -> CommandResult<()> {
        Self::check_target(&self.lock(), target).map(|_| ())
    }
}

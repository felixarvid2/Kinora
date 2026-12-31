//! Capability negotiation for local TV playback. The device layer must
//! independently verify the actual window before enabling an HDR target.

use crate::PlaybackSnapshot;
use kinora_core::settings::PlaybackSettings;

/// Reported by Android for the active display and audio route. An unknown
/// value (including no channel information) is never treated as surround.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub channels: u8,
    pub ten_bit: bool,
    pub pq: bool,
    pub hlg: bool,
    pub nits: u32,
}

impl Capabilities {
    pub fn allowed(mut self, prefs: &PlaybackSettings) -> Self {
        self.ten_bit &= prefs.tv_match_hdr;
        if !prefs.tv_surround {
            self.channels = 2;
        }
        self
    }

    /// Retain the source mix if the device can play it. Allow downmixing.
    pub fn layout(self) -> &'static str {
        match self.channels {
            8 => "7.1,5.1,stereo",
            6 => "5.1,stereo",
            _ => "stereo",
        }
    }

    pub fn hdr(self) -> bool {
        self.ten_bit && (self.pq || self.hlg)
    }

    pub fn target(self, source: Video) -> Target {
        let trc = match source.transfer {
            Transfer::Pq if self.ten_bit && self.pq => Transfer::Pq,
            Transfer::Hlg if self.ten_bit && self.hlg => Transfer::Hlg,
            _ => return Target::default(),
        };
        Target {
            transfer: trc,
            nits: (203..=10_000).contains(&self.nits).then_some(self.nits),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transfer {
    #[default]
    Sdr,
    Pq,
    Hlg,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub transfer: Transfer,
    pub nits: Option<u32>,
}

/// Keep a paused HDR picture in HDR, but release the refresh rate hint.
/// Represent rates in millihertz to preserve e.g. 24000/1001 without
/// reconfiguring SurfaceFlinger for tiny fluctuations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Video {
    pub millihertz: u32,
    pub transfer: Transfer,
}

impl From<&PlaybackSnapshot> for Video {
    fn from(s: &PlaybackSnapshot) -> Self {
        if s.idle || !s.has_video || s.location.is_none() || s.cast_device.is_some() {
            return Self::default();
        }
        let transfer = match s.transfer.as_deref() {
            Some("pq" | "smpte2084") => Transfer::Pq,
            Some("hlg" | "arib-std-b67") => Transfer::Hlg,
            _ => Transfer::Sdr,
        };
        let millihertz = s
            .container_fps
            .filter(|_| !s.paused && !s.checking_resume)
            .map(|fps| fps * s.speed)
            .filter(|fps| (1.0..=240.0).contains(fps))
            .map_or(0, |fps| (fps * 1000.0).round() as u32);
        Self {
            millihertz,
            transfer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PlayerConfig, VideoSurface};
    use kinora_core::AppSettings;

    fn movie() -> PlaybackSnapshot {
        PlaybackSnapshot {
            location: Some("/movie.mkv".into()),
            has_video: true,
            container_fps: Some(24_000.0 / 1001.0),
            speed: 1.0,
            transfer: Some("pq".into()),
            ..Default::default()
        }
    }

    #[test]
    fn use_film_cadence_at_playback_speed_only_for_moving_local_video() {
        let mut s = movie();
        assert_eq!(Video::from(&s).millihertz, 23976);
        s.speed = 1.25;
        assert_eq!(Video::from(&s).millihertz, 29970);
        s.paused = true;
        assert_eq!(
            Video::from(&s),
            Video {
                millihertz: 0,
                transfer: Transfer::Pq
            }
        );
        s.paused = false;
        s.cast_device = Some("TV".into());
        assert_eq!(Video::from(&s), Video::default());
        s.cast_device = None;
        for fps in [0., f64::NAN, f64::INFINITY, -25., 450.] {
            s.container_fps = Some(fps);
            assert_eq!(Video::from(&s).millihertz, 0);
        }
        s.idle = true;
        assert_eq!(Video::from(&s), Video::default());
    }

    #[test]
    fn only_a_matching_display_and_ten_bit_output_enable_hdr() {
        let caps = Capabilities {
            ten_bit: true,
            pq: true,
            nits: 750,
            channels: 8,
            hlg: false,
        };
        let mut source = Video::from(&movie());
        assert_eq!(
            caps.target(source),
            Target {
                transfer: Transfer::Pq,
                nits: Some(750)
            }
        );
        let sdr = Capabilities {
            ten_bit: false,
            ..caps
        };
        assert_eq!(sdr.target(source), Target::default());
        source.transfer = Transfer::Hlg;
        assert_eq!(caps.target(source), Target::default());
        let hlg = Capabilities {
            hlg: true,
            nits: 0,
            ..caps
        };
        assert_eq!(
            hlg.target(source),
            Target {
                transfer: Transfer::Hlg,
                nits: None
            }
        );
        assert_eq!(hlg.target(Video::default()), Target::default());
        let prefs = PlaybackSettings {
            tv_match_hdr: false,
            tv_surround: false,
            ..Default::default()
        };
        assert_eq!(hlg.allowed(&prefs).target(source), Target::default());
        assert_eq!(caps.allowed(&prefs).layout(), "stereo");
        assert_eq!(Capabilities::default().layout(), "stereo");
    }

    #[test]
    fn negotiate_layout_and_egl_only_on_tv_surfaces() {
        let config = |surface, channels, ten_bit| {
            let mut c =
                PlayerConfig::from_settings(&AppSettings::default(), surface, "/tmp".into());
            c.tv = Some(Capabilities {
                channels,
                ten_bit,
                pq: true,
                ..Default::default()
            });
            c.mpv_options()
                .into_iter()
                .collect::<std::collections::HashMap<_, _>>()
        };
        let hdr = config(VideoSurface::Attached, 8, true);
        assert_eq!(hdr["audio-channels"], "7.1,5.1,stereo");
        assert_eq!(hdr["egl-output-format"], "rgb10_a2");
        let sdr = config(VideoSurface::Attached, 6, false);
        assert_eq!(sdr["audio-channels"], "5.1,stereo");
        assert!(!sdr.contains_key("egl-output-format"));
        assert!(!config(VideoSurface::Headless, 8, true).contains_key("audio-channels"));
    }
}

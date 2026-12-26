//! libmpv's software render API writes directly into a Cairo RGB24 surface.
//! No GL context sharing with WebKit and no compositor-specific window IDs.
use std::{ptr, sync::Arc};

use libmpv2::Mpv;
use libmpv2_sys::{self as sys, mpv_render_param as Param};
use sys::{
    mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE as API,
    mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME as BLOCK,
    mpv_render_param_type_MPV_RENDER_PARAM_SW_FORMAT as FORMAT,
    mpv_render_param_type_MPV_RENDER_PARAM_SW_POINTER as PIXELS,
    mpv_render_param_type_MPV_RENDER_PARAM_SW_SIZE as SIZE,
    mpv_render_param_type_MPV_RENDER_PARAM_SW_STRIDE as STRIDE,
};

use crate::{PlaybackError, PlaybackResult, error::describe};

const END: Param = Param {
    type_: 0,
    data: ptr::null_mut(),
};

/// A single consumer (the GTK frame clock) renders the most recent frame.
pub struct Renderer {
    ctx: *mut sys::mpv_render_context,
    _owner: Arc<Mpv>,
}

// SAFETY: The software API has no thread-affine GPU state. Every render call
// needs exclusive access, and the mpv handle outlives context destruction.
unsafe impl Send for Renderer {}

impl Renderer {
    pub(crate) fn new(mpv: Arc<Mpv>) -> PlaybackResult<Self> {
        let mut ctx = ptr::null_mut();
        let mut params = [
            Param {
                type_: API,
                data: c"sw".as_ptr().cast_mut().cast(),
            },
            END,
        ];
        // SAFETY: live player, writable output pointer, terminated parameter list.
        let code = unsafe {
            sys::mpv_render_context_create(&mut ctx, mpv.ctx.as_ptr(), params.as_mut_ptr())
        };
        if code < 0 {
            return Err(PlaybackError::Init(describe(&libmpv2::Error::Raw(code))));
        }
        Ok(Self { ctx, _owner: mpv })
    }

    /// Poll at display refresh rate while visible. Advanced control is off,
    /// so mpv can keep playing even while the widget is hidden.
    pub fn frame_pending(&mut self) -> bool {
        // SAFETY: exclusive access to a live software render context.
        let flags = unsafe { sys::mpv_render_context_update(self.ctx) };
        flags & u64::from(sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME) != 0
    }

    /// Paint a native-endian RGB24 buffer (32 bits per pixel including padding).
    pub fn paint(
        &mut self,
        width: i32,
        height: i32,
        mut stride: usize,
        pixels: &mut [u8],
    ) -> PlaybackResult<()> {
        if width <= 0
            || height <= 0
            || stride / 4 < width as usize
            || !stride.is_multiple_of(4)
            || !pixels.as_ptr().cast::<u32>().is_aligned()
            || pixels.len() / stride < height as usize
        {
            return Err(PlaybackError::Invalid("invalid RGB surface".into()));
        }
        let mut size = [width, height];
        let format = if cfg!(target_endian = "little") {
            c"bgr0"
        } else {
            c"0rgb"
        };
        let mut block = 0i32;
        let mut params = [
            Param {
                type_: SIZE,
                data: size.as_mut_ptr().cast(),
            },
            Param {
                type_: FORMAT,
                data: format.as_ptr().cast_mut().cast(),
            },
            Param {
                type_: STRIDE,
                data: (&raw mut stride).cast(),
            },
            Param {
                type_: PIXELS,
                data: pixels.as_mut_ptr().cast(),
            },
            Param {
                type_: BLOCK,
                data: (&raw mut block).cast(),
            },
            END,
        ];
        // SAFETY: alignment, stride and capacity checked above. All pointers
        // live for the entire synchronous call. GTK handles presentation timing.
        let code = unsafe { sys::mpv_render_context_render(self.ctx, params.as_mut_ptr()) };
        if code < 0 {
            return Err(PlaybackError::Command {
                command: "render".into(),
                message: describe(&libmpv2::Error::Raw(code)),
            });
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // SAFETY: sole owner, released before _owner.
        unsafe { sys::mpv_render_context_free(self.ctx) };
    }
}

#[cfg(test)]
mod tests {
    use crate::{LoadOptions, Player, PlayerConfig, VideoSurface};
    use std::time::{Duration, Instant};

    #[test]
    fn embedded_video_renders_real_frames_and_releases_the_player() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("white.y4m");
        let mut bytes = b"YUV4MPEG2 W32 H32 F10:1 Ip A1:1 C420jpeg\n".to_vec();
        for _ in 0..30 {
            bytes.extend_from_slice(b"FRAME\n");
            bytes.extend_from_slice(&[235; 1024]);
            bytes.extend_from_slice(&[128; 512]);
        }
        std::fs::write(&clip, bytes).unwrap();
        let mut config = PlayerConfig::headless(dir.path().into());
        config.surface = VideoSurface::Wayland;
        let opts = config.mpv_options();
        assert!(
            !opts
                .iter()
                .any(|(k, _)| matches!(*k, "wid" | "gpu-context"))
        );
        let player = Player::new(config, |_| {}).unwrap();
        let source = player.renderer().unwrap();
        player
            .load(clip.to_str().unwrap(), LoadOptions::default())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buffer = vec![0u8; 64 * 64 * 4];
        let mut frames = 0;
        while frames < 2 {
            assert!(Instant::now() < deadline, "no consecutive white frames");
            std::thread::sleep(Duration::from_millis(10));
            let handle = source.upgrade().unwrap();
            let mut renderer = handle.lock().unwrap();
            if !renderer.frame_pending() {
                continue;
            }
            let size = 32 + frames * 32;
            assert!(renderer.paint(size, size, 256, &mut buffer[..20]).is_err());
            buffer.fill(0);
            renderer.paint(size, size, 256, &mut buffer).unwrap();
            let center = size as usize / 2 * (256 + 4);
            if buffer[center + 1] > 200 && buffer[center + 2] > 200 {
                frames += 1;
            }
        }
        drop(player);
        assert!(source.upgrade().is_none());
    }
}

//! A picture of what plays, written without mpv's own image encoder: the
//! libmpv for Android is built without any.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use libmpv2::Mpv;
use libmpv2_sys as sys;

use crate::error::{PlaybackError, PlaybackResult, describe};

/// Frees what mpv answered, however the reading ends.
struct Answer(sys::mpv_node);

impl Drop for Answer {
    fn drop(&mut self) {
        // SAFETY: filled in by mpv, and freed only here.
        unsafe { sys::mpv_free_node_contents(&mut self.0) };
    }
}

fn failed(message: impl Into<String>) -> PlaybackError {
    PlaybackError::Command {
        command: "screenshot-raw".into(),
        message: message.into(),
    }
}

/// Save the frame on screen as a PNG; `what` is `video` or `subtitles`.
pub(crate) fn save(mpv: &Mpv, what: &str, path: &Path) -> PlaybackResult<()> {
    let args = ["screenshot-raw", what].map(|a| CString::new(a).expect("no NUL in it"));
    let mut argv = [args[0].as_ptr(), args[1].as_ptr(), std::ptr::null()];
    // SAFETY: an all-zero node is MPV_FORMAT_NONE; mpv fills it in, and
    // `argv` is a NULL-terminated list that outlives the call.
    let mut answer = Answer(unsafe { std::mem::zeroed() });
    let code = unsafe { sys::mpv_command_ret(mpv.ctx.as_ptr(), argv.as_mut_ptr(), &mut answer.0) };
    if code < 0 {
        return Err(failed(describe(&libmpv2::Error::Raw(code))));
    }

    let (mut w, mut h, mut stride) = (0usize, 0usize, 0usize);
    let mut format = String::new();
    let mut data: &[u8] = &[];
    // SAFETY: the union field read is the one `format` names, and everything
    // it points to lives until `answer` is dropped.
    unsafe {
        if answer.0.format != sys::mpv_format_MPV_FORMAT_NODE_MAP {
            return Err(failed("no picture"));
        }
        let map = &*answer.0.u.list;
        for i in 0..map.num as usize {
            let key = CStr::from_ptr(*map.keys.add(i)).to_bytes();
            let value = &*map.values.add(i);
            match (key, value.format) {
                (b"w", sys::mpv_format_MPV_FORMAT_INT64) => w = value.u.int64.max(0) as usize,
                (b"h", sys::mpv_format_MPV_FORMAT_INT64) => h = value.u.int64.max(0) as usize,
                (b"stride", sys::mpv_format_MPV_FORMAT_INT64) => {
                    stride = value.u.int64.max(0) as usize;
                }
                (b"format", sys::mpv_format_MPV_FORMAT_STRING) => {
                    format = CStr::from_ptr(value.u.string).to_string_lossy().into();
                }
                (b"data", sys::mpv_format_MPV_FORMAT_BYTE_ARRAY) => {
                    let bytes = &*value.u.ba;
                    data = std::slice::from_raw_parts(bytes.data.cast(), bytes.size);
                }
                _ => {}
            }
        }
    }
    let rgb = to_rgb(data, &format, w, h, stride).ok_or_else(|| {
        failed(format!(
            "an unknown picture: {w}x{h}, {stride} bytes a row, {format}"
        ))
    })?;

    let write = || -> Result<(), Box<dyn std::error::Error>> {
        let mut png = png::Encoder::new(BufWriter::new(File::create(path)?), w as u32, h as u32);
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        let mut out = png.write_header()?;
        out.write_image_data(&rgb)?;
        Ok(out.finish()?)
    };
    write().map_err(|e| failed(e.to_string()))
}

/// Rows of `bgr0`, possibly padded, as packed RGB.
fn to_rgb(data: &[u8], format: &str, w: usize, h: usize, stride: usize) -> Option<Vec<u8>> {
    let fits = w > 0 && h > 0 && stride >= w.checked_mul(4)?;
    if format != "bgr0" || !fits || data.len() < stride.checked_mul(h)? {
        return None;
    }
    Some(
        data.chunks_exact(stride)
            .take(h)
            .flat_map(|row| row[..w * 4].as_chunks::<4>().0)
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::to_rgb;

    #[test]
    fn padding_is_left_out_and_colours_turned_round() {
        let data = [
            1, 2, 3, 0, 4, 5, 6, 0, 99, 99, 7, 8, 9, 0, 10, 11, 12, 0, 99, 99,
        ];
        assert_eq!(
            to_rgb(&data, "bgr0", 2, 2, 10).unwrap(),
            [3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]
        );
        assert_eq!(to_rgb(&data, "rgba64", 2, 2, 10), None);
        assert_eq!(to_rgb(&data, "bgr0", 2, 3, 10), None);
        assert_eq!(to_rgb(&data, "bgr0", 3, 1, 10), None);
        assert_eq!(to_rgb(&[], "bgr0", 0, 0, 0), None);
    }
}

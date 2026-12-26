//! On Linux the webview reports the visible video rectangle. X11 uses an
//! mpv child window and Wayland paints into Kinora's own GTK overlay.
//! Both disappear on navigation or while the user opens a menu or dialog.

// Elsewhere only the placement is worked out, and nothing reads it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::sync::Mutex;

use serde::Deserialize;

/// From the webview’s top-left, in CSS pixels on Linux or device pixels on Android.
#[cfg_attr(target_os = "android", derive(serde::Serialize))]
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// An area in device pixels, inside the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

/// `area` in device pixels at `scale`, clipped to a window of `inner`
/// device pixels; `None` when nothing of it is visible or it is malformed.
pub fn place(area: Area, scale: f64, inner: (u32, u32)) -> Option<Placement> {
    let nums = [area.x, area.y, area.width, area.height, scale];
    if nums.iter().any(|n| !n.is_finite()) || scale <= 0.0 {
        return None;
    }
    let (w, h) = (f64::from(inner.0), f64::from(inner.1));
    let left = (area.x * scale).round().clamp(0.0, w);
    let top = (area.y * scale).round().clamp(0.0, h);
    let right = ((area.x + area.width) * scale).round().clamp(0.0, w);
    let bottom = ((area.y + area.height) * scale).round().clamp(0.0, h);
    if right - left < 2.0 || bottom - top < 2.0 {
        return None;
    }
    // X11 geometry is 16-bit.
    let max = f64::from(i16::MAX);
    Some(Placement {
        x: left.min(max) as i16,
        y: top.min(max) as i16,
        width: (right - left).min(max) as u16,
        height: (bottom - top).min(max) as u16,
    })
}

#[derive(Default)]
struct State {
    #[cfg(target_os = "linux")]
    child: Option<x11::Child>,
    #[cfg(target_os = "linux")]
    wayland: Option<wayland::Overlay>,
    /// The last placement asked for, applied when the child is created.
    wanted: Option<Placement>,
}

/// The embedded video window, created when a player first needs it.
#[derive(Default)]
pub struct VideoArea {
    state: Mutex<State>,
}

impl VideoArea {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Show the video at `placement`, or hide it.
    pub fn set(&self, placement: Option<Placement>) {
        let mut state = self.lock();
        state.wanted = placement;
        #[cfg(target_os = "linux")]
        if let Some(overlay) = &state.wayland {
            overlay.place(placement);
        }
        #[cfg(target_os = "linux")]
        if let Some(child) = state.child.as_mut()
            && let Err(e) = child.place(placement)
        {
            tracing::warn!("could not move the video window: {e}");
        }
    }

    #[cfg(target_os = "linux")]
    pub fn is_wayland(&self) -> bool {
        self.lock().wayland.is_some()
    }

    #[cfg(target_os = "linux")]
    pub fn connect_player(&self, player: &kinora_playback::Player) {
        let state = self.lock();
        if let Some(overlay) = &state.wayland {
            overlay.connect(player.renderer(), state.wanted);
        }
    }

    /// The X11 window id mpv should draw into, inside the X11 window
    /// `parent`, creating it the first time.
    #[cfg(target_os = "linux")]
    pub fn window_in(&self, parent: u32) -> Option<u32> {
        let mut state = self.lock();
        if state.child.is_none() {
            match x11::Child::new(parent) {
                Ok(mut child) => {
                    if let Err(e) = child.place(state.wanted) {
                        tracing::warn!("could not place the video window: {e}");
                    }
                    state.child = Some(child);
                }
                Err(e) => {
                    tracing::warn!("no embedded video window: {e}");
                    return None;
                }
            }
        }
        state.child.as_ref().map(|c| c.id())
    }
}

#[cfg(target_os = "linux")]
mod wayland;

#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        ConfigureWindowAux, ConnectionExt, CreateWindowAux, StackMode, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    use super::Placement;

    /// A child window on its own X connection (GTK's is not shared).
    pub struct Child {
        conn: RustConnection,
        window: u32,
        mapped: bool,
    }

    fn err(e: impl std::fmt::Display) -> String {
        e.to_string()
    }

    impl Child {
        pub fn new(parent: u32) -> Result<Self, String> {
            let (conn, screen) = x11rb::connect(None).map_err(err)?;
            let black = conn.setup().roots[screen].black_pixel;
            let window = conn.generate_id().map_err(err)?;
            conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                window,
                parent,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &CreateWindowAux::new().background_pixel(black),
            )
            .map_err(err)?
            .check()
            .map_err(err)?;
            conn.flush().map_err(err)?;
            Ok(Self {
                conn,
                window,
                mapped: false,
            })
        }

        pub fn id(&self) -> u32 {
            self.window
        }

        pub fn place(&mut self, placement: Option<Placement>) -> Result<(), String> {
            match placement {
                Some(p) => {
                    let aux = ConfigureWindowAux::new()
                        .x(i32::from(p.x))
                        .y(i32::from(p.y))
                        .width(u32::from(p.width))
                        .height(u32::from(p.height))
                        .stack_mode(StackMode::ABOVE);
                    self.conn.configure_window(self.window, &aux).map_err(err)?;
                    // mpv draws in a window of its own inside this one,
                    // sized when it started; keep it filling this one.
                    let inside = ConfigureWindowAux::new()
                        .x(0)
                        .y(0)
                        .width(u32::from(p.width))
                        .height(u32::from(p.height));
                    let tree = self
                        .conn
                        .query_tree(self.window)
                        .map_err(err)?
                        .reply()
                        .map_err(err)?;
                    for child in tree.children {
                        // It may be gone already (mpv quitting).
                        let _ = self.conn.configure_window(child, &inside);
                    }
                    if !self.mapped {
                        self.conn.map_window(self.window).map_err(err)?;
                        self.mapped = true;
                    }
                }
                None if self.mapped => {
                    self.conn.unmap_window(self.window).map_err(err)?;
                    self.mapped = false;
                }
                None => {}
            }
            self.conn.flush().map_err(err)
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.conn.destroy_window(self.window);
            let _ = self.conn.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn areas_scale_and_clip_to_the_window() {
        assert_eq!(
            place(area(10.0, 20.0, 640.0, 360.0), 2.0, (3000, 2000)),
            Some(Placement {
                x: 20,
                y: 40,
                width: 1280,
                height: 720
            })
        );
        // Scrolled partly above the top and past the right edge.
        assert_eq!(
            place(area(100.0, -50.0, 640.0, 360.0), 1.0, (600, 800)),
            Some(Placement {
                x: 100,
                y: 0,
                width: 500,
                height: 310
            })
        );
        // Out of view, empty or malformed: hidden.
        assert_eq!(
            place(area(0.0, -400.0, 640.0, 360.0), 1.0, (800, 600)),
            None
        );
        assert_eq!(place(area(0.0, 0.0, 0.0, 360.0), 1.0, (800, 600)), None);
        assert_eq!(
            place(area(f64::NAN, 0.0, 10.0, 10.0), 1.0, (800, 600)),
            None
        );
        assert_eq!(place(area(0.0, 0.0, 10.0, 10.0), 0.0, (800, 600)), None);
    }
}

//! Keep GTK objects on the main loop, including on player replacement.
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, Weak},
};

use gtk::{cairo, gdk::prelude::DisplayExtManual, glib, prelude::*};
use kinora_playback::Renderer;

use super::{Placement, VideoArea};

type Source = Weak<Mutex<Renderer>>;

pub(super) struct Overlay {
    widget: glib::SendWeakRef<gtk::DrawingArea>,
    source: Arc<Mutex<Source>>,
}

impl VideoArea {
    pub fn install_wayland(&self, window: &tauri::WebviewWindow) -> tauri::Result<()> {
        let native = window.gtk_window()?;
        if !WidgetExt::display(&native).backend().is_wayland() {
            return Ok(());
        }
        let Some(content) = native.child() else {
            return Ok(());
        };
        let overlay = gtk::Overlay::new();
        let video = gtk::DrawingArea::new();
        video.set_no_show_all(true);
        video.set_halign(gtk::Align::Start);
        video.set_valign(gtk::Align::Start);
        native.remove(&content);
        overlay.add(&content);
        overlay.add_overlay(&video);
        overlay.set_overlay_pass_through(&video, true);
        native.add(&overlay);
        overlay.show();

        let source = Arc::new(Mutex::new(Source::new()));
        let current = source.clone();
        video.add_tick_callback(move |widget, _| {
            let renderer = current.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
            if let Some(renderer) = renderer {
                if renderer
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .frame_pending()
                {
                    widget.queue_draw();
                }
            } else {
                widget.hide();
            }
            glib::ControlFlow::Continue
        });
        let current = source.clone();
        let buffer = RefCell::new(None);
        video.connect_draw(move |widget, cr| {
            let renderer = current.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
            if let Some(renderer) = renderer {
                let mut renderer = renderer.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = draw(widget, cr, &mut renderer, &mut buffer.borrow_mut()) {
                    tracing::warn!(%e, "could not draw Wayland video");
                }
            }
            glib::Propagation::Stop
        });
        self.lock().wayland = Some(Overlay {
            widget: video.downgrade().into(),
            source,
        });
        tracing::info!("native Wayland video area ready");
        Ok(())
    }
}

impl Overlay {
    pub(super) fn connect(&self, source: Option<Source>, placement: Option<Placement>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = source.unwrap_or_default();
        self.place(placement);
    }

    pub(super) fn place(&self, placement: Option<Placement>) {
        let widget = self.widget.clone();
        let current = self.source.clone();
        glib::idle_add_once(move || {
            let Some(widget) = widget.upgrade() else {
                return;
            };
            let active = current
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .strong_count()
                > 0;
            if let Some(p) = placement.filter(|_| active) {
                let scale = widget.scale_factor().max(1);
                widget.set_margin_start(i32::from(p.x) / scale);
                widget.set_margin_top(i32::from(p.y) / scale);
                widget.set_size_request(
                    (i32::from(p.width) / scale).max(1),
                    (i32::from(p.height) / scale).max(1),
                );
                widget.show();
                widget.queue_draw();
            } else {
                widget.hide();
            }
        });
    }
}

fn draw(
    widget: &gtk::DrawingArea,
    cr: &cairo::Context,
    renderer: &mut Renderer,
    buffer: &mut Option<cairo::ImageSurface>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (w, h) = (widget.allocated_width(), widget.allocated_height());
    if w <= 0 || h <= 0 {
        return Ok(());
    }
    // Limit software conversion and memory use on high-DPI monitors.
    let scale = f64::from(widget.scale_factor())
        .min(1920.0 / f64::from(w))
        .min(1080.0 / f64::from(h));
    let width = (f64::from(w) * scale).round().max(1.0) as i32;
    let height = (f64::from(h) * scale).round().max(1.0) as i32;
    if buffer
        .as_ref()
        .is_none_or(|b| b.width() != width || b.height() != height)
    {
        *buffer = Some(cairo::ImageSurface::create(
            cairo::Format::Rgb24,
            width,
            height,
        )?);
        tracing::debug!(width, height, "Wayland video buffer allocated");
    }
    let surface = buffer.as_mut().expect("allocated above");
    let stride = surface.stride() as usize;
    renderer.paint(width, height, stride, &mut surface.data()?)?;
    cr.scale(
        f64::from(w) / f64::from(width),
        f64::from(h) / f64::from(height),
    );
    cr.set_source_surface(&*surface, 0., 0.)?;
    cr.paint()?;
    Ok(())
}

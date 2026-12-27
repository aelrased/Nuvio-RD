//! Launch intro: the animated Nuvio logo played once over the window while the app starts,
//! matching the original app's `LaunchAnimation` (72 frames at 60 fps, then a short fade-out).

use gtk4::prelude::*;
use gtk4::{Align, CenterBox, ContentFit, Overlay, Picture};
use gdk_pixbuf::PixbufAnimation;
use std::time::{Duration, Instant, SystemTime};

const FRAME_INTERVAL: Duration = Duration::from_millis(16);
const INTRO_LENGTH: Duration = Duration::from_millis(1200);
const FADE_LENGTH: Duration = Duration::from_millis(400);
/// The original shows the artwork in a 220 dp square; the asset is rendered at 3x for sharp
/// scaling on HiDPI and high-scale Windows displays.
const LOGO_SIZE: i32 = 220;

/// Adds the intro overlay on top of `overlay` and plays it. Does nothing when the desktop asks
/// for reduced motion (`gtk-enable-animations` off) or if the embedded animation cannot be read.
pub fn play(overlay: &Overlay) {
    let animations = gtk4::Settings::default()
        .map(|settings| settings.is_gtk_enable_animations())
        .unwrap_or(true);
    if !animations {
        return;
    }
    let bytes = glib::Bytes::from_static(include_bytes!("../../assets/launch.webp"));
    let stream = gio::MemoryInputStream::from_bytes(&bytes);
    let Ok(animation) = PixbufAnimation::from_stream(&stream, gio::Cancellable::NONE) else {
        return;
    };
    if animation.is_static_image() {
        return;
    }

    let root = CenterBox::new();
    root.add_css_class("launch-screen");
    root.set_halign(Align::Fill);
    root.set_valign(Align::Fill);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.set_can_target(true);
    let picture = Picture::new();
    picture.set_content_fit(ContentFit::Contain);
    picture.set_can_shrink(true);
    picture.set_size_request(
        crate::gtk_ui::px(LOGO_SIZE),
        crate::gtk_ui::px(LOGO_SIZE),
    );
    root.set_center_widget(Some(&picture));

    let started_wall = SystemTime::now();
    let started = Instant::now();
    let iter = animation.iter(Some(started_wall));
    show_frame(&picture, &iter.pixbuf());
    overlay.add_overlay(&root);

    let tick_picture = picture.clone();
    glib::timeout_add_local(FRAME_INTERVAL, move || {
        let elapsed = started.elapsed();
        if elapsed >= INTRO_LENGTH {
            fade_out(root.clone(), tick_picture.clone());
            return glib::ControlFlow::Break;
        }
        if iter.advance(started_wall + elapsed) {
            show_frame(&tick_picture, &iter.pixbuf());
        }
        glib::ControlFlow::Continue
    });
}

fn show_frame(picture: &Picture, pixbuf: &gdk_pixbuf::Pixbuf) {
    let texture = gdk4::Texture::for_pixbuf(pixbuf);
    picture.set_paintable(Some(&texture));
}

fn fade_out(root: CenterBox, picture: Picture) {
    let started = Instant::now();
    glib::timeout_add_local(FRAME_INTERVAL, move || {
        let progress = (started.elapsed().as_secs_f64() / FADE_LENGTH.as_secs_f64()).min(1.0);
        // Smooth ease-out, matching the original's fade-out motion.
        let eased = 1.0 - (1.0 - progress) * (1.0 - progress);
        root.set_opacity((1.0 - eased).max(0.0));
        if progress >= 1.0 {
            picture.set_paintable(gdk4::Texture::NONE);
            root.set_visible(false);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

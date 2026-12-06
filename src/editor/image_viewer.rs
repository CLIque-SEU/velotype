//! Standalone image viewer window for files opened from the workspace sidebar.

use std::path::{Path, PathBuf};

use crate::theme::ThemeManager;
use crate::window_chrome::velotype_window_options;
use gpui::*;

/// Common raster extensions the sidebar can open in the viewer.
pub(crate) fn is_image_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        let extension = extension.to_string_lossy();
        ["png", "jpg", "jpeg", "webp", "gif", "bmp", "ico"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Reads image dimensions without decoding pixel data.
fn image_dimensions(path: &Path) -> Option<(f32, f32)> {
    let reader = image::ImageReader::open(path).ok()?;
    let reader = reader.with_guessed_format().ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    Some((width as f32, height as f32))
}

/// A read-only image file viewer rendered as its own window root.
pub struct ImageView {
    path: PathBuf,
    image_size: Option<(f32, f32)>,
}

impl ImageView {
    /// Opens a viewer window for the image file.
    pub(crate) fn open_window(cx: &mut App, path: &Path) {
        let image_size = image_dimensions(path);
        let bounds = Bounds::centered(None, size(px(960.), px(680.)), cx);
        let file_label = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Image".to_string());
        let title: SharedString = format!("{file_label} — Image").into();
        let opened_path = path.to_path_buf();
        let handle = cx
            .open_window(
                velotype_window_options(title, bounds),
                move |_window, cx| {
                    cx.new(|_| ImageView {
                        path: opened_path,
                        image_size,
                    })
                },
            )
            .unwrap();

        handle
            .update(cx, |_view, window, cx| {
                crate::theme::install_window_appearance_observer(window, cx);
                window.activate_window();
            })
            .ok();
    }
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<ThemeManager>().current_arc();
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);

        // Fit inside the viewport without upscaling, centered; the checkerboard
        // behind the image shows through transparent regions.
        let scaled_size = self
            .image_size
            .map(|(width, height)| {
                let scale = (viewport_width / width)
                    .min(viewport_height / height)
                    .min(1.0);
                (px(width * scale), px(height * scale))
            })
            .unwrap_or((px(0.), px(0.)));
        let left = (viewport.width - scaled_size.0) / 2.0;
        let top = (viewport.height - scaled_size.1) / 2.0;

        let content = div().relative().size_full().child(
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(scaled_size.0)
                .h(scaled_size.1)
                .border_1()
                .border_color(theme.colors.border_h2)
                .child(
                    div()
                        .size_full()
                        .bg(checkerboard(hsla(0.0, 0.0, 0.35, 1.0), 8.0)),
                )
                .child(img(self.path.clone()).size_full()),
        );

        div()
            .relative()
            .size_full()
            .bg(theme.colors.editor_background)
            .child(content)
    }
}

//! Standalone image viewer window for files opened from the workspace sidebar.

use std::path::{Path, PathBuf};

use crate::theme::ThemeManager;
use crate::window_chrome::velotype_window_options;
use gpui::*;

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 20.0;
const SCROLL_LINE_MULTIPLIER: f32 = 20.0;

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
    zoom_level: f32,
    pan_offset: Point<Pixels>,
    container_bounds: Option<Bounds<Pixels>>,
    last_mouse_position: Option<Point<Pixels>>,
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
                        zoom_level: 1.0,
                        pan_offset: Point::default(),
                        container_bounds: None,
                        last_mouse_position: None,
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

    /// Whether a drag pan is currently in progress.
    fn is_dragging(&self) -> bool {
        self.last_mouse_position.is_some()
    }

    /// The zoom that fits the image inside the container without upscaling.
    fn fit_zoom(&self, bounds: Bounds<Pixels>) -> f32 {
        let Some((width, height)) = self.image_size else {
            return 1.0;
        };
        let (container_width, container_height) =
            (f32::from(bounds.size.width), f32::from(bounds.size.height));
        (container_width / width)
            .min(container_height / height)
            .min(1.0)
    }

    /// Sets the zoom level, keeping the point under `zoom_center` stationary.
    fn set_zoom(
        &mut self,
        new_zoom: f32,
        zoom_center: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let old_zoom = self.zoom_level;
        self.zoom_level = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);

        if let Some((center, bounds)) = zoom_center.zip(self.container_bounds) {
            let relative_center = point(
                center.x - bounds.origin.x - bounds.size.width / 2.0,
                center.y - bounds.origin.y - bounds.size.height / 2.0,
            );
            let mouse_offset_from_image = relative_center - self.pan_offset;
            let zoom_ratio = self.zoom_level / old_zoom;
            self.pan_offset += mouse_offset_from_image * (1.0 - zoom_ratio);
        }

        cx.notify();
    }

    /// Handles a scroll wheel: Ctrl/Cmd zooms around the pointer, otherwise pan.
    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.control || event.modifiers.platform {
            let delta: f32 = match event.delta {
                ScrollDelta::Pixels(pixels) => pixels.y.into(),
                ScrollDelta::Lines(lines) => lines.y * SCROLL_LINE_MULTIPLIER,
            };
            let zoom_factor = if delta > 0.0 {
                1.0 + delta.abs() * 0.01
            } else {
                1.0 / (1.0 + delta.abs() * 0.01)
            };
            self.set_zoom(self.zoom_level * zoom_factor, Some(event.position), cx);
        } else {
            let delta = match event.delta {
                ScrollDelta::Pixels(pixels) => pixels,
                ScrollDelta::Lines(lines) => lines.map(|d| px(d * SCROLL_LINE_MULTIPLIER)),
            };
            self.pan_offset += delta;
            cx.notify();
        }
    }

    /// Handles a pointer press: left or middle starts a drag pan.
    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left || event.button == MouseButton::Middle {
            self.last_mouse_position = Some(event.position);
            cx.notify();
        }
    }

    /// Handles a pointer release: ends the drag pan.
    fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_mouse_position = None;
        cx.notify();
    }

    /// Handles pointer movement: pans while the pan button stays pressed.
    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Windows keeps delivering moves after the pointer leaves the window
        // (SetCapture); a missing pressed button means the release was missed.
        if self.is_dragging() && event.pressed_button.is_some() {
            if let Some(last_pos) = self.last_mouse_position {
                let delta = event.position - last_pos;
                self.pan_offset += delta;
            }
            self.last_mouse_position = Some(event.position);
            cx.notify();
        }
    }

    /// Handles a trackpad pinch gesture as an anchored zoom.
    fn handle_pinch(&mut self, event: &PinchEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let zoom_factor = 1.0 + event.delta;
        self.set_zoom(self.zoom_level * zoom_factor, Some(event.position), cx);
    }

    /// Double click resets to the fit zoom with no panning.
    fn handle_double_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = Bounds::new(Point::default(), window.viewport_size());
        self.zoom_level = self.fit_zoom(bounds);
        self.pan_offset = Point::default();
        cx.notify();
    }
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<ThemeManager>().current_arc();
        let viewport = window.viewport_size();
        let bounds = Bounds::new(Point::default(), viewport);
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);

        // First frame: fit the image inside the container without upscaling.
        let first_layout = self.container_bounds.is_none();
        if first_layout {
            self.container_bounds = Some(bounds);
            self.zoom_level = self.fit_zoom(bounds);
        }

        let (image_width, image_height) = self.image_size.unwrap_or((0.0, 0.0));
        let scaled_width = px(image_width * self.zoom_level);
        let scaled_height = px(image_height * self.zoom_level);
        let left =
            px((viewport_width - f32::from(scaled_width)) / 2.0 + f32::from(self.pan_offset.x));
        let top =
            px((viewport_height - f32::from(scaled_height)) / 2.0 + f32::from(self.pan_offset.y));

        div()
            .id("image-viewer-root")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.colors.editor_background)
            .on_scroll_wheel(cx.listener(Self::handle_scroll_wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::handle_mouse_up))
            .on_pinch(cx.listener(Self::handle_pinch))
            .on_click(cx.listener(|this, click: &ClickEvent, window, cx| {
                // Double click resets to the fit zoom with no panning.
                if click.click_count() == 2 {
                    this.handle_double_click(window, cx);
                }
            }))
            .child(
                div()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(scaled_width)
                    .h(scaled_height)
                    .border_1()
                    .border_color(theme.colors.border_h2)
                    .child(
                        div()
                            .size_full()
                            .bg(checkerboard(hsla(0.0, 0.0, 0.35, 1.0), 8.0)),
                    )
                    .child(img(self.path.clone()).size_full()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(12.0))
                    .bottom(px(12.0))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(hsla(0.0, 0.0, 0.0, 0.55))
                    .text_size(px(theme.typography.text_size * 0.85))
                    .text_color(hsla(0.0, 0.0, 0.95, 1.0))
                    .child(format!(
                        "{} · {} × {} · {:.0}%",
                        self.path
                            .file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Image".to_string()),
                        self.image_size.map(|size| size.0).unwrap_or(0.0) as u32,
                        self.image_size.map(|size| size.1).unwrap_or(0.0) as u32,
                        self.zoom_level * 100.0,
                    )),
            )
    }
}

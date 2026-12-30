mod color;

use crate::platform::capture::{CaptureError, Rect, round_physical};
use crate::services::capture::{CaptureKind, CaptureService};
use crate::services::jobs::Jobs;
use crate::tools::{Issue, tr};
use crate::{AppWindow, ColorOverlay, ColorOverlayWindow, ColorPicker, Theme, Tools};
use color::{
    contrast, format_hex, format_int, format_rgb, hsv_to_rgb, hue_image, parse_channel, parse_hex,
    rgb_to_hsv, sv_image,
};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Image, SharedPixelBuffer};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const LOUPE_SIZE: u32 = 15;
const DEFAULT_RGB: [u8; 3] = [255, 255, 255];

struct PickerState {
    hue: f32,
    saturation: f32,
    value: f32,
    rgb: [u8; 3],
    hex_text: String,
    r_text: String,
    g_text: String,
    b_text: String,
    hex_error: Option<&'static str>,
    channel_error: Option<&'static str>,
    sv_image: Image,
    hue_image: Image,
}

impl PickerState {
    fn new() -> Self {
        let (hue, saturation, value) = rgb_to_hsv(DEFAULT_RGB);
        let mut state = Self {
            hue,
            saturation,
            value,
            rgb: DEFAULT_RGB,
            hex_text: format_hex(DEFAULT_RGB),
            r_text: DEFAULT_RGB[0].to_string(),
            g_text: DEFAULT_RGB[1].to_string(),
            b_text: DEFAULT_RGB[2].to_string(),
            hex_error: None,
            channel_error: None,
            sv_image: Image::default(),
            hue_image: Image::default(),
        };
        state.sv_image = palette_image(&sv_image(state.hue), color::SV_SIZE, color::SV_SIZE);
        state.hue_image = palette_image(&hue_image(), 1, color::HUE_SIZE);
        state
    }

    fn refresh_sv(&mut self) {
        self.sv_image = palette_image(&sv_image(self.hue), color::SV_SIZE, color::SV_SIZE);
    }

    fn sync_texts(&mut self) {
        self.hex_text = format_hex(self.rgb);
        self.r_text = self.rgb[0].to_string();
        self.g_text = self.rgb[1].to_string();
        self.b_text = self.rgb[2].to_string();
        self.hex_error = None;
        self.channel_error = None;
    }

    fn set_rgb(&mut self, rgb: [u8; 3], update_hue: bool) {
        let (hue, saturation, value) = rgb_to_hsv(rgb);
        if update_hue && saturation > 0.0001 && value > 0.0001 {
            self.hue = hue;
            self.refresh_sv();
        }
        self.saturation = saturation;
        self.value = value;
        self.rgb = rgb;
        self.sync_texts();
    }
}

fn palette_image(pixels: &[u8], width: u32, height: u32) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(pixels, width, height))
}

fn copy_value(as_rgb: bool, rgb: [u8; 3]) -> String {
    if as_rgb {
        format_rgb(rgb)
    } else {
        format_hex(rgb)
    }
}

fn present(app: &AppWindow, state: &PickerState) {
    let ui = app.global::<ColorPicker>();
    ui.set_hue(state.hue);
    ui.set_saturation(state.saturation);
    ui.set_value(state.value);
    ui.set_red(i32::from(state.rgb[0]));
    ui.set_green(i32::from(state.rgb[1]));
    ui.set_blue(i32::from(state.rgb[2]));
    ui.set_hex_text(state.hex_text.as_str().into());
    ui.set_r_text(state.r_text.as_str().into());
    ui.set_g_text(state.g_text.as_str().into());
    ui.set_b_text(state.b_text.as_str().into());
    ui.set_hex_error(state.hex_error.unwrap_or("").into());
    ui.set_channel_error(state.channel_error.unwrap_or("").into());
    ui.set_sv_image(state.sv_image.clone());
    ui.set_hue_image(state.hue_image.clone());
    ui.set_preview(Color::from_rgb_u8(state.rgb[0], state.rgb[1], state.rgb[2]));
    let ink = contrast(state.rgb);
    ui.set_preview_ink(Color::from_rgb_u8(ink[0], ink[1], ink[2]));
    ui.set_hex_value(format_hex(state.rgb).into());
    ui.set_rgb_value(format_rgb(state.rgb).into());
    ui.set_int_value(format_int(state.rgb).into());
}

struct OverlayShared {
    format_rgb: Cell<bool>,
    rgb: Cell<[u8; 3]>,
    foreground: Cell<Option<isize>>,
}

struct Overlay {
    window: ColorOverlayWindow,
    shared: Rc<OverlayShared>,
}

#[derive(Clone)]
pub struct Session {
    capture: Rc<RefCell<CaptureService>>,
    overlay: Rc<RefCell<Option<Overlay>>>,
}

impl Session {
    fn is_current(&self, shared: &Rc<OverlayShared>) -> bool {
        self.overlay
            .borrow()
            .as_ref()
            .is_some_and(|overlay| Rc::ptr_eq(&overlay.shared, shared))
    }

    pub fn start(&self, app: &AppWindow) {
        start_capture(app, self);
    }

    pub fn shutdown(&self) {
        close_overlay(self);
    }

    #[cfg(test)]
    pub(crate) fn start_with(
        &self,
        app: &AppWindow,
        raw: crate::platform::RawCapture,
        displays: Vec<crate::platform::capture::Display>,
    ) {
        {
            let mut capture = self.capture.borrow_mut();
            if let Err(error) = capture.begin_with(CaptureKind::ColorPicker, raw, displays) {
                drop(capture);
                if error != CaptureError::Busy {
                    Issue::new(error.key()).show(app);
                }
                return;
            }
        }
        open_overlay(app, self);
    }

    #[cfg(test)]
    pub(crate) fn overlay_window(&self) -> Option<ColorOverlayWindow> {
        self.overlay
            .borrow()
            .as_ref()
            .map(|overlay| overlay.window.clone_strong())
    }

    #[cfg(test)]
    pub(crate) fn capture_active(&self) -> Option<CaptureKind> {
        self.capture.borrow().active()
    }

    #[cfg(test)]
    pub(crate) fn idle() -> Self {
        Self {
            capture: Rc::new(RefCell::new(CaptureService::new())),
            overlay: Rc::new(RefCell::new(None)),
        }
    }
}

pub fn install(app: &AppWindow, _jobs: &Jobs, capture: Rc<RefCell<CaptureService>>) -> Session {
    let state = Rc::new(RefCell::new(PickerState::new()));
    present(app, &state.borrow());
    let session = Session {
        capture,
        overlay: Rc::new(RefCell::new(None)),
    };
    let ui = app.global::<ColorPicker>();
    {
        let state = state.clone();
        let weak = app.as_weak();
        ui.on_pick_sv(move |saturation, value| {
            let Some(app) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.saturation = saturation.clamp(0.0, 1.0);
            state.value = value.clamp(0.0, 1.0);
            state.rgb = hsv_to_rgb(state.hue, state.saturation, state.value);
            state.sync_texts();
            present(&app, &state);
        });
    }
    {
        let state = state.clone();
        let weak = app.as_weak();
        ui.on_pick_hue(move |hue| {
            let Some(app) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.hue = hue.rem_euclid(360.0);
            state.rgb = hsv_to_rgb(state.hue, state.saturation, state.value);
            state.sync_texts();
            state.refresh_sv();
            present(&app, &state);
        });
    }
    {
        let state = state.clone();
        let weak = app.as_weak();
        ui.on_nudge_sv(move |saturation, value| {
            let Some(app) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.saturation = (state.saturation + saturation).clamp(0.0, 1.0);
            state.value = (state.value + value).clamp(0.0, 1.0);
            state.rgb = hsv_to_rgb(state.hue, state.saturation, state.value);
            state.sync_texts();
            present(&app, &state);
        });
    }
    {
        let state = state.clone();
        let weak = app.as_weak();
        ui.on_nudge_hue(move |delta| {
            let Some(app) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.hue = (state.hue + delta).rem_euclid(360.0);
            state.rgb = hsv_to_rgb(state.hue, state.saturation, state.value);
            state.sync_texts();
            state.refresh_sv();
            present(&app, &state);
        });
    }
    {
        let state = state.clone();
        let weak = app.as_weak();
        ui.on_hex_edited(move |text| {
            let Some(app) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.hex_text = text.to_string();
            match parse_hex(&text) {
                Ok(rgb) => state.set_rgb(rgb, true),
                Err(key) => state.hex_error = Some(key),
            }
            present(&app, &state);
        });
    }
    {
        let state = state.clone();
        let weak = app.as_weak();
        ui.on_channel_edited(move |index, text| {
            let Some(app) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            match index {
                0 => state.r_text = text.to_string(),
                1 => state.g_text = text.to_string(),
                2 => state.b_text = text.to_string(),
                _ => return,
            }
            match parse_channel(&text) {
                Ok(value) => {
                    let mut rgb = state.rgb;
                    if let Some(channel) = usize::try_from(index).ok().and_then(|i| rgb.get_mut(i))
                    {
                        *channel = value;
                    }
                    state.set_rgb(rgb, true);
                }
                Err(key) => state.channel_error = Some(key),
            }
            present(&app, &state);
        });
    }
    {
        let weak = app.as_weak();
        ui.on_copy(move |text| {
            if let Some(app) = weak.upgrade() {
                app.global::<Tools>().invoke_copy(text);
            }
        });
    }
    {
        let weak = app.as_weak();
        let session = session.clone();
        ui.on_capture(move || {
            if let Some(app) = weak.upgrade() {
                start_capture(&app, &session);
            }
        });
    }
    session
}

fn start_capture(app: &AppWindow, session: &Session) {
    if session.overlay.borrow().is_some() {
        return;
    }
    {
        let mut capture = session.capture.borrow_mut();
        if let Err(error) = capture.begin(CaptureKind::ColorPicker) {
            drop(capture);
            if error != CaptureError::Busy {
                Issue::new(error.key()).show(app);
            }
            return;
        }
    }
    open_overlay(app, session);
}

fn open_overlay(app: &AppWindow, session: &Session) {
    let (image, bounds) = {
        let capture = session.capture.borrow();
        let Some(snapshot) = capture.snapshot() else {
            drop(capture);
            session.capture.borrow_mut().release();
            return;
        };
        (snapshot.image(), snapshot.bounds())
    };
    let window = match ColorOverlayWindow::new() {
        Ok(window) => window,
        Err(_) => {
            session.capture.borrow_mut().release();
            Issue::new("capture.failed").show(app);
            return;
        }
    };
    let shared = Rc::new(OverlayShared {
        format_rgb: Cell::new(false),
        rgb: Cell::new(DEFAULT_RGB),
        foreground: Cell::new(crate::platform::foreground_window()),
    });
    {
        let theme = window.global::<Theme>();
        theme.set_mode(app.get_theme());
        theme.set_system_dark(app.get_system_dark());
        theme.set_pure_black(app.get_pure_black());
    }
    {
        let ui = window.global::<ColorOverlay>();
        ui.set_snapshot(image);
        ui.set_primary(format_hex(DEFAULT_RGB).into());
        ui.set_secondary(format_rgb(DEFAULT_RGB).into());
        ui.set_title(tr(app, "color.overlay_title"));
        ui.set_shift_label(tr(app, "color.overlay_shift"));
        ui.set_copy_label(tr(app, "color.overlay_copy"));
        ui.set_exit_label(tr(app, "color.overlay_exit"));
    }
    {
        let weak_window = window.as_weak();
        let weak_app = app.as_weak();
        let session = session.clone();
        let shared = shared.clone();
        window.global::<ColorOverlay>().on_hover(move |x, y| {
            let Some(window) = weak_window.upgrade() else {
                return;
            };
            let Some(app) = weak_app.upgrade() else {
                return;
            };
            if session.is_current(&shared) {
                sample_at(&window, &app, &session, &shared, x, y);
            }
        });
    }
    {
        let weak_window = window.as_weak();
        let shared = shared.clone();
        window.global::<ColorOverlay>().on_toggle_format(move || {
            let Some(window) = weak_window.upgrade() else {
                return;
            };
            shared.format_rgb.set(!shared.format_rgb.get());
            update_texts(&window, &shared);
        });
    }
    {
        let weak_window = window.as_weak();
        let weak_app = app.as_weak();
        let shared = shared.clone();
        let session = session.clone();
        window.global::<ColorOverlay>().on_copy(move || {
            if !session.is_current(&shared) {
                return;
            }
            let Some(window) = weak_window.upgrade() else {
                return;
            };
            let Some(app) = weak_app.upgrade() else {
                return;
            };
            let text = copy_value(shared.format_rgb.get(), shared.rgb.get());
            let ui = window.global::<ColorOverlay>();
            match crate::tools::write_clipboard(&text) {
                Ok(()) => {
                    ui.set_copied(tr(&app, "color.copied"));
                    let weak = window.as_weak();
                    slint::Timer::single_shot(Duration::from_millis(1200), move || {
                        if let Some(window) = weak.upgrade() {
                            window.global::<ColorOverlay>().set_copied("".into());
                        }
                    });
                }
                Err(()) => {
                    app.global::<Tools>()
                        .invoke_issue("clipboard.copy_failed".into());
                    ui.set_copied(tr(&app, "notice.copy_failed"));
                }
            }
        });
    }
    {
        let session = session.clone();
        let shared = shared.clone();
        window.global::<ColorOverlay>().on_exit(move || {
            if session.is_current(&shared) {
                close_overlay(&session);
            }
        });
    }
    {
        let session = session.clone();
        let shared = shared.clone();
        window.window().on_close_requested(move || {
            if session.is_current(&shared) {
                close_overlay(&session);
            }
            slint::CloseRequestResponse::HideWindow
        });
    }
    window
        .window()
        .set_size(slint::PhysicalSize::new(bounds.width, bounds.height));
    window
        .window()
        .set_position(slint::PhysicalPosition::new(bounds.x, bounds.y));
    *session.overlay.borrow_mut() = Some(Overlay {
        window: window.clone_strong(),
        shared: shared.clone(),
    });
    #[cfg(test)]
    {
        show_overlay(&window, app, session, &shared, bounds);
    }
    #[cfg(not(test))]
    {
        let weak_window = window.as_weak();
        let weak_app = app.as_weak();
        let task_session = session.clone();
        let task_shared = shared.clone();
        let spawned = slint::spawn_local(async move {
            if !task_session.is_current(&task_shared) {
                return;
            }
            let Some(window) = weak_window.upgrade() else {
                return;
            };
            let result = window.window().winit_window().await;
            if !task_session.is_current(&task_shared) {
                return;
            }
            let winit_window = match result {
                Ok(winit_window) => winit_window,
                Err(_) => {
                    fail_overlay(weak_app.upgrade().as_ref(), &task_session);
                    return;
                }
            };
            crate::platform::configure_overlay(window.window(), bounds);
            if window.show().is_err() {
                fail_overlay(weak_app.upgrade().as_ref(), &task_session);
                return;
            }
            crate::platform::configure_overlay(window.window(), bounds);
            window.invoke_focus_keys();
            winit_window.focus_window();
            if let Some(app) = weak_app.upgrade() {
                sample_cursor(&window, &app, &task_session, &task_shared, bounds);
            }
        });
        if spawned.is_err() {
            fail_overlay(Some(app), session);
        }
    }
}

#[cfg(test)]
fn show_overlay(
    window: &ColorOverlayWindow,
    app: &AppWindow,
    session: &Session,
    shared: &OverlayShared,
    bounds: Rect,
) {
    crate::platform::configure_overlay(window.window(), bounds);
    if window.show().is_err() {
        fail_overlay(Some(app), session);
        return;
    }
    crate::platform::configure_overlay(window.window(), bounds);
    window.invoke_focus_keys();
    window
        .window()
        .with_winit_window(|window| window.focus_window());
    sample_cursor(window, app, session, shared, bounds);
}

fn fail_overlay(app: Option<&AppWindow>, session: &Session) {
    let had_overlay = session.overlay.borrow().is_some();
    close_overlay(session);
    if had_overlay && let Some(app) = app {
        Issue::new("capture.failed").show(app);
    }
}

fn sample_cursor(
    window: &ColorOverlayWindow,
    app: &AppWindow,
    session: &Session,
    shared: &OverlayShared,
    bounds: Rect,
) {
    let scale = window.window().scale_factor().max(0.1);
    if let Some((cursor_x, cursor_y)) = crate::platform::cursor_position()
        && bounds.contains(cursor_x, cursor_y)
    {
        sample_at(
            window,
            app,
            session,
            shared,
            (cursor_x - bounds.x) as f32 / scale,
            (cursor_y - bounds.y) as f32 / scale,
        );
    }
}

fn sample_at(
    window: &ColorOverlayWindow,
    app: &AppWindow,
    session: &Session,
    shared: &OverlayShared,
    x: f32,
    y: f32,
) {
    let scale = window.window().scale_factor().max(0.1);
    let capture = session.capture.borrow();
    let Some(snapshot) = capture.snapshot() else {
        return;
    };
    let bounds = snapshot.bounds();
    let max_x = bounds.x + bounds.width as i32 - 1;
    let max_y = bounds.y + bounds.height as i32 - 1;
    let pixel_x = (bounds.x + round_physical(x, scale)).clamp(bounds.x, max_x);
    let pixel_y = (bounds.y + round_physical(y, scale)).clamp(bounds.y, max_y);
    let rgb = snapshot.pixel(pixel_x, pixel_y).unwrap_or([0, 0, 0]);
    let mut loupe = Vec::with_capacity((LOUPE_SIZE * LOUPE_SIZE * 4) as usize);
    let radius = (LOUPE_SIZE / 2) as i32;
    for offset_y in -radius..=radius {
        for offset_x in -radius..=radius {
            let sample_x = (pixel_x + offset_x).clamp(bounds.x, max_x);
            let sample_y = (pixel_y + offset_y).clamp(bounds.y, max_y);
            let [red, green, blue] = snapshot.pixel(sample_x, sample_y).unwrap_or([0, 0, 0]);
            loupe.extend_from_slice(&[red, green, blue, 255]);
        }
    }
    let display = snapshot
        .display_index(pixel_x, pixel_y)
        .map(|index| format!("{} {}", tr(app, "color.display"), index + 1));
    drop(capture);
    shared.rgb.set(rgb);
    let ui = window.global::<ColorOverlay>();
    ui.set_loupe(Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        &loupe, LOUPE_SIZE, LOUPE_SIZE,
    )));
    ui.set_preview(Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]));
    let ink = contrast(rgb);
    ui.set_preview_ink(Color::from_rgb_u8(ink[0], ink[1], ink[2]));
    ui.set_cursor_x(x);
    ui.set_cursor_y(y);
    ui.set_display(display.unwrap_or_default().into());
    ui.set_position(format!("X {pixel_x}  Y {pixel_y}").into());
    update_texts(window, shared);
}

fn update_texts(window: &ColorOverlayWindow, shared: &OverlayShared) {
    let rgb = shared.rgb.get();
    let (primary, secondary) = if shared.format_rgb.get() {
        (format_rgb(rgb), format_hex(rgb))
    } else {
        (format_hex(rgb), format_rgb(rgb))
    };
    let ui = window.global::<ColorOverlay>();
    ui.set_primary(primary.into());
    ui.set_secondary(secondary.into());
}

fn close_overlay(session: &Session) {
    let overlay = session.overlay.borrow_mut().take();
    if let Some(overlay) = overlay {
        let _ = overlay.window.window().hide();
        session.capture.borrow_mut().release();
        if let Some(handle) = overlay.shared.foreground.get() {
            crate::platform::restore_foreground(handle);
        }
    }
}

pub(crate) fn self_check() -> Result<(), &'static str> {
    let state = PickerState::new();
    if state.rgb != DEFAULT_RGB || state.hex_text != "#FFFFFF" {
        return Err("color.self_check");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_keeps_last_valid_color_on_invalid_input() {
        let mut state = PickerState::new();
        state.hex_text = "bad".into();
        state.hex_error = Some("color.hex_invalid");
        assert_eq!(state.rgb, DEFAULT_RGB);
        state.set_rgb([1, 2, 3], true);
        assert_eq!(state.hex_text, "#010203");
        assert_eq!(
            (
                state.r_text.as_str(),
                state.g_text.as_str(),
                state.b_text.as_str()
            ),
            ("1", "2", "3")
        );
        assert!(state.hex_error.is_none());
    }
}

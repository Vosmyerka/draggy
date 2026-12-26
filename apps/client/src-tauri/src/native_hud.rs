//! Native Windows Win32 Layered-Window HUD Overlay (`tiny-skia` + `fontdue` + `UpdateLayeredWindow`).
//!
//! Renders all 5 DRAGGY HUD widgets as independent, per-pixel transparent, click-through
//! Win32 layered windows on the CPU with 0% GPU contention — staying locked at 60 FPS even
//! when ATS/ETS2 saturates the GPU at 99% and 90–240 FPS.

use std::sync::{Arc, Mutex};

use crate::state::ClientRuntime;

#[cfg(not(windows))]
pub fn spawn_native_hud(_runtime: Arc<Mutex<ClientRuntime>>) {}

#[cfg(windows)]
pub fn spawn_native_hud(runtime: Arc<Mutex<ClientRuntime>>) {
    std::thread::Builder::new()
        .name("draggy-native-hud".into())
        .spawn(move || {
            win_impl::run_native_hud_loop(runtime);
        })
        .expect("spawn draggy-native-hud thread");
}

#[cfg(windows)]
mod win_impl {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use draggy_core::GateKind;
    use fontdue::{Font, FontSettings, Metrics};
    use tiny_skia::{
        Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, Point,
        SpreadMode, Stroke, StrokeDash, Transform,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HDC,
        SelectObject,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, ClipCursor, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        GetCursorPos, GetSystemMetrics, GetWindowLongW, HWND_TOPMOST, IDC_ARROW, IDC_SIZEALL,
        LoadCursorW, MSG, PM_REMOVE, PeekMessageW, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN,
        SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SetCursor, SetForegroundWindow, SetWindowLongW, SetWindowPos, ShowWindow, TranslateMessage,
        ULW_ALPHA, UpdateLayeredWindow, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use crate::state::{ClientRuntime, HudSnapshot, HudWidgetLayout};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum WidgetKind {
        Speedometer = 0,
        MiniMap = 1,
        Standings = 2,
        Lights = 3,
        SpeedBoard = 4,
    }

    const ALL_WIDGETS: [WidgetKind; 5] = [
        WidgetKind::Speedometer,
        WidgetKind::MiniMap,
        WidgetKind::Standings,
        WidgetKind::Lights,
        WidgetKind::SpeedBoard,
    ];

    struct DragState {
        widget: WidgetKind,
        hwnd: HWND,
        start_cursor_x: i32,
        start_cursor_y: i32,
        orig_x: i32,
        orig_y: i32,
        edit_offset_x: i32,
        edit_offset_y: i32,
    }

    struct HudThreadContext {
        runtime: Arc<Mutex<ClientRuntime>>,
        hwnd_to_widget: HashMap<isize, WidgetKind>,
        widget_sizes: HashMap<WidgetKind, (i32, i32)>,
        widget_edit_offsets: HashMap<WidgetKind, (i32, i32)>,
        backdrop_hwnd: HWND,
        backdrop_reset_rect: (i32, i32, i32, i32),
        backdrop_done_rect: (i32, i32, i32, i32),
        drag: Option<DragState>,
    }

    thread_local! {
        static HUD_CTX: RefCell<Option<HudThreadContext>> = const { RefCell::new(None) };
    }

    struct FontBook {
        regular: Font,
        bold: Font,
        cache: HashMap<(char, u16, bool), (Metrics, Vec<u8>)>,
    }

    impl FontBook {
        fn load() -> Self {
            let load_first = |paths: &[&str]| -> Option<Font> {
                for p in paths {
                    if let Ok(bytes) = std::fs::read(p) {
                        if let Ok(f) = Font::from_bytes(bytes, FontSettings::default()) {
                            return Some(f);
                        }
                    }
                }
                None
            };
            let regular = load_first(&[
                r"C:\Windows\Fonts\segoeui.ttf",
                r"C:\Windows\Fonts\arial.ttf",
                r"C:\Windows\Fonts\tahoma.ttf",
            ])
            .expect("Windows system font not found");
            let bold = load_first(&[
                r"C:\Windows\Fonts\segoeuib.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
                r"C:\Windows\Fonts\tahomabd.ttf",
            ])
            .unwrap_or_else(|| regular.clone());

            Self {
                regular,
                bold,
                cache: HashMap::with_capacity(512),
            }
        }

        fn rasterize(&mut self, ch: char, px: f32, bold: bool) -> &(Metrics, Vec<u8>) {
            let key_px = (px * 10.0).round().clamp(40.0, 1200.0) as u16;
            let key = (ch, key_px, bold);
            if !self.cache.contains_key(&key) {
                let font = if bold { &self.bold } else { &self.regular };
                let res = font.rasterize(ch, key_px as f32 / 10.0);
                self.cache.insert(key, res);
            }
            self.cache.get(&key).unwrap()
        }

        fn measure_width(&mut self, text: &str, px: f32, bold: bool) -> f32 {
            let mut w = 0.0;
            for ch in text.chars() {
                let (m, _) = self.rasterize(ch, px, bold);
                w += m.advance_width;
            }
            w
        }

        fn truncate_to_width(&mut self, text: &str, max_w: f32, px: f32, bold: bool) -> String {
            if self.measure_width(text, px, bold) <= max_w {
                return text.to_string();
            }
            let ell_w = self.measure_width("…", px, bold);
            let mut out = String::new();
            let mut cur_w = 0.0;
            for ch in text.chars() {
                let cw = self.rasterize(ch, px, bold).0.advance_width;
                if cur_w + cw + ell_w > max_w {
                    break;
                }
                out.push(ch);
                cur_w += cw;
            }
            out.push('…');
            out
        }

        /// Draw UTF-8 text onto a premultiplied-RGBA `tiny_skia::Pixmap` with baseline at `baseline_y`.
        fn draw_text(
            &mut self,
            pm: &mut Pixmap,
            text: &str,
            x: f32,
            baseline_y: f32,
            px: f32,
            bold: bool,
            rgba: [u8; 4],
        ) {
            let pw = pm.width() as i32;
            let ph = pm.height() as i32;
            let data = pm.data_mut();

            let sr = rgba[0] as f32 / 255.0;
            let sg = rgba[1] as f32 / 255.0;
            let sb = rgba[2] as f32 / 255.0;
            let sa_base = rgba[3] as f32 / 255.0;

            let mut cursor_x = x;
            for ch in text.chars() {
                let (metrics, bitmap) = self.rasterize(ch, px, bold);
                let gw = metrics.width as i32;
                let gh = metrics.height as i32;
                let gx0 = (cursor_x + metrics.xmin as f32).round() as i32;
                let gy0 = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;

                if gw > 0 && gh > 0 {
                    for row in 0..gh {
                        let py = gy0 + row;
                        if py < 0 || py >= ph {
                            continue;
                        }
                        for col in 0..gw {
                            let px_i = gx0 + col;
                            if px_i < 0 || px_i >= pw {
                                continue;
                            }
                            let cov = bitmap[(row * gw + col) as usize];
                            if cov == 0 {
                                continue;
                            }
                            let sa = (cov as f32 / 255.0) * sa_base;
                            let inv_sa = 1.0 - sa;
                            let idx = ((py * pw + px_i) * 4) as usize;

                            // Premultiplied RGBA source-over blending
                            let dr = data[idx] as f32 / 255.0;
                            let dg = data[idx + 1] as f32 / 255.0;
                            let db = data[idx + 2] as f32 / 255.0;
                            let da = data[idx + 3] as f32 / 255.0;

                            let out_r = sr * sa + dr * inv_sa;
                            let out_g = sg * sa + dg * inv_sa;
                            let out_b = sb * sa + db * inv_sa;
                            let out_a = sa + da * inv_sa;

                            data[idx] = (out_r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                            data[idx + 1] = (out_g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                            data[idx + 2] = (out_b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                            data[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                        }
                    }
                }
                cursor_x += metrics.advance_width;
            }
        }

        fn draw_text_right(
            &mut self,
            pm: &mut Pixmap,
            text: &str,
            right_x: f32,
            baseline_y: f32,
            px: f32,
            bold: bool,
            rgba: [u8; 4],
        ) {
            let w = self.measure_width(text, px, bold);
            self.draw_text(pm, text, right_x - w, baseline_y, px, bold, rgba);
        }

        fn draw_text_center(
            &mut self,
            pm: &mut Pixmap,
            text: &str,
            center_x: f32,
            baseline_y: f32,
            px: f32,
            bold: bool,
            rgba: [u8; 4],
        ) {
            let w = self.measure_width(text, px, bold);
            self.draw_text(pm, text, center_x - w * 0.5, baseline_y, px, bold, rgba);
        }
    }

    fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color::from_rgba8(r, g, b, a)
    }

    fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
        let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
        let k = 0.55228475 * r;
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
        pb.line_to(x, y + r);
        pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        pb.close();
        pb.finish()
    }

    fn fill_rounded_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        if let Some(path) = rounded_rect_path(x, y, w, h, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    fn stroke_rounded_rect(
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        color: Color,
        width: f32,
        dashed: bool,
    ) {
        if let Some(path) = rounded_rect_path(x, y, w, h, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let mut stroke = Stroke {
                width,
                ..Stroke::default()
            };
            if dashed {
                stroke.dash = StrokeDash::new(vec![6.0, 4.0], 0.0);
            }
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    fn stroke_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color, width: f32) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn draw_line(pm: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn resolve_ru(lang: &str) -> bool {
        match lang {
            "ru" => true,
            "en" => false,
            _ => {
                // Default to Russian if system locale is Russian, else English
                #[cfg(windows)]
                {
                    use winreg::RegKey;
                    use winreg::enums::HKEY_CURRENT_USER;
                    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
                        .open_subkey(r"Control Panel\International")
                    {
                        if let Ok(loc) = key.get_value::<String, _>("LocaleName") {
                            return loc.to_ascii_lowercase().starts_with("ru");
                        }
                    }
                }
                false
            }
        }
    }

    fn format_ms(ms: Option<u64>) -> String {
        let Some(v) = ms else {
            return "--.--".into();
        };
        let mins = v / 60_000;
        let secs = (v % 60_000) / 1000;
        let millis = v % 1000;
        if mins > 0 {
            format!("{}:{:02}.{:03}", mins, secs, millis)
        } else {
            format!("{}.{:03}", secs, millis)
        }
    }

    fn format_race_state(state: &str, ru: bool) -> &'static str {
        match state.to_ascii_lowercase().as_str() {
            "idle" | "" => {
                if ru {
                    "ГОТОВ"
                } else {
                    "READY"
                }
            }
            "waitingforstartline" => {
                if ru {
                    "ЖДЁТ СТАРТ"
                } else {
                    "WAIT START"
                }
            }
            "countdown" => {
                if ru {
                    "СВЕТОФОР"
                } else {
                    "COUNTDOWN"
                }
            }
            "staged" => "STAGED",
            "racing" | "running" => {
                if ru {
                    "ЗАЕЗД"
                } else {
                    "RACING"
                }
            }
            "finished" => {
                if ru {
                    "ФИНИШ"
                } else {
                    "FINISHED"
                }
            }
            _ => "LIVE",
        }
    }

    fn is_mph(hud: &HudSnapshot) -> bool {
        match hud.speed_unit.as_str() {
            "mph" => true,
            "kph" => false,
            _ => hud.game.eq_ignore_ascii_case("ATS"),
        }
    }

    fn widget_rect<'a>(layout: &'a HudWidgetLayout, kind: WidgetKind) -> &'a crate::state::WidgetRect {
        match kind {
            WidgetKind::Speedometer => &layout.speedometer,
            WidgetKind::MiniMap => &layout.minimap,
            WidgetKind::Standings => &layout.standings,
            WidgetKind::Lights => &layout.lights,
            WidgetKind::SpeedBoard => &layout.speed_board,
        }
    }

    fn widget_rect_mut<'a>(
        layout: &'a mut HudWidgetLayout,
        kind: WidgetKind,
    ) -> &'a mut crate::state::WidgetRect {
        match kind {
            WidgetKind::Speedometer => &mut layout.speedometer,
            WidgetKind::MiniMap => &mut layout.minimap,
            WidgetKind::Standings => &mut layout.standings,
            WidgetKind::Lights => &mut layout.lights,
            WidgetKind::SpeedBoard => &mut layout.speed_board,
        }
    }

    fn draw_edit_chrome(
        pm: &mut Pixmap,
        fonts: &mut FontBook,
        title: &str,
        visible: bool,
        ru: bool,
        s: f32,
    ) {
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        fill_rounded_rect(pm, 0.0, 0.0, w, h, 12.0 * s, rgba(9, 9, 11, 115));
        stroke_rounded_rect(
            pm,
            1.5,
            1.5,
            w - 3.0,
            h - 3.0,
            12.0 * s,
            rgba(251, 191, 36, 220),
            2.0,
            true,
        );
        fonts.draw_text(
            pm,
            title,
            8.0 * s,
            15.0 * s,
            11.0 * s,
            true,
            [252, 211, 77, 255],
        );
        // Top-right toggle pill
        let pill_w = 54.0 * s;
        let pill_h = 16.0 * s;
        let px = w - pill_w - 6.0 * s;
        let py = 4.0 * s;
        fill_rounded_rect(
            pm,
            px,
            py,
            pill_w,
            pill_h,
            5.0 * s,
            if visible {
                rgba(24, 24, 27, 235)
            } else {
                rgba(239, 68, 68, 180)
            },
        );
        let btn_lbl = if visible {
            if ru { "Скрыть" } else { "Hide" }
        } else if ru {
            "Показать"
        } else {
            "Show"
        };
        fonts.draw_text_center(
            pm,
            btn_lbl,
            px + pill_w * 0.5,
            py + 12.0 * s,
            10.0 * s,
            true,
            [244, 244, 245, 255],
        );
    }

    fn draw_rpm_bar_or_shift_leds(
        pm: &mut Pixmap,
        bar_x: f32,
        bar_y: f32,
        bar_w: f32,
        bar_h: f32,
        rpm_pct: f32,
        shift_lights: bool,
        card_a: u8,
        fg_a: u8,
        s: f32,
    ) {
        if shift_lights {
            const SEGS: usize = 12;
            let gap = 3.0 * s;
            let seg_w = (bar_w - gap * ((SEGS - 1) as f32)) / (SEGS as f32);
            let lit_count = (rpm_pct * (SEGS as f32)).ceil() as usize;
            let redline = rpm_pct >= 0.94;
            let flash_on = if redline {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                (ms / 100) % 2 == 0
            } else {
                false
            };
            for i in 0..SEGS {
                let sx = bar_x + (i as f32) * (seg_w + gap);
                let is_lit = i < lit_count && rpm_pct > 0.02;
                let col = if redline && flash_on {
                    rgba(255, 255, 255, fg_a)
                } else if !is_lit {
                    rgba(39, 39, 42, card_a)
                } else if i < 5 {
                    rgba(52, 211, 153, fg_a)
                } else if i < 9 {
                    rgba(251, 191, 36, fg_a)
                } else {
                    rgba(239, 68, 68, fg_a)
                };
                fill_rounded_rect(pm, sx, bar_y, seg_w, bar_h, (bar_h * 0.45).max(1.5), col);
            }
        } else {
            fill_rounded_rect(pm, bar_x, bar_y, bar_w, bar_h, bar_h * 0.5, rgba(39, 39, 42, card_a));
            if rpm_pct > 0.005 {
                if let Some(path) = rounded_rect_path(bar_x, bar_y, bar_w * rpm_pct, bar_h, bar_h * 0.5) {
                    let mut paint = Paint::default();
                    paint.anti_alias = true;
                    if let Some(grad) = LinearGradient::new(
                        Point::from_xy(bar_x, bar_y),
                        Point::from_xy(bar_x + bar_w, bar_y),
                        vec![
                            GradientStop::new(0.0, rgba(52, 211, 153, fg_a)),
                            GradientStop::new(0.6, rgba(251, 191, 36, fg_a)),
                            GradientStop::new(1.0, rgba(239, 68, 68, fg_a)),
                        ],
                        SpreadMode::Pad,
                        Transform::identity(),
                    ) {
                        paint.shader = grad;
                    }
                    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
    }

    fn render_speedometer(hud: &HudSnapshot, fonts: &mut FontBook, ru: bool) -> Pixmap {
        let s = hud.hud_scale.clamp(0.7, 1.5);
        let edit = hud.overlay_edit_mode;
        let vis = hud.widget_layout.speedometer.visible;
        let alpha_mul = if edit && !vis { 0.4 } else { hud.hud_opacity.clamp(0.35, 1.0) };
        let card_a = (224.0 * alpha_mul).round() as u8;
        let fg_a = (255.0_f32 * if edit && !vis { 0.5 } else { 1.0 }).round() as u8;

        let has_judge_badge = hud.my_status == "dsq"
            || hud.my_status == "dnf"
            || hud.my_penalty_ms > 0;
        let has_ghost = hud.ghost_delta_ms.is_some()
            && (hud.race_state == "racing" || hud.race_state == "running");

        // Compact horizontal strip mode (Item 6)
        if hud.hud_compact {
            let top_pad = if edit { 24.0 } else { 0.0 };
            let mut inner_h = 62.0;
            if has_judge_badge {
                inner_h += 24.0;
            }
            if has_ghost {
                inner_h += 24.0;
            }
            let base_w = 272.0;
            let w = ((base_w + if edit { 10.0 } else { 0.0 }) * s).round().max(140.0) as u32;
            let h = ((inner_h + top_pad + if edit { 10.0 } else { 0.0 }) * s).round().max(54.0) as u32;
            let mut pm = Pixmap::new(w, h).unwrap();

            if edit {
                draw_edit_chrome(
                    &mut pm,
                    fonts,
                    if ru { "Спидометр (Компакт)" } else { "Speedometer (Compact)" },
                    vis,
                    ru,
                    s,
                );
            }

            let ox = if edit { 5.0 * s } else { 0.0 };
            let oy = top_pad * s;
            let cw = base_w * s;
            let ch = inner_h * s;

            fill_rounded_rect(&mut pm, ox, oy, cw, ch, 11.0 * s, rgba(9, 9, 11, card_a));
            stroke_rounded_rect(
                &mut pm,
                ox + 0.5,
                oy + 0.5,
                cw - 1.0,
                ch - 1.0,
                11.0 * s,
                rgba(63, 63, 70, (210.0 * alpha_mul) as u8),
                1.0,
                false,
            );

            let mph = is_mph(hud);
            let spd_val = if mph { hud.speed_kph * 0.621_371 } else { hud.speed_kph };
            let unit = if mph { "MPH" } else { "KM/H" };

            // Speed value
            let spd_str = format!("{}", spd_val.round() as i32);
            fonts.draw_text(&mut pm, &spd_str, ox + 12.0 * s, oy + 34.0 * s, 28.0 * s, true, [251, 191, 36, fg_a]);
            let spd_w = fonts.measure_width(&spd_str, 28.0 * s, true);
            fonts.draw_text(&mut pm, unit, ox + 15.0 * s + spd_w, oy + 32.0 * s, 9.5 * s, true, [161, 161, 170, fg_a]);

            // Gear pill badge
            let gear_x = ox + 106.0 * s;
            let gear_y = oy + 12.0 * s;
            fill_rounded_rect(&mut pm, gear_x, gear_y, 34.0 * s, 26.0 * s, 6.0 * s, rgba(39, 39, 42, card_a));
            stroke_rounded_rect(&mut pm, gear_x, gear_y, 34.0 * s, 26.0 * s, 6.0 * s, rgba(251, 191, 36, 120), 1.0, false);
            fonts.draw_text_center(&mut pm, &format!("G{}", hud.gear), gear_x + 17.0 * s, gear_y + 18.0 * s, 13.0 * s, true, [254, 243, 199, fg_a]);

            // Timer & State (right)
            fonts.draw_text_right(&mut pm, &format_ms(Some(hud.elapsed_ms)), ox + cw - 12.0 * s, oy + 26.0 * s, 18.0 * s, true, [52, 211, 153, fg_a]);
            fonts.draw_text_right(&mut pm, format_race_state(&hud.race_state, ru), ox + cw - 12.0 * s, oy + 40.0 * s, 9.5 * s, true, [161, 161, 170, fg_a]);

            // Sleek RPM bar or toggleable LED Shift Lights
            let bar_x = ox + 12.0 * s;
            let bar_y = oy + 47.0 * s;
            let bar_w = cw - 24.0 * s;
            let bar_h = if hud.hud_shift_lights { 6.5 * s } else { 5.0 * s };
            let rpm_pct = (hud.rpm / hud.rpm_max.max(1000.0)).clamp(0.0, 1.0);
            draw_rpm_bar_or_shift_leds(
                &mut pm,
                bar_x,
                bar_y,
                bar_w,
                bar_h,
                rpm_pct,
                hud.hud_shift_lights,
                card_a,
                fg_a,
                s,
            );

            let mut cy = oy + 58.0 * s;
            if has_judge_badge {
                let is_dsq = hud.my_status == "dsq";
                let is_dnf = hud.my_status == "dnf";
                let (bg, bd, tc) = if is_dsq {
                    (rgba(220, 38, 38, 170), rgba(248, 113, 113, 240), [255, 255, 255, fg_a])
                } else {
                    (rgba(217, 119, 6, 110), rgba(251, 191, 36, 220), [254, 243, 199, fg_a])
                };
                let mut parts: Vec<String> = Vec::new();
                if is_dsq {
                    parts.push("DSQ".into());
                } else if is_dnf {
                    parts.push("DNF".into());
                }
                if hud.my_penalty_ms > 0 {
                    let lbl = if ru { "ШТРАФ" } else { "PENALTY" };
                    parts.push(format!("{} +{:.1}s", lbl, (hud.my_penalty_ms as f64) / 1000.0));
                }
                fill_rounded_rect(&mut pm, bar_x, cy, bar_w, 19.0 * s, 5.0 * s, bg);
                stroke_rounded_rect(&mut pm, bar_x, cy, bar_w, 19.0 * s, 5.0 * s, bd, 1.0, false);
                fonts.draw_text_center(&mut pm, &parts.join(" · "), ox + cw * 0.5, cy + 13.5 * s, 10.5 * s, true, tc);
                cy += 24.0 * s;
            }
            if let Some(delta) = hud.ghost_delta_ms.filter(|_| has_ghost) {
                let faster = delta <= 0;
                let bg = if faster { rgba(16, 185, 129, 55) } else { rgba(239, 68, 68, 55) };
                let tc = if faster { [110, 231, 183, fg_a] } else { [252, 165, 165, fg_a] };
                fill_rounded_rect(&mut pm, bar_x, cy, bar_w, 19.0 * s, 5.0 * s, bg);
                let txt = format!("GHOST {}{:.3}s", if faster { "-" } else { "+" }, (delta.abs() as f64) / 1000.0);
                fonts.draw_text_center(&mut pm, &txt, ox + cw * 0.5, cy + 13.5 * s, 10.5 * s, true, tc);
            }
            return pm;
        }

        let has_free_bar =
            hud.track_mode.as_deref() == Some("free_dragy") && hud.free_dragy_dist_m > 0.0;
        let has_drag = hud.drag_metrics.is_some();
        let has_reaction = hud
            .drag_metrics
            .as_ref()
            .and_then(|d| d.reaction_ms)
            .is_some();
        let has_circuit_footer = !has_drag
            && (hud.best_lap_ms.is_some()
                || hud.last_delta_ms.is_some()
                || hud.last_sector_ms.is_some());

        let top_pad = if edit { 24.0 } else { 0.0 };
        let mut inner_h = 84.0;
        if has_judge_badge {
            inner_h += 26.0;
        }
        if has_ghost {
            inner_h += 28.0;
        }
        if has_free_bar {
            inner_h += 26.0;
        }
        if has_drag {
            inner_h += 120.0;
            if has_reaction {
                inner_h += 26.0;
            }
        } else if has_circuit_footer {
            inner_h += 24.0;
        }

        let w = ((264.0 + if edit { 10.0 } else { 0.0 }) * s).round().max(120.0) as u32;
        let h = ((inner_h + top_pad + if edit { 10.0 } else { 0.0 }) * s)
            .round()
            .max(70.0) as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        if edit {
            draw_edit_chrome(
                &mut pm,
                fonts,
                if ru { "Спидометр" } else { "Speedometer" },
                vis,
                ru,
                s,
            );
        }

        let ox = if edit { 5.0 * s } else { 0.0 };
        let oy = top_pad * s;
        let cw = 264.0 * s;
        let ch = inner_h * s;

        fill_rounded_rect(&mut pm, ox, oy, cw, ch, 12.0 * s, rgba(9, 9, 11, card_a));
        stroke_rounded_rect(
            &mut pm,
            ox + 0.5,
            oy + 0.5,
            cw - 1.0,
            ch - 1.0,
            12.0 * s,
            rgba(63, 63, 70, (210.0 * alpha_mul) as u8),
            1.0,
            false,
        );

        let mph = is_mph(hud);
        let spd_val = if mph {
            hud.speed_kph * 0.621_371
        } else {
            hud.speed_kph
        };
        let unit = if mph { "MPH" } else { "KM/H" };

        // Speed & Gear (left)
        fonts.draw_text(
            &mut pm,
            &format!("{}", spd_val.round() as i32),
            ox + 12.0 * s,
            oy + 38.0 * s,
            34.0 * s,
            true,
            [251, 191, 36, fg_a],
        );
        fonts.draw_text(
            &mut pm,
            &format!("{} · G{}", unit, hud.gear),
            ox + 12.0 * s,
            oy + 53.0 * s,
            10.5 * s,
            false,
            [161, 161, 170, fg_a],
        );

        // Timer & Race State (right)
        fonts.draw_text_right(
            &mut pm,
            &format_ms(Some(hud.elapsed_ms)),
            ox + cw - 12.0 * s,
            oy + 34.0 * s,
            22.0 * s,
            true,
            [52, 211, 153, fg_a],
        );
        fonts.draw_text_right(
            &mut pm,
            format_race_state(&hud.race_state, ru),
            ox + cw - 12.0 * s,
            oy + 51.0 * s,
            10.5 * s,
            true,
            [161, 161, 170, fg_a],
        );

        // Divider
        draw_line(
            &mut pm,
            ox + 12.0 * s,
            oy + 60.0 * s,
            ox + cw - 12.0 * s,
            oy + 60.0 * s,
            rgba(39, 39, 42, card_a),
            1.0,
        );

        // RPM bar or toggleable LED Shift Lights
        let bar_x = ox + 12.0 * s;
        let bar_y = oy + 67.0 * s;
        let bar_w = cw - 24.0 * s;
        let bar_h = if hud.hud_shift_lights { 7.5 * s } else { 6.0 * s };
        let rpm_pct = (hud.rpm / hud.rpm_max.max(1000.0)).clamp(0.0, 1.0);
        draw_rpm_bar_or_shift_leds(
            &mut pm,
            bar_x,
            bar_y,
            bar_w,
            bar_h,
            rpm_pct,
            hud.hud_shift_lights,
            card_a,
            fg_a,
            s,
        );

        let mut cy = oy + 82.0 * s;

        // Player's own Judge Penalty / DSQ / DNF pill
        if has_judge_badge {
            let is_dsq = hud.my_status == "dsq";
            let is_dnf = hud.my_status == "dnf";
            let (bg, bd, tc) = if is_dsq {
                (rgba(220, 38, 38, 170), rgba(248, 113, 113, 240), [255, 255, 255, fg_a])
            } else {
                (rgba(217, 119, 6, 110), rgba(251, 191, 36, 220), [254, 243, 199, fg_a])
            };
            let mut parts: Vec<String> = Vec::new();
            if is_dsq {
                parts.push("DSQ".into());
            } else if is_dnf {
                parts.push("DNF".into());
            }
            if hud.my_penalty_ms > 0 {
                let lbl = if ru { "ШТРАФ" } else { "PENALTY" };
                parts.push(format!("{} +{:.1}s", lbl, (hud.my_penalty_ms as f64) / 1000.0));
            }
            let txt = parts.join(" · ");
            fill_rounded_rect(&mut pm, bar_x, cy, bar_w, 20.0 * s, 6.0 * s, bg);
            stroke_rounded_rect(&mut pm, bar_x, cy, bar_w, 20.0 * s, 6.0 * s, bd, 1.0, false);
            fonts.draw_text_center(&mut pm, &txt, ox + cw * 0.5, cy + 14.0 * s, 11.0 * s, true, tc);
            cy += 26.0 * s;
        }

        // Ghost Delta pill
        if let Some(delta) = hud.ghost_delta_ms.filter(|_| has_ghost) {
            let faster = delta <= 0;
            let bg = if faster {
                rgba(16, 185, 129, 55)
            } else {
                rgba(239, 68, 68, 55)
            };
            let bd = if faster {
                rgba(16, 185, 129, 130)
            } else {
                rgba(239, 68, 68, 130)
            };
            let tc = if faster {
                [110, 231, 183, fg_a]
            } else {
                [252, 165, 165, fg_a]
            };
            fill_rounded_rect(&mut pm, bar_x, cy, bar_w, 22.0 * s, 6.0 * s, bg);
            stroke_rounded_rect(&mut pm, bar_x, cy, bar_w, 22.0 * s, 6.0 * s, bd, 1.0, false);
            let txt = format!(
                "GHOST {}{:.3}s",
                if faster { "-" } else { "+" },
                (delta.abs() as f64) / 1000.0
            );
            fonts.draw_text_center(&mut pm, &txt, ox + cw * 0.5, cy + 15.0 * s, 12.0 * s, true, tc);
            cy += 28.0 * s;
        }

        // Free Dragy progress bar
        if has_free_bar {
            let target = hud.free_dragy_target_m.max(1.0);
            let dist = hud.free_dragy_dist_m.min(target);
            fonts.draw_text(
                &mut pm,
                if ru { "ДИСТАНЦИЯ" } else { "DISTANCE" },
                bar_x,
                cy + 10.0 * s,
                9.5 * s,
                true,
                [161, 161, 170, fg_a],
            );
            fonts.draw_text_right(
                &mut pm,
                &format!("{} / {} {}", dist.round() as i32, target.round() as i32, if ru { "м" } else { "m" }),
                bar_x + bar_w,
                cy + 10.0 * s,
                10.0 * s,
                true,
                [252, 211, 77, fg_a],
            );
            let py = cy + 14.0 * s;
            fill_rounded_rect(&mut pm, bar_x, py, bar_w, 5.0 * s, 2.5 * s, rgba(39, 39, 42, card_a));
            fill_rounded_rect(
                &mut pm,
                bar_x,
                py,
                bar_w * (dist / target).clamp(0.0, 1.0) as f32,
                5.0 * s,
                2.5 * s,
                rgba(251, 191, 36, fg_a),
            );
            cy += 26.0 * s;
        }

        // Drag metrics 2x3 grid
        if let Some(dm) = &hud.drag_metrics {
            let gap = 6.0 * s;
            let cell_w = (bar_w - gap) * 0.5;
            let cell_h = 34.0 * s;
            let cells: [(&str, String, [u8; 4]); 6] = [
                (
                    if mph { "0–60 MPH" } else { "0–100 KM/H" },
                    format_ms(if mph { dm.zero_to_60_mph_ms } else { dm.zero_to_100_kph_ms }),
                    [244, 244, 245, fg_a],
                ),
                (
                    if mph { "40–80 MPH" } else { "60–100 KM/H" },
                    format_ms(if mph { dm.roll_40_80_mph_ms } else { dm.roll_60_100_kph_ms }),
                    [125, 211, 252, fg_a],
                ),
                (
                    "60ft / 1/8 MI",
                    format!("{} / {}", format_ms(dm.sixty_ft_ms), format_ms(dm.eighth_mile_ms)),
                    [244, 244, 245, fg_a],
                ),
                (
                    "1/4 MI (402m)",
                    format_ms(dm.quarter_mile_ms),
                    [252, 211, 77, fg_a],
                ),
                (
                    if mph { "MAX MPH" } else { "MAX KM/H" },
                    format!(
                        "{:.1}",
                        if mph { dm.max_speed_kph * 0.621_371 } else { dm.max_speed_kph }
                    ),
                    [244, 244, 245, fg_a],
                ),
                (
                    "Δ ELEVATION",
                    format!("{:+.1}m", dm.elevation_delta_m),
                    [244, 244, 245, fg_a],
                ),
            ];
            for (idx, (lbl, val, col)) in cells.iter().enumerate() {
                let c = (idx % 2) as f32;
                let r = (idx / 2) as f32;
                let cx = bar_x + c * (cell_w + gap);
                let ry = cy + r * (cell_h + gap);
                fill_rounded_rect(&mut pm, cx, ry, cell_w, cell_h, 6.0 * s, rgba(24, 24, 27, card_a));
                fonts.draw_text(&mut pm, lbl, cx + 7.0 * s, ry + 12.0 * s, 9.0 * s, false, [161, 161, 170, fg_a]);
                fonts.draw_text(&mut pm, val, cx + 7.0 * s, ry + 27.0 * s, 12.0 * s, true, *col);
            }
            cy += 3.0 * (cell_h + gap);

            if let Some(rt_ms) = dm.reaction_ms {
                fill_rounded_rect(&mut pm, bar_x, cy, bar_w, 22.0 * s, 6.0 * s, rgba(245, 158, 11, 45));
                fonts.draw_text(&mut pm, "REACTION TIME", bar_x + 8.0 * s, cy + 15.0 * s, 9.5 * s, true, [252, 211, 77, fg_a]);
                fonts.draw_text_right(
                    &mut pm,
                    &format_ms(Some(rt_ms)),
                    bar_x + bar_w - 8.0 * s,
                    cy + 15.0 * s,
                    11.5 * s,
                    true,
                    [254, 243, 199, fg_a],
                );
            }
        } else if has_circuit_footer {
            let best_txt = format!("Best: {}", format_ms(hud.best_lap_ms));
            fonts.draw_text(&mut pm, &best_txt, bar_x, cy + 14.0 * s, 11.5 * s, true, [52, 211, 153, fg_a]);
            if let Some(delta) = hud.last_delta_ms {
                let txt = format!("{}{}", if delta <= 0 { "-" } else { "+" }, format_ms(Some(delta.unsigned_abs())));
                let col = if delta <= 0 { [110, 231, 183, fg_a] } else { [252, 165, 165, fg_a] };
                fonts.draw_text_right(&mut pm, &txt, bar_x + bar_w, cy + 14.0 * s, 11.5 * s, true, col);
            } else if let Some(sec) = hud.last_sector_ms {
                let txt = format!("SEC {}", format_ms(Some(sec)));
                let col = if hud.last_sector_pb { [192, 132, 252, fg_a] } else { [212, 212, 216, fg_a] };
                fonts.draw_text_right(&mut pm, &txt, bar_x + bar_w, cy + 14.0 * s, 11.5 * s, true, col);
            }
        }

        pm
    }

    fn render_minimap(hud: &HudSnapshot, fonts: &mut FontBook, ru: bool) -> Pixmap {
        let s = hud.hud_scale.clamp(0.7, 1.5);
        let edit = hud.overlay_edit_mode;
        let vis = hud.widget_layout.minimap.visible;
        let alpha_mul = if edit && !vis { 0.4 } else { hud.hud_opacity.clamp(0.35, 1.0) };
        let card_a = (224.0 * alpha_mul).round() as u8;
        let fg_a = (255.0_f32 * if edit && !vis { 0.5 } else { 1.0 }).round() as u8;

        let top_pad = if edit { 24.0 } else { 0.0 };
        let map_sz = 152.0;
        let w = ((map_sz + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let h = ((map_sz + top_pad + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        if edit {
            draw_edit_chrome(
                &mut pm,
                fonts,
                if ru { "Мини-карта" } else { "Mini-Map" },
                vis,
                ru,
                s,
            );
        }

        let ox = if edit { 5.0 * s } else { 0.0 };
        let oy = top_pad * s;
        let sz = map_sz * s;

        fill_rounded_rect(&mut pm, ox, oy, sz, sz, 12.0 * s, rgba(9, 9, 11, card_a));
        stroke_rounded_rect(
            &mut pm,
            ox + 0.5,
            oy + 0.5,
            sz - 1.0,
            sz - 1.0,
            12.0 * s,
            rgba(63, 63, 70, (210.0 * alpha_mul) as u8),
            1.0,
            false,
        );

        // Compute world bounds from gates, start zone, and player position
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_z = f64::INFINITY;
        let mut max_z = f64::NEG_INFINITY;
        let mut extend = |x: f64, z: f64| {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        };
        for g in &hud.map_gates {
            extend(g.a.x, g.a.z);
            extend(g.b.x, g.b.z);
        }
        if let Some(szone) = &hud.map_start_zone {
            extend(szone.center.x - szone.radius_m, szone.center.z - szone.radius_m);
            extend(szone.center.x + szone.radius_m, szone.center.z + szone.radius_m);
        }
        if hud.connected_telemetry {
            extend(hud.pos_x, hud.pos_z);
        }

        if !min_x.is_finite() {
            fonts.draw_text_center(
                &mut pm,
                if ru { "Мини-карта" } else { "Mini-Map" },
                ox + sz * 0.5,
                oy + sz * 0.54,
                11.0 * s,
                false,
                [113, 113, 122, fg_a],
            );
            return pm;
        }

        let span = (max_x - min_x).max(max_z - min_z).max(60.0);
        let cx_w = (min_x + max_x) * 0.5;
        let cz_w = (min_z + max_z) * 0.5;
        let pad = 16.0 * s;
        let scale = ((sz - pad * 2.0) as f64) / span;
        let rotate_map = hud.minimap_rotate && hud.connected_telemetry;
        let rot_cos = (hud.heading_rad as f64).cos();
        let rot_sin = (hud.heading_rad as f64).sin();

        let to_px = |wx: f64, wz: f64| -> (f32, f32) {
            if rotate_map {
                let dx = wx - hud.pos_x;
                let dz = wz - hud.pos_z;
                // Rotate so truck's forward (-sin(h), -cos(h)) maps to screen UP (0, -1)
                let rx = dx * rot_cos - dz * rot_sin;
                let rz = dx * rot_sin + dz * rot_cos;
                (
                    ox + sz * 0.5 + (rx * scale) as f32,
                    oy + sz * 0.5 + (rz * scale) as f32,
                )
            } else {
                (
                    ox + sz * 0.5 + ((wx - cx_w) * scale) as f32,
                    oy + sz * 0.5 + ((wz - cz_w) * scale) as f32,
                )
            }
        };

        // Track asphalt road outline (3-pass layered stroke: dark shoulder -> light curb -> asphalt core)
        if hud.map_gates.len() >= 2 {
            let mut pb = PathBuilder::new();
            for (i, g) in hud.map_gates.iter().enumerate() {
                let (px, py) = to_px((g.a.x + g.b.x) * 0.5, (g.a.z + g.b.z) * 0.5);
                if i == 0 {
                    pb.move_to(px, py);
                } else {
                    pb.line_to(px, py);
                }
            }
            if hud.track_mode.as_deref() == Some("circuit") && hud.map_gates.len() >= 3 {
                pb.close();
            }
            if let Some(path) = pb.finish() {
                let passes = [
                    (8.5 * s, rgba(24, 24, 30, 235)),
                    (5.6 * s, rgba(130, 130, 146, 200)),
                    (3.4 * s, rgba(48, 48, 58, 240)),
                ];
                for (w_stroke, col) in passes {
                    let mut paint = Paint::default();
                    paint.set_color(col);
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: w_stroke,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }

        // Start zone circle
        if let Some(szone) = &hud.map_start_zone {
            let (sx, sy) = to_px(szone.center.x, szone.center.z);
            let sr = ((szone.radius_m * scale) as f32).clamp(4.0 * s, 26.0 * s);
            fill_circle(&mut pm, sx, sy, sr, rgba(56, 189, 248, 55));
            stroke_circle(&mut pm, sx, sy, sr, rgba(56, 189, 248, 200), 1.5 * s);
        }

        // Gates
        for g in &hud.map_gates {
            let (ax, ay) = to_px(g.a.x, g.a.z);
            let (bx, by) = to_px(g.b.x, g.b.z);
            let col = match g.kind {
                GateKind::StartFinish => rgba(52, 211, 153, fg_a),
                GateKind::Finish => rgba(251, 191, 36, fg_a),
                _ => rgba(161, 161, 170, fg_a),
            };
            draw_line(&mut pm, ax, ay, bx, by, col, 2.5 * s);
        }

        // Ghost dot with soft glow
        if let (Some(gx), Some(gz)) = (hud.ghost_pos_x, hud.ghost_pos_z) {
            if hud.race_state == "racing" || hud.race_state == "running" {
                let (px, py) = to_px(gx, gz);
                fill_circle(&mut pm, px, py, 6.5 * s, rgba(192, 132, 252, 65));
                fill_circle(&mut pm, px, py, 3.8 * s, rgba(192, 132, 252, fg_a));
            }
        }

        // Opponents with position numbers
        for opp in &hud.standings {
            if Some(&opp.driver_id) == hud.my_driver_id.as_ref() {
                continue;
            }
            if opp.pos_x != 0.0 || opp.pos_z != 0.0 {
                let (px, py) = to_px(opp.pos_x, opp.pos_z);
                if px >= ox + 4.0 && px <= ox + sz - 4.0 && py >= oy + 4.0 && py <= oy + sz - 4.0 {
                    fill_circle(&mut pm, px, py, 6.0 * s, rgba(14, 165, 233, fg_a));
                    stroke_circle(&mut pm, px, py, 6.0 * s, rgba(9, 9, 11, 220), 1.0 * s);
                    fonts.draw_text_center(
                        &mut pm,
                        &format!("{}", opp.position),
                        px,
                        py + 3.2 * s,
                        8.5 * s,
                        true,
                        [9, 9, 11, fg_a],
                    );
                }
            }
        }

        // Player directional arrow with soft amber glow
        if hud.connected_telemetry {
            let (px, py) = to_px(hud.pos_x, hud.pos_z);
            fill_circle(&mut pm, px, py, 10.5 * s, rgba(251, 191, 36, 55));
            let (fx, fz) = if rotate_map {
                (0.0_f32, -1.0_f32)
            } else {
                let h = hud.heading_rad;
                (-h.sin(), -h.cos())
            };
            let rx = -fz;
            let rz = fx;
            let r = 6.5 * s;
            let mut pb = PathBuilder::new();
            pb.move_to(px + fx * r, py + fz * r);
            pb.line_to(px - fx * r * 0.65 + rx * r * 0.65, py - fz * r * 0.65 + rz * r * 0.65);
            pb.line_to(px - fx * r * 0.65 - rx * r * 0.65, py - fz * r * 0.65 - rz * r * 0.65);
            pb.close();
            if let Some(path) = pb.finish() {
                let mut paint = Paint::default();
                paint.set_color(rgba(251, 191, 36, fg_a));
                paint.anti_alias = true;
                pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }

        // Compass / orientation badge
        fonts.draw_text(
            &mut pm,
            if rotate_map { "HDG" } else { "N" },
            ox + 7.0 * s,
            oy + 13.0 * s,
            8.5 * s,
            true,
            [161, 161, 170, 200],
        );

        pm
    }

    fn render_standings(hud: &HudSnapshot, fonts: &mut FontBook, ru: bool) -> Pixmap {
        let s = hud.hud_scale.clamp(0.7, 1.5);
        let edit = hud.overlay_edit_mode;
        let vis = hud.widget_layout.standings.visible;
        let alpha_mul = if edit && !vis { 0.4 } else { hud.hud_opacity.clamp(0.35, 1.0) };
        let card_a = (224.0 * alpha_mul).round() as u8;
        let fg_a = (255.0_f32 * if edit && !vis { 0.5 } else { 1.0 }).round() as u8;

        let rows = hud.standings.len().min(8);
        let top_pad = if edit { 24.0 } else { 0.0 };
        let inner_h = 34.0 + (rows.max(1) as f32) * 24.0 + 8.0;
        let w = ((288.0 + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let h = ((inner_h + top_pad + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        if edit {
            draw_edit_chrome(&mut pm, fonts, "Live Timing", vis, ru, s);
        }

        let ox = if edit { 5.0 * s } else { 0.0 };
        let oy = top_pad * s;
        let cw = 288.0 * s;
        let ch = inner_h * s;

        fill_rounded_rect(&mut pm, ox, oy, cw, ch, 12.0 * s, rgba(9, 9, 11, card_a));
        stroke_rounded_rect(
            &mut pm,
            ox + 0.5,
            oy + 0.5,
            cw - 1.0,
            ch - 1.0,
            12.0 * s,
            rgba(63, 63, 70, (210.0 * alpha_mul) as u8),
            1.0,
            false,
        );

        let title = match &hud.room_code {
            Some(rc) => format!("LIVE TIMING · {}", rc),
            None => "LIVE TIMING".into(),
        };
        fonts.draw_text(&mut pm, &title, ox + 10.0 * s, oy + 19.0 * s, 10.5 * s, true, [251, 191, 36, fg_a]);
        let lap_txt = format!("LAP {}/{}", hud.current_lap.max(1), hud.total_laps.max(1));
        fonts.draw_text_right(&mut pm, &lap_txt, ox + cw - 10.0 * s, oy + 19.0 * s, 10.5 * s, true, [161, 161, 170, fg_a]);
        draw_line(&mut pm, ox + 10.0 * s, oy + 26.0 * s, ox + cw - 10.0 * s, oy + 26.0 * s, rgba(39, 39, 42, card_a), 1.0);

        if rows == 0 {
            fonts.draw_text_center(
                &mut pm,
                if ru { "Таблица позиций (мультиплеер)" } else { "Live Standings (multiplayer)" },
                ox + cw * 0.5,
                oy + 48.0 * s,
                11.0 * s,
                false,
                [113, 113, 122, fg_a],
            );
        } else {
            for (idx, row) in hud.standings.iter().take(8).enumerate() {
                let ry = oy + 32.0 * s + (idx as f32) * 24.0 * s;
                let rx = ox + 10.0 * s;
                let rw = cw - 20.0 * s;
                let rh = 20.0 * s;
                let is_me = Some(&row.driver_id) == hud.my_driver_id.as_ref();
                let show_fs = row.false_start
                    && (hud.is_host
                        || hud.is_judge
                        || is_me);
                let is_dsq = matches!(row.status, draggy_core::DriverStatus::Dsq);
                let is_dnf = matches!(row.status, draggy_core::DriverStatus::Dnf);

                // Row background (highlighted for self!)
                let row_bg = if is_me {
                    rgba(245, 158, 11, 44)
                } else {
                    rgba(24, 24, 27, card_a)
                };
                fill_rounded_rect(&mut pm, rx, ry, rw, rh, 5.0 * s, row_bg);
                if is_me {
                    stroke_rounded_rect(&mut pm, rx + 0.5, ry + 0.5, rw - 1.0, rh - 1.0, 5.0 * s, rgba(251, 191, 36, 150), 1.0, false);
                }

                // Colored vertical left accent strip (P1 gold / P2 silver / P3 bronze / DSQ red / DNF amber / Running emerald)
                let accent = if is_dsq || show_fs {
                    rgba(239, 68, 68, fg_a)
                } else if is_dnf {
                    rgba(245, 158, 11, fg_a)
                } else if row.position == 1 {
                    rgba(251, 191, 36, fg_a)
                } else if row.position == 2 {
                    rgba(203, 213, 225, fg_a)
                } else if row.position == 3 {
                    rgba(217, 119, 6, fg_a)
                } else {
                    rgba(52, 211, 153, fg_a)
                };
                fill_rounded_rect(&mut pm, rx, ry + 2.0 * s, 3.0 * s, rh - 4.0 * s, 1.5 * s, accent);

                let pos_col = if row.position == 1 {
                    [251, 191, 36, fg_a]
                } else if row.position == 2 {
                    [226, 232, 240, fg_a]
                } else if row.position == 3 {
                    [245, 158, 11, fg_a]
                } else {
                    [161, 161, 170, fg_a]
                };
                fonts.draw_text(&mut pm, &format!("{}", row.position), rx + 7.0 * s, ry + 14.0 * s, 11.5 * s, true, pos_col);

                // Optional PB/best-lap purple dot
                if row.best_lap_ms.is_some() {
                    fill_circle(&mut pm, rx + 21.0 * s, ry + 10.0 * s, 2.5 * s, rgba(192, 132, 252, fg_a));
                }

                let name_x = rx + if row.best_lap_ms.is_some() { 27.0 } else { 23.0 } * s;
                let name = fonts.truncate_to_width(&row.name, rw - 116.0 * s, 11.5 * s, true);
                let name_col = if is_me { [254, 243, 199, fg_a] } else { [244, 244, 245, fg_a] };
                fonts.draw_text(&mut pm, &name, name_x, ry + 14.0 * s, 11.5 * s, true, name_col);

                // Right-side badge or gap
                if show_fs || is_dsq || is_dnf {
                    let (badge_txt, badge_bg) = if show_fs {
                        ("FS!", rgba(220, 38, 38, 235))
                    } else if is_dsq {
                        ("DSQ", rgba(220, 38, 38, 225))
                    } else {
                        ("DNF", rgba(217, 119, 6, 225))
                    };
                    let bw = 34.0 * s;
                    let bx = rx + rw - bw - 4.0 * s;
                    fill_rounded_rect(&mut pm, bx, ry + 2.5 * s, bw, 15.0 * s, 4.0 * s, badge_bg);
                    fonts.draw_text_center(&mut pm, badge_txt, bx + bw * 0.5, ry + 13.5 * s, 9.5 * s, true, [255, 255, 255, fg_a]);
                } else {
                    let mut right_edge = rx + rw - 6.0 * s;
                    if row.penalty_ms > 0 {
                        let pen_txt = format!("+{}s", (row.penalty_ms as f64 / 1000.0).round() as u64);
                        let pw = (fonts.measure_width(&pen_txt, 9.0 * s, true) + 8.0 * s).max(24.0 * s);
                        let px = right_edge - pw;
                        fill_rounded_rect(&mut pm, px, ry + 3.0 * s, pw, 14.0 * s, 4.0 * s, rgba(217, 119, 6, 185));
                        fonts.draw_text_center(&mut pm, &pen_txt, px + pw * 0.5, ry + 13.0 * s, 9.0 * s, true, [255, 255, 255, fg_a]);
                        right_edge = px - 4.0 * s;
                    }
                    let gap = if row.position == 1 {
                        "LEADER".into()
                    } else if let Some(g) = row.gap_to_leader_ms {
                        format!("+{}", format_ms(Some(g.unsigned_abs())))
                    } else {
                        "--".into()
                    };
                    let gap_col = if row.position == 1 {
                        [252, 211, 77, fg_a]
                    } else {
                        [212, 212, 216, fg_a]
                    };
                    fonts.draw_text_right(&mut pm, &gap, right_edge, ry + 14.0 * s, 10.5 * s, false, gap_col);
                }
            }
        }

        pm
    }

    fn render_lights(hud: &HudSnapshot, fonts: &mut FontBook, ru: bool) -> Pixmap {
        let s = hud.hud_scale.clamp(0.7, 1.5);
        let edit = hud.overlay_edit_mode;
        let vis = hud.widget_layout.lights.visible;
        let alpha_mul = if edit && !vis { 0.4 } else { hud.hud_opacity.clamp(0.35, 1.0) };
        let card_a = (232.0 * alpha_mul).round() as u8;
        let fg_a = (255.0_f32 * if edit && !vis { 0.5 } else { 1.0 }).round() as u8;

        let drag_tree = hud.lights_style == "drag_tree";
        let top_pad = if edit { 24.0 } else { 0.0 };
        let foul_h = if hud.false_start { 28.0 } else { 0.0 };
        let (base_w, base_h): (f32, f32) = if drag_tree { (128.0, 152.0) } else { (216.0, 48.0) };

        let w = ((base_w.max(if edit { 150.0 } else { base_w }) + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let h = ((base_h + foul_h + top_pad + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        if edit {
            draw_edit_chrome(
                &mut pm,
                fonts,
                if ru { "Светофор" } else { "Lights" },
                vis,
                ru,
                s,
            );
        }

        let ox = (w as f32 - base_w * s) * 0.5;
        let oy = top_pad * s;
        let cw = base_w * s;
        let ch = base_h * s;

        fill_rounded_rect(&mut pm, ox, oy, cw, ch, 14.0 * s, rgba(9, 9, 11, card_a));
        stroke_rounded_rect(&mut pm, ox + 0.5, oy + 0.5, cw - 1.0, ch - 1.0, 14.0 * s, rgba(82, 82, 91, card_a), 1.0, false);

        if drag_tree {
            fonts.draw_text_center(&mut pm, "STAGE", ox + cw * 0.5, oy + 17.0 * s, 9.5 * s, true, [161, 161, 170, fg_a]);
            fill_circle(&mut pm, ox + 24.0 * s, oy + 13.0 * s, 4.5 * s, rgba(252, 211, 77, fg_a));
            fill_circle(&mut pm, ox + cw - 24.0 * s, oy + 13.0 * s, 4.5 * s, rgba(252, 211, 77, fg_a));
            for stage in 1..=3 {
                let lit = hud.lights_active != 6
                    && ((stage == 1 && (hud.lights_active >= 1 || edit))
                        || (stage == 2 && (hud.lights_active >= 3 || edit))
                        || (stage == 3 && hud.lights_active >= 5));
                let col = if lit { rgba(251, 191, 36, fg_a) } else { rgba(39, 39, 42, card_a) };
                let ly = oy + 20.0 * s + (stage as f32) * 28.0 * s;
                fill_circle(&mut pm, ox + cw * 0.34, ly, 9.5 * s, col);
                fill_circle(&mut pm, ox + cw * 0.66, ly, 9.5 * s, col);
            }
            let by = oy + 132.0 * s;
            let green_on = hud.lights_active == 6 && !hud.false_start;
            let red_on = hud.false_start;
            fill_circle(
                &mut pm,
                ox + cw * 0.34,
                by,
                11.0 * s,
                if green_on { rgba(52, 211, 153, fg_a) } else { rgba(39, 39, 42, card_a) },
            );
            fill_circle(
                &mut pm,
                ox + cw * 0.66,
                by,
                11.0 * s,
                if red_on { rgba(239, 68, 68, fg_a) } else { rgba(39, 39, 42, card_a) },
            );
        } else {
            for idx in 1..=5 {
                let cx = ox + 26.0 * s + ((idx - 1) as f32) * 41.0 * s;
                let cy = oy + ch * 0.5;
                let col = if hud.lights_active == 6 {
                    rgba(52, 211, 153, fg_a)
                } else if hud.lights_active >= idx || (edit && idx <= 3) {
                    rgba(239, 68, 68, fg_a)
                } else {
                    rgba(39, 39, 42, card_a)
                };
                if hud.lights_active == 6 || hud.lights_active >= idx || (edit && idx <= 3) {
                    let glow = if hud.lights_active == 6 {
                        rgba(52, 211, 153, 70)
                    } else {
                        rgba(239, 68, 68, 70)
                    };
                    fill_circle(&mut pm, cx, cy, 16.0 * s, glow);
                }
                fill_circle(&mut pm, cx, cy, 12.0 * s, col);
            }
        }

        if hud.false_start {
            let fy = oy + ch + 4.0 * s;
            fill_rounded_rect(&mut pm, ox + 12.0 * s, fy, cw - 24.0 * s, 22.0 * s, 6.0 * s, rgba(220, 38, 38, 240));
            fonts.draw_text_center(
                &mut pm,
                if ru { "ФАЛЬСТАРТ!" } else { "FALSE START!" },
                ox + cw * 0.5,
                fy + 15.0 * s,
                11.5 * s,
                true,
                [255, 255, 255, 255],
            );
        }

        pm
    }

    fn render_speed_board(hud: &HudSnapshot, fonts: &mut FontBook, ru: bool) -> Pixmap {
        let s = hud.hud_scale.clamp(0.7, 1.5);
        let edit = hud.overlay_edit_mode;
        let vis = hud.widget_layout.speed_board.visible;
        let alpha_mul = if edit && !vis { 0.4 } else { hud.hud_opacity.clamp(0.35, 1.0) };
        let card_a = (224.0 * alpha_mul).round() as u8;
        let fg_a = (255.0_f32 * if edit && !vis { 0.5 } else { 1.0 }).round() as u8;

        let rows = hud.standings.len().min(10);
        let top_pad = if edit { 24.0 } else { 0.0 };
        let inner_h = 34.0 + (rows.max(1) as f32) * 32.0 + 8.0;
        let w = ((292.0 + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let h = ((inner_h + top_pad + if edit { 10.0 } else { 0.0 }) * s).round() as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        if edit {
            draw_edit_chrome(
                &mut pm,
                fonts,
                if ru { "Скорости" } else { "Speed Board" },
                vis,
                ru,
                s,
            );
        }

        let ox = if edit { 5.0 * s } else { 0.0 };
        let oy = top_pad * s;
        let cw = 292.0 * s;
        let ch = inner_h * s;

        fill_rounded_rect(&mut pm, ox, oy, cw, ch, 12.0 * s, rgba(9, 9, 11, card_a));
        stroke_rounded_rect(
            &mut pm,
            ox + 0.5,
            oy + 0.5,
            cw - 1.0,
            ch - 1.0,
            12.0 * s,
            rgba(63, 63, 70, (210.0 * alpha_mul) as u8),
            1.0,
            false,
        );

        let mph = is_mph(hud);
        let unit = if mph { "MPH" } else { "KM/H" };
        let max_ref = if mph { 130.0 } else { 210.0 };

        fonts.draw_text(
            &mut pm,
            if ru { "⚡ СКОРОСТЬ УЧАСТНИКОВ" } else { "⚡ LIVE SPEED BOARD" },
            ox + 10.0 * s,
            oy + 19.0 * s,
            10.5 * s,
            true,
            [56, 189, 248, fg_a],
        );
        fonts.draw_text_right(&mut pm, unit, ox + cw - 10.0 * s, oy + 19.0 * s, 10.5 * s, true, [161, 161, 170, fg_a]);
        draw_line(&mut pm, ox + 10.0 * s, oy + 26.0 * s, ox + cw - 10.0 * s, oy + 26.0 * s, rgba(39, 39, 42, card_a), 1.0);

        if rows == 0 {
            fonts.draw_text_center(
                &mut pm,
                if ru { "Таблица скоростей (мультиплеер)" } else { "Live speeds (multiplayer)" },
                ox + cw * 0.5,
                oy + 50.0 * s,
                11.0 * s,
                false,
                [113, 113, 122, fg_a],
            );
        } else {
            for (idx, row) in hud.standings.iter().take(10).enumerate() {
                let ry = oy + 32.0 * s + (idx as f32) * 32.0 * s;
                let rx = ox + 10.0 * s;
                let rw = cw - 20.0 * s;
                fill_rounded_rect(&mut pm, rx, ry, rw, 28.0 * s, 6.0 * s, rgba(24, 24, 27, card_a));

                let pos_col = if row.position == 1 {
                    [251, 191, 36, fg_a]
                } else {
                    [161, 161, 170, fg_a]
                };
                fonts.draw_text(&mut pm, &format!("P{}", row.position), rx + 6.0 * s, ry + 14.0 * s, 11.0 * s, true, pos_col);
                let name = fonts.truncate_to_width(&row.name, rw - 110.0 * s, 11.5 * s, true);
                fonts.draw_text(&mut pm, &name, rx + 30.0 * s, ry + 14.0 * s, 11.5 * s, true, [244, 244, 245, fg_a]);

                let val = if mph { row.speed_kph * 0.621_371 } else { row.speed_kph };
                fonts.draw_text_right(
                    &mut pm,
                    &format!("{} {}", val.round() as i32, unit),
                    rx + rw - 6.0 * s,
                    ry + 14.0 * s,
                    11.5 * s,
                    true,
                    [125, 211, 252, fg_a],
                );

                // Speed bar
                let bx = rx + 6.0 * s;
                let by = ry + 20.0 * s;
                let bw = rw - 12.0 * s;
                let pct = (val / max_ref).clamp(0.0, 1.0);
                fill_rounded_rect(&mut pm, bx, by, bw, 4.0 * s, 2.0 * s, rgba(39, 39, 42, card_a));
                if pct > 0.005 {
                    fill_rounded_rect(&mut pm, bx, by, bw * pct, 4.0 * s, 2.0 * s, rgba(56, 189, 248, fg_a));
                }
            }
        }

        pm
    }

    /// Blit a premultiplied-RGBA `tiny_skia::Pixmap` to a Win32 `WS_EX_LAYERED` window.
    unsafe fn present_pixmap(hwnd: HWND, x: i32, y: i32, pm: &Pixmap) {
        let w = pm.width() as i32;
        let h = pm.height() as i32;
        if w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            let mem_dc: HDC = CreateCompatibleDC(null_mut());
            if mem_dc.is_null() {
                return;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed(); 1],
            };
            let mut bits_ptr: *mut c_void = null_mut();
            let hbm = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, null_mut(), 0);
            if hbm.is_null() || bits_ptr.is_null() {
                DeleteDC(mem_dc);
                return;
            }

            // Convert premultiplied RGBA -> premultiplied BGRA (Win32 DIB format)
            let src = pm.data();
            let dst = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, src.len());
            for (s_px, d_px) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                d_px[0] = s_px[2]; // B
                d_px[1] = s_px[1]; // G
                d_px[2] = s_px[0]; // R
                d_px[3] = s_px[3]; // A
            }

            let old_obj = SelectObject(mem_dc, hbm as *mut c_void);
            let dst_pt = POINT { x, y };
            let src_pt = POINT { x: 0, y: 0 };
            let sz = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            let _ = UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &dst_pt,
                &sz,
                mem_dc,
                &src_pt,
                0,
                &blend,
                ULW_ALPHA,
            );

            SelectObject(mem_dc, old_obj);
            DeleteObject(hbm as *mut c_void);
            DeleteDC(mem_dc);
        }
    }

    fn render_announcement(text: &str, kind: &str, progress: f32, fonts: &mut FontBook, s: f32) -> Pixmap {
        let tw = fonts.measure_width(text, 14.5 * s, true);
        let pad = 6.0 * s;
        let card_w = (tw + 76.0 * s).clamp(260.0 * s, 720.0 * s);
        let card_h = 48.0 * s;
        let w = (card_w + pad * 2.0).round() as u32;
        let h = (card_h + pad * 2.0).round() as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        let (glow, bg, border, accent, icon_txt, fg) = match kind {
            "red_flag" => (
                rgba(239, 68, 68, 70),
                rgba(69, 10, 10, 244),
                rgba(248, 113, 113, 255),
                rgba(239, 68, 68, 255),
                "!",
                [255, 255, 255, 255],
            ),
            "warn" => (
                rgba(245, 158, 11, 65),
                rgba(69, 26, 3, 244),
                rgba(251, 191, 36, 255),
                rgba(251, 191, 36, 255),
                "!",
                [254, 243, 199, 255],
            ),
            _ => (
                rgba(56, 189, 248, 65),
                rgba(8, 47, 73, 244),
                rgba(56, 189, 248, 255),
                rgba(56, 189, 248, 255),
                "i",
                [240, 249, 255, 255],
            ),
        };

        // Soft outer glow + dark shadow for contrast over bright sky
        fill_rounded_rect(&mut pm, 1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0, 15.0 * s, glow);
        fill_rounded_rect(&mut pm, pad, pad, card_w, card_h, 12.0 * s, bg);
        stroke_rounded_rect(&mut pm, pad + 0.5, pad + 0.5, card_w - 1.0, card_h - 1.0, 12.0 * s, border, 1.8, false);

        // Left circular icon badge
        let icx = pad + 22.0 * s;
        let icy = pad + 21.0 * s;
        fill_circle(&mut pm, icx, icy, 11.0 * s, accent);
        fonts.draw_text_center(&mut pm, icon_txt, icx, icy + 5.0 * s, 13.5 * s, true, [9, 9, 11, 255]);

        // Message text
        let text_x = pad + 42.0 * s;
        let clipped = fonts.truncate_to_width(text, card_w - 56.0 * s, 14.5 * s, true);
        fonts.draw_text(&mut pm, &clipped, text_x, pad + 27.0 * s, 14.5 * s, true, fg);

        // Remaining-time progress bar along the bottom edge
        let bar_x = pad + 10.0 * s;
        let bar_y = pad + card_h - 7.0 * s;
        let bar_w = card_w - 20.0 * s;
        let bar_h = 3.5 * s;
        fill_rounded_rect(&mut pm, bar_x, bar_y, bar_w, bar_h, 1.8 * s, rgba(255, 255, 255, 35));
        let pct = progress.clamp(0.0, 1.0);
        if pct > 0.01 {
            fill_rounded_rect(&mut pm, bar_x, bar_y, bar_w * pct, bar_h, 1.8 * s, accent);
        }

        pm
    }

    fn render_edit_backdrop(screen_w: i32, screen_h: i32, fonts: &mut FontBook, ru: bool) -> (Pixmap, (i32, i32, i32, i32), (i32, i32, i32, i32)) {
        let w = screen_w.max(800) as u32;
        let h = screen_h.max(600) as u32;
        let mut pm = Pixmap::new(w, h).unwrap();

        // Subtle dark scrim so user immediately sees HUD edit mode is active & captures cursor over game
        fill_rounded_rect(&mut pm, 0.0, 0.0, w as f32, h as f32, 0.0, rgba(9, 9, 11, 72));

        // Top-center floating control bar
        let bar_w = 540.0_f32.min(w as f32 - 32.0);
        let bar_h = 40.0_f32;
        let bar_x = (w as f32 - bar_w) * 0.5;
        let bar_y = 14.0_f32;

        fill_rounded_rect(&mut pm, bar_x, bar_y, bar_w, bar_h, 20.0, rgba(9, 9, 11, 242));
        stroke_rounded_rect(&mut pm, bar_x + 1.0, bar_y + 1.0, bar_w - 2.0, bar_h - 2.0, 20.0, rgba(245, 158, 11, 220), 1.5, false);

        let title = if ru {
            "Режим расстановки HUD — перетащите виджеты"
        } else {
            "HUD Layout Mode — drag widgets to position"
        };
        fonts.draw_text(&mut pm, title, bar_x + 16.0, bar_y + 25.0, 12.0, true, [251, 191, 36, 255]);

        // [Reset] button
        let reset_w = 84.0_f32;
        let done_w = 104.0_f32;
        let btn_h = 26.0_f32;
        let btn_y = bar_y + (bar_h - btn_h) * 0.5;
        let done_x = bar_x + bar_w - done_w - 8.0;
        let reset_x = done_x - reset_w - 8.0;

        fill_rounded_rect(&mut pm, reset_x, btn_y, reset_w, btn_h, 13.0, rgba(39, 39, 42, 255));
        fonts.draw_text_center(
            &mut pm,
            if ru { "Сбросить" } else { "Reset" },
            reset_x + reset_w * 0.5,
            btn_y + 17.5,
            11.0,
            true,
            [228, 228, 231, 255],
        );

        // [Done (F9)] button
        fill_rounded_rect(&mut pm, done_x, btn_y, done_w, btn_h, 13.0, rgba(245, 158, 11, 255));
        fonts.draw_text_center(
            &mut pm,
            if ru { "Готово (F9)" } else { "Done (F9)" },
            done_x + done_w * 0.5,
            btn_y + 17.5,
            11.0,
            true,
            [9, 9, 11, 255],
        );

        let reset_rect = (
            reset_x.round() as i32,
            btn_y.round() as i32,
            (reset_x + reset_w).round() as i32,
            (btn_y + btn_h).round() as i32,
        );
        let done_rect = (
            done_x.round() as i32,
            btn_y.round() as i32,
            (done_x + done_w).round() as i32,
            (btn_y + btn_h).round() as i32,
        );
        (pm, reset_rect, done_rect)
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SETCURSOR => {
                let is_backdrop = HUD_CTX.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .map(|ctx| ctx.backdrop_hwnd == hwnd)
                        .unwrap_or(false)
                });
                unsafe {
                    let cur = LoadCursorW(null_mut(), if is_backdrop { IDC_ARROW } else { IDC_SIZEALL });
                    SetCursor(cur);
                }
                1
            }
            WM_KEYDOWN => {
                if wparam as u16 == VK_ESCAPE {
                    HUD_CTX.with(|cell| {
                        if let Some(ctx) = cell.borrow().as_ref() {
                            if let Ok(mut rt) = ctx.runtime.lock() {
                                if rt.hud.overlay_edit_mode {
                                    rt.hud.overlay_edit_mode = false;
                                    let layout_clone = rt.hud.widget_layout.clone();
                                    crate::persist_widgets_layout_pub(&layout_clone);
                                    rt.push_hud();
                                }
                            }
                        }
                    });
                    return 0;
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam & 0xFFFF) as i16 as i32;
                let ly = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                HUD_CTX.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(ctx) = borrow.as_mut() else {
                        return;
                    };
                    // Handle clicks on the fullscreen edit-mode backdrop bar ([Reset] / [Done])
                    if hwnd == ctx.backdrop_hwnd {
                        let (rx1, ry1, rx2, ry2) = ctx.backdrop_reset_rect;
                        let (dx1, dy1, dx2, dy2) = ctx.backdrop_done_rect;
                        if lx >= rx1 && lx <= rx2 && ly >= ry1 && ly <= ry2 {
                            if let Ok(mut rt) = ctx.runtime.lock() {
                                let fresh = crate::default_layout_for_primary_monitor();
                                crate::persist_widgets_layout_pub(&fresh);
                                rt.hud.widget_layout = fresh;
                                rt.log("INFO", "Позиции всех виджетов HUD сброшены по умолчанию");
                                rt.push_hud();
                            }
                        } else if lx >= dx1 && lx <= dx2 && ly >= dy1 && ly <= dy2 {
                            if let Ok(mut rt) = ctx.runtime.lock() {
                                rt.hud.overlay_edit_mode = false;
                                let layout_clone = rt.hud.widget_layout.clone();
                                crate::persist_widgets_layout_pub(&layout_clone);
                                rt.push_hud();
                            }
                        }
                        return;
                    }
                    let Some(&kind) = ctx.hwnd_to_widget.get(&(hwnd as isize)) else {
                        return;
                    };
                    let (ww, _wh) = ctx.widget_sizes.get(&kind).copied().unwrap_or((240, 120));
                    // Check if user clicked the top-right [Hide/Show] pill in Edit Mode
                    if ly <= 26 && lx >= (ww - 72).max(0) {
                        if let Ok(mut rt) = ctx.runtime.lock() {
                            let r = widget_rect_mut(&mut rt.hud.widget_layout, kind);
                            r.visible = !r.visible;
                            let layout_clone = rt.hud.widget_layout.clone();
                            crate::persist_widgets_layout_pub(&layout_clone);
                            rt.push_hud();
                        }
                        return;
                    }
                    // Otherwise begin dragging this widget
                    let mut pt = POINT { x: 0, y: 0 };
                    unsafe {
                        GetCursorPos(&mut pt);
                        SetCapture(hwnd);
                    }
                    let (orig_x, orig_y) = ctx
                        .runtime
                        .lock()
                        .map(|rt| {
                            let r = widget_rect(&rt.hud.widget_layout, kind);
                            (r.x.round() as i32, r.y.round() as i32)
                        })
                        .unwrap_or((0, 0));
                    let (edit_offset_x, edit_offset_y) = ctx
                        .widget_edit_offsets
                        .get(&kind)
                        .copied()
                        .unwrap_or((0, 0));
                    ctx.drag = Some(DragState {
                        widget: kind,
                        hwnd,
                        start_cursor_x: pt.x,
                        start_cursor_y: pt.y,
                        orig_x,
                        orig_y,
                        edit_offset_x,
                        edit_offset_y,
                    });
                });
                0
            }
            WM_MOUSEMOVE => {
                HUD_CTX.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(ctx) = borrow.as_mut() else {
                        return;
                    };
                    let Some(drag) = &ctx.drag else {
                        return;
                    };
                    if drag.hwnd != hwnd {
                        return;
                    }
                    let mut pt = POINT { x: 0, y: 0 };
                    unsafe {
                        GetCursorPos(&mut pt);
                    }
                    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
                    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
                    let nx = (drag.orig_x + (pt.x - drag.start_cursor_x)).clamp(0, screen_w - 60);
                    let ny = (drag.orig_y + (pt.y - drag.start_cursor_y)).clamp(0, screen_h - 40);
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            nx - drag.edit_offset_x,
                            ny - drag.edit_offset_y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    if let Ok(mut rt) = ctx.runtime.lock() {
                        let r = widget_rect_mut(&mut rt.hud.widget_layout, drag.widget);
                        r.x = nx as f32;
                        r.y = ny as f32;
                    }
                });
                0
            }
            WM_LBUTTONUP => {
                HUD_CTX.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(ctx) = borrow.as_mut() else {
                        return;
                    };
                    if ctx.drag.take().is_some() {
                        unsafe {
                            ReleaseCapture();
                        }
                        if let Ok(mut rt) = ctx.runtime.lock() {
                            let layout_clone = rt.hud.widget_layout.clone();
                            crate::persist_widgets_layout_pub(&layout_clone);
                            rt.push_hud();
                        }
                    }
                });
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn should_show_widget(hud: &HudSnapshot, overlay_visible: bool, kind: WidgetKind) -> bool {
        if !overlay_visible {
            return false;
        }
        if hud.overlay_edit_mode {
            return true;
        }
        if hud.auto_hide_hud && !hud.game_window_focused && !hud.spectator_mode {
            return false;
        }
        let rect = widget_rect(&hud.widget_layout, kind);
        if !rect.visible {
            return false;
        }
        match kind {
            WidgetKind::Speedometer => true,
            WidgetKind::MiniMap => !hud.map_gates.is_empty() || hud.recorder_active,
            WidgetKind::Standings => !hud.standings.is_empty(),
            WidgetKind::Lights => hud.lights_active > 0 || hud.false_start,
            WidgetKind::SpeedBoard => !hud.standings.is_empty(),
        }
    }

    pub fn run_native_hud_loop(runtime: Arc<Mutex<ClientRuntime>>) {
        let mut fonts = FontBook::load();

        let class_name: Vec<u16> = "DRAGGY_NATIVE_HUD_WIDGET\0".encode_utf16().collect();
        let hinstance = unsafe { GetModuleHandleW(null()) };

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_SIZEALL) },
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }

        let ex_base = WS_EX_LAYERED
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_TRANSPARENT;

        let mut hwnds: HashMap<WidgetKind, HWND> = HashMap::new();
        let mut hwnd_to_widget: HashMap<isize, WidgetKind> = HashMap::new();

        for kind in ALL_WIDGETS {
            let title: Vec<u16> = format!("DRAGGY HUD {:?}\0", kind).encode_utf16().collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_base,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    20,
                    20,
                    200,
                    100,
                    null_mut(),
                    null_mut(),
                    hinstance,
                    null(),
                )
            };
            if !hwnd.is_null() {
                hwnds.insert(kind, hwnd);
                hwnd_to_widget.insert(hwnd as isize, kind);
            }
        }

        let backdrop_title: Vec<u16> = "DRAGGY HUD Edit Backdrop\0".encode_utf16().collect();
        let backdrop_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                backdrop_title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1920,
                1080,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };

        HUD_CTX.with(|cell| {
            *cell.borrow_mut() = Some(HudThreadContext {
                runtime: runtime.clone(),
                hwnd_to_widget,
                widget_sizes: HashMap::new(),
                widget_edit_offsets: HashMap::new(),
                backdrop_hwnd,
                backdrop_reset_rect: (0, 0, 0, 0),
                backdrop_done_rect: (0, 0, 0, 0),
                drag: None,
            });
        });

        let announce_title: Vec<u16> = "DRAGGY HUD Announcement\0".encode_utf16().collect();
        let announce_hwnd = unsafe {
            CreateWindowExW(
                ex_base,
                class_name.as_ptr(),
                announce_title.as_ptr(),
                WS_POPUP,
                0,
                0,
                400,
                48,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        let mut last_announce_shown = false;
        let mut last_announce_seq: u64 = 0;

        let mut last_edit_mode = false;
        let mut last_shown: HashMap<WidgetKind, bool> = HashMap::new();
        let frame_dur = Duration::from_millis(16); // ~60 FPS cap

        loop {
            let tick_start = Instant::now();

            // Drain all pending Win32 messages (dragging, clicks in edit mode)
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            let (hud, overlay_visible) = {
                let Ok(rt) = runtime.lock() else {
                    std::thread::sleep(frame_dur);
                    continue;
                };
                (rt.hud.clone(), rt.overlay_visible)
            };

            let ru = resolve_ru(&hud.language);

            // Toggle edit-mode backdrop, cursor release, and WS_EX_TRANSPARENT/NOACTIVATE
            if hud.overlay_edit_mode != last_edit_mode {
                last_edit_mode = hud.overlay_edit_mode;
                if hud.overlay_edit_mode {
                    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
                    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
                    let (pm, reset_rect, done_rect) = render_edit_backdrop(screen_w, screen_h, &mut fonts, ru);
                    HUD_CTX.with(|cell| {
                        if let Some(ctx) = cell.borrow_mut().as_mut() {
                            ctx.backdrop_reset_rect = reset_rect;
                            ctx.backdrop_done_rect = done_rect;
                        }
                    });
                    if !backdrop_hwnd.is_null() {
                        unsafe {
                            ClipCursor(null());
                            present_pixmap(backdrop_hwnd, 0, 0, &pm);
                            ShowWindow(backdrop_hwnd, SW_SHOW);
                            SetWindowPos(
                                backdrop_hwnd,
                                HWND_TOPMOST,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOMOVE,
                            );
                            SetForegroundWindow(backdrop_hwnd);
                            SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                        }
                    }
                    for &hwnd in hwnds.values() {
                        unsafe {
                            let ex = GetWindowLongW(hwnd, -20);
                            let next_ex = ex & !((WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) as i32);
                            SetWindowLongW(hwnd, -20, next_ex);
                            SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
                            );
                        }
                    }
                } else {
                    if !backdrop_hwnd.is_null() {
                        unsafe {
                            ShowWindow(backdrop_hwnd, SW_HIDE);
                        }
                    }
                    for &hwnd in hwnds.values() {
                        unsafe {
                            let ex = GetWindowLongW(hwnd, -20);
                            let next_ex = ex | ((WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) as i32);
                            SetWindowLongW(hwnd, -20, next_ex);
                        }
                    }
                }
            }

            // Keep cursor unclipped while in edit mode in case the game tries to re-clip
            if hud.overlay_edit_mode {
                unsafe {
                    ClipCursor(null());
                }
            }

            for kind in ALL_WIDGETS {
                let Some(&hwnd) = hwnds.get(&kind) else {
                    continue;
                };
                let show = should_show_widget(&hud, overlay_visible, kind);
                let prev_show = last_shown.get(&kind).copied().unwrap_or(false);

                if !show {
                    if prev_show {
                        unsafe {
                            ShowWindow(hwnd, SW_HIDE);
                        }
                        last_shown.insert(kind, false);
                    }
                    continue;
                }

                let pm = match kind {
                    WidgetKind::Speedometer => render_speedometer(&hud, &mut fonts, ru),
                    WidgetKind::MiniMap => render_minimap(&hud, &mut fonts, ru),
                    WidgetKind::Standings => render_standings(&hud, &mut fonts, ru),
                    WidgetKind::Lights => render_lights(&hud, &mut fonts, ru),
                    WidgetKind::SpeedBoard => render_speed_board(&hud, &mut fonts, ru),
                };

                let s = hud.hud_scale.clamp(0.7, 1.5);
                let (edit_off_x, edit_off_y) = if hud.overlay_edit_mode {
                    let ox = if kind == WidgetKind::Lights {
                        let base_w = if hud.lights_style == "drag_tree" { 128.0 } else { 216.0 };
                        ((pm.width() as f32 - base_w * s) * 0.5).round() as i32
                    } else {
                        (5.0 * s).round() as i32
                    };
                    let oy = (24.0 * s).round() as i32;
                    (ox, oy)
                } else {
                    (0, 0)
                };

                HUD_CTX.with(|cell| {
                    if let Some(ctx) = cell.borrow_mut().as_mut() {
                        ctx.widget_sizes.insert(kind, (pm.width() as i32, pm.height() as i32));
                        ctx.widget_edit_offsets.insert(kind, (edit_off_x, edit_off_y));
                    }
                });

                let rect = widget_rect(&hud.widget_layout, kind);
                let wx = rect.x.round() as i32 - edit_off_x;
                let wy = rect.y.round() as i32 - edit_off_y;

                unsafe {
                    present_pixmap(hwnd, wx, wy, &pm);
                    if !prev_show {
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            wx,
                            wy,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                        last_shown.insert(kind, true);
                    }
                }
            }

            // Judge HUD Announcement banner (top-center, click-through, smooth remaining-time bar)
            if !announce_hwnd.is_null() {
                if let Some(ref text) = hud.announcement_text {
                    if overlay_visible && !hud.overlay_edit_mode {
                        let s = hud.hud_scale.clamp(0.7, 1.5);
                        let pm = render_announcement(
                            text,
                            &hud.announcement_kind,
                            hud.announcement_progress,
                            &mut fonts,
                            s,
                        );
                        let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
                        let ax = (screen_w - pm.width() as i32) / 2;
                        let ay = 86;
                        unsafe {
                            present_pixmap(announce_hwnd, ax, ay, &pm);
                            if !last_announce_shown || hud.announcement_seq != last_announce_seq {
                                ShowWindow(announce_hwnd, SW_SHOWNOACTIVATE);
                                SetWindowPos(
                                    announce_hwnd,
                                    HWND_TOPMOST,
                                    ax,
                                    ay,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                                last_announce_shown = true;
                                last_announce_seq = hud.announcement_seq;
                            }
                        }
                    }
                } else if last_announce_shown {
                    unsafe {
                        ShowWindow(announce_hwnd, SW_HIDE);
                    }
                    last_announce_shown = false;
                }
            }

            let spent = tick_start.elapsed();
            if spent < frame_dur {
                std::thread::sleep(frame_dur - spent);
            }
        }
    }
}

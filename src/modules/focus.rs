use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

extern "system" {
    fn MessageBeep(utype: u32) -> i32;
}
const MB_OK_BEEP: u32 = 0x0000_0000;

use crate::metrics::SystemSnapshot;
use crate::ui::canvas::{Canvas, Fonts, RectPx, Rgba};
use crate::ui::layout::scale_px;

use super::{hit_test, PanelModule};

const SHORT_LBL: [u16; 5] = [
    b'F' as u16,
    b'O' as u16,
    b'C' as u16,
    b'U' as u16,
    b'S' as u16,
];
const PRESETS_MIN: [u32; 3] = [25, 50, 5];

pub struct FocusModule {
    remaining_secs: u32,
    total_secs: u32,
    running: bool,
    finished: bool,
    caffeine: bool,
}

impl Drop for FocusModule {
    fn drop(&mut self) {
        if self.caffeine {
            unsafe {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }
}

impl FocusModule {
    pub fn new() -> Self {
        Self {
            remaining_secs: 25 * 60,
            total_secs: 25 * 60,
            running: false,
            finished: false,
            caffeine: false,
        }
    }

    pub fn set_preset_minutes(&mut self, mins: u32) {
        let secs = mins.max(1) * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.running = false;
        self.finished = false;
    }

    pub fn toggle_caffeine(&mut self) {
        self.caffeine = !self.caffeine;
        unsafe {
            if self.caffeine {
                let _ = SetThreadExecutionState(
                    ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
                );
            } else {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }

    fn fmt_mm_ss(secs: u32, out: &mut [u16]) -> usize {
        let m = secs / 60;
        let s = secs % 60;
        let mut pos = 0usize;
        if m >= 100 {
            out[pos] = (b'0' as u32 + (m / 100)) as u16;
            pos += 1;
        }
        out[pos] = (b'0' as u32 + ((m / 10) % 10)) as u16;
        pos += 1;
        out[pos] = (b'0' as u32 + (m % 10)) as u16;
        pos += 1;
        out[pos] = b':' as u16;
        pos += 1;
        out[pos] = (b'0' as u32 + (s / 10)) as u16;
        pos += 1;
        out[pos] = (b'0' as u32 + (s % 10)) as u16;
        pos + 1
    }

    fn preset_rects(bounds: RectPx, dpi: u32) -> [RectPx; 3] {
        let pad_x = scale_px(14, dpi);
        let y = bounds.y + scale_px(90, dpi);
        let w = scale_px(42, dpi);
        let h = scale_px(26, dpi);
        let gap = scale_px(6, dpi);
        [
            RectPx::new(bounds.x + pad_x, y, w, h),
            RectPx::new(bounds.x + pad_x + w + gap, y, w, h),
            RectPx::new(bounds.x + pad_x + (w + gap) * 2, y, w, h),
        ]
    }

    fn action_rects(bounds: RectPx, dpi: u32) -> (RectPx, RectPx) {
        let pad_x = scale_px(14, dpi);
        let y = bounds.y + scale_px(90, dpi);
        let h = scale_px(26, dpi);
        let reset_w = scale_px(48, dpi);
        let gap = scale_px(6, dpi);
        let start_w = scale_px(64, dpi);
        let reset = RectPx::new(bounds.x + bounds.w - pad_x - reset_w, y, reset_w, h);
        let start = RectPx::new(reset.x - gap - start_w, y, start_w, h);
        (start, reset)
    }

    fn caffeine_rect(bounds: RectPx, dpi: u32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let h = scale_px(32, dpi);
        RectPx::new(
            bounds.x + pad_x,
            bounds.y + bounds.h - scale_px(44, dpi),
            (bounds.w - pad_x * 2).max(1),
            h,
        )
    }
}

impl PanelModule for FocusModule {
    fn short_label(&self) -> &'static [u16] {
        &SHORT_LBL
    }

    fn on_expand(&mut self, _hwnd: HWND) {}

    fn on_collapse(&mut self) {}

    fn update(&mut self, _hwnd: HWND, _snapshot: &SystemSnapshot) -> bool {
        false
    }

    fn tick_collapsed(&mut self) -> bool {
        if !self.running {
            return false;
        }
        if self.remaining_secs > 0 {
            self.remaining_secs -= 1;
            if self.remaining_secs == 0 {
                self.running = false;
                self.finished = true;
                unsafe {
                    let _ = MessageBeep(MB_OK_BEEP);
                }
            }
            return true;
        }
        false
    }

    fn compact_badge(&self, out: &mut [u16; 16]) -> (usize, Rgba) {
        if self.running {
            let len = Self::fmt_mm_ss(self.remaining_secs, out);
            (len, Rgba::new(251, 191, 36, 255))
        } else if self.finished {
            const DONE: [u16; 4] = [b'D' as u16, b'O' as u16, b'N' as u16, b'E' as u16];
            out[..4].copy_from_slice(&DONE);
            (4, Rgba::new(52, 211, 153, 255))
        } else if self.caffeine {
            const AWAKE: [u16; 5] = [
                b'A' as u16,
                b'W' as u16,
                b'A' as u16,
                b'K' as u16,
                b'E' as u16,
            ];
            out[..5].copy_from_slice(&AWAKE);
            (5, Rgba::new(52, 211, 153, 255))
        } else {
            (0, Rgba::new(0, 0, 0, 0))
        }
    }

    fn on_hotkey_toggle(&mut self) -> bool {
        self.toggle_caffeine();
        true
    }

    fn on_click(&mut self, _hwnd: HWND, x: i32, y: i32, bounds: RectPx, dpi: u32) -> bool {
        let presets = Self::preset_rects(bounds, dpi);
        for (i, rect) in presets.iter().enumerate() {
            if hit_test(x, y, *rect) {
                self.set_preset_minutes(PRESETS_MIN[i]);
                return true;
            }
        }
        let (start_btn, reset_btn) = Self::action_rects(bounds, dpi);
        if hit_test(x, y, start_btn) {
            if self.remaining_secs == 0 {
                self.remaining_secs = self.total_secs;
            }
            self.finished = false;
            self.running = !self.running;
            return true;
        }
        if hit_test(x, y, reset_btn) {
            self.remaining_secs = self.total_secs;
            self.running = false;
            self.finished = false;
            return true;
        }
        if hit_test(x, y, Self::caffeine_rect(bounds, dpi)) {
            self.toggle_caffeine();
            return true;
        }
        false
    }

    fn render(
        &self,
        canvas: &mut Canvas,
        fonts: &Fonts,
        bounds: RectPx,
        dpi: u32,
        _snapshot: &SystemSnapshot,
        opacity: f32,
    ) {
        if opacity <= 0.02 || bounds.h <= scale_px(16, dpi) {
            return;
        }

        let pad_x = scale_px(14, dpi);
        let content_x = bounds.x + pad_x;
        let content_w = (bounds.w - pad_x * 2).max(1);
        let header_h = scale_px(22, dpi);

        let title_color = Rgba::new(168, 176, 194, 255).with_alpha(opacity);
        let value_color = Rgba::new(242, 244, 248, 255).with_alpha(opacity);
        let muted_color = Rgba::new(132, 140, 158, 255).with_alpha(opacity);
        let amber = Rgba::new(251, 191, 36, 250).with_alpha(opacity);
        let green = Rgba::new(52, 211, 153, 245).with_alpha(opacity);
        let pill_bg = Rgba::new(255, 255, 255, 20).with_alpha(opacity);

        const HEADER: [u16; 16] = [
            b'F' as u16,
            b'O' as u16,
            b'C' as u16,
            b'U' as u16,
            b'S' as u16,
            b' ' as u16,
            b'&' as u16,
            b' ' as u16,
            b'C' as u16,
            b'A' as u16,
            b'F' as u16,
            b'F' as u16,
            b'E' as u16,
            b'I' as u16,
            b'N' as u16,
            b'E' as u16,
        ];
        canvas.draw_text(
            &HEADER,
            RectPx::new(
                content_x,
                bounds.y + scale_px(2, dpi),
                (content_w * 3) / 4,
                header_h,
            ),
            fonts.title_hfont(),
            title_color,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        const ST_RUN: [u16; 7] = [
            b'R' as u16,
            b'u' as u16,
            b'n' as u16,
            b'n' as u16,
            b'i' as u16,
            b'n' as u16,
            b'g' as u16,
        ];
        const ST_DONE: [u16; 4] = [b'D' as u16, b'o' as u16, b'n' as u16, b'e' as u16];
        const ST_IDLE: [u16; 5] = [
            b'R' as u16,
            b'e' as u16,
            b'a' as u16,
            b'd' as u16,
            b'y' as u16,
        ];
        let (st_lbl, st_col): (&[u16], Rgba) = if self.running {
            (&ST_RUN, amber)
        } else if self.finished {
            (&ST_DONE, green)
        } else {
            (&ST_IDLE, muted_color)
        };
        canvas.draw_text(
            st_lbl,
            RectPx::new(
                content_x + content_w / 2,
                bounds.y + scale_px(2, dpi),
                content_w - content_w / 2,
                header_h,
            ),
            fonts.title_hfont(),
            st_col,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Countdown card + progress bar
        let card_y = bounds.y + header_h + scale_px(6, dpi);
        let card_h = scale_px(52, dpi);
        canvas.fill_rounded_rect(
            RectPx::new(content_x, card_y, content_w, card_h),
            scale_px(10, dpi) as f32,
            Rgba::new(255, 255, 255, 14).with_alpha(opacity),
        );

        let mut time_buf = [0u16; 16];
        let tlen = Self::fmt_mm_ss(self.remaining_secs, &mut time_buf);
        canvas.draw_text(
            &time_buf[..tlen],
            RectPx::new(
                content_x,
                card_y + scale_px(6, dpi),
                content_w,
                scale_px(30, dpi),
            ),
            fonts.value.0,
            if self.running {
                amber
            } else if self.finished {
                green
            } else {
                value_color
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let bar_x = content_x + scale_px(16, dpi);
        let bar_w = (content_w - scale_px(32, dpi)).max(1);
        let bar_y = card_y + card_h - scale_px(10, dpi);
        let bar_h = scale_px(4, dpi).max(2);
        canvas.fill_rounded_rect(
            RectPx::new(bar_x, bar_y, bar_w, bar_h),
            bar_h as f32 * 0.5,
            Rgba::new(255, 255, 255, 24).with_alpha(opacity),
        );
        let ratio = (self.remaining_secs as f32 / self.total_secs.max(1) as f32).clamp(0.0, 1.0);
        let fill_w = (bar_w as f32 * ratio).round() as i32;
        if fill_w > 0 {
            canvas.fill_rounded_rect(
                RectPx::new(bar_x, bar_y, fill_w.max(bar_h), bar_h),
                bar_h as f32 * 0.5,
                if self.running { amber } else { green },
            );
        }

        // Preset buttons & Start/Reset
        let presets = Self::preset_rects(bounds, dpi);
        const P25: [u16; 3] = [b'2' as u16, b'5' as u16, b'm' as u16];
        const P50: [u16; 3] = [b'5' as u16, b'0' as u16, b'm' as u16];
        const P05: [u16; 2] = [b'5' as u16, b'm' as u16];
        let plbls: [&[u16]; 3] = [&P25, &P50, &P05];
        for (i, rect) in presets.iter().enumerate() {
            let active = self.total_secs == PRESETS_MIN[i] * 60;
            canvas.fill_rounded_rect(
                *rect,
                scale_px(6, dpi) as f32,
                if active {
                    Rgba::new(251, 191, 36, 48).with_alpha(opacity)
                } else {
                    pill_bg
                },
            );
            canvas.draw_text(
                plbls[i],
                *rect,
                fonts.title_hfont(),
                if active { amber } else { muted_color },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        let (start_btn, reset_btn) = Self::action_rects(bounds, dpi);
        canvas.fill_rounded_rect(
            start_btn,
            scale_px(6, dpi) as f32,
            if self.running {
                Rgba::new(251, 191, 36, 56).with_alpha(opacity)
            } else {
                Rgba::new(52, 211, 153, 56).with_alpha(opacity)
            },
        );
        const L_START: [u16; 5] = [
            b'S' as u16,
            b't' as u16,
            b'a' as u16,
            b'r' as u16,
            b't' as u16,
        ];
        const L_PAUSE: [u16; 5] = [
            b'P' as u16,
            b'a' as u16,
            b'u' as u16,
            b's' as u16,
            b'e' as u16,
        ];
        canvas.draw_text(
            if self.running { &L_PAUSE } else { &L_START },
            start_btn,
            fonts.title_hfont(),
            if self.running { amber } else { green },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        canvas.fill_rounded_rect(reset_btn, scale_px(6, dpi) as f32, pill_bg);
        const L_RESET: [u16; 5] = [
            b'R' as u16,
            b'e' as u16,
            b's' as u16,
            b'e' as u16,
            b't' as u16,
        ];
        canvas.draw_text(
            &L_RESET,
            reset_btn,
            fonts.title_hfont(),
            muted_color,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Caffeine toggle bar
        let caf = Self::caffeine_rect(bounds, dpi);
        canvas.fill_rounded_rect(
            caf,
            scale_px(8, dpi) as f32,
            if self.caffeine {
                Rgba::new(52, 211, 153, 46).with_alpha(opacity)
            } else {
                pill_bg
            },
        );
        let msg = if self.caffeine {
            "Caffeine · Giữ sáng màn hình: ON"
        } else {
            "Caffeine · Giữ sáng màn hình: OFF"
        };
        let mut buf = [0u16; 48];
        let mut n = 0usize;
        for ch in msg.encode_utf16() {
            if n >= buf.len() {
                break;
            }
            buf[n] = ch;
            n += 1;
        }
        canvas.draw_text(
            &buf[..n],
            caf,
            fonts.row_bold_hfont(),
            if self.caffeine { green } else { muted_color },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_timer_countdown_preset_and_badge() {
        let mut m = FocusModule::new();
        let mut buf = [0u16; 16];
        assert_eq!(m.compact_badge(&mut buf).0, 0);

        m.set_preset_minutes(5);
        assert_eq!(m.remaining_secs, 300);
        m.running = true;
        assert!(m.tick_collapsed());
        assert_eq!(m.remaining_secs, 299);
        let (len, _) = m.compact_badge(&mut buf);
        assert_eq!(String::from_utf16_lossy(&buf[..len]), "04:59");

        m.remaining_secs = 1;
        assert!(m.tick_collapsed());
        assert!(!m.running);
        assert!(m.finished);
        let (len, _) = m.compact_badge(&mut buf);
        assert_eq!(String::from_utf16_lossy(&buf[..len]), "DONE");
    }
}

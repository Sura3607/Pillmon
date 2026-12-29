use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};

use crate::metrics::net::{NetReader, NetSample};
use crate::metrics::SystemSnapshot;
use crate::ui::canvas::{Canvas, Fonts, RectPx, Rgba};
use crate::ui::layout::scale_px;

use super::{hit_test, PanelModule};

const HIST_LEN: usize = 24;
const SHORT_LBL: [u16; 3] = [b'N' as u16, b'E' as u16, b'T' as u16];

pub struct NetworkModule {
    reader: NetReader,
    last: NetSample,
    down_hist: [u32; HIST_LEN],
    up_hist: [u32; HIST_LEN],
}

impl NetworkModule {
    pub fn new() -> Self {
        Self {
            reader: NetReader::new(),
            last: NetSample::default(),
            down_hist: [0; HIST_LEN],
            up_hist: [0; HIST_LEN],
        }
    }

    #[inline]
    fn push_ascii(buf: &mut [u16; 64], pos: &mut usize, s: &[u8]) {
        for &b in s {
            if *pos >= buf.len() {
                break;
            }
            buf[*pos] = b as u16;
            *pos += 1;
        }
    }

    fn push_u64(buf: &mut [u16; 64], pos: &mut usize, mut n: u64) {
        let mut digits = [0u16; 20];
        let mut dlen = 0usize;
        if n == 0 {
            digits[0] = b'0' as u16;
            dlen = 1;
        } else {
            while n > 0 {
                digits[dlen] = (b'0' as u64 + (n % 10)) as u16;
                dlen += 1;
                n /= 10;
            }
        }
        for i in (0..dlen).rev() {
            if *pos >= buf.len() {
                break;
            }
            buf[*pos] = digits[i];
            *pos += 1;
        }
    }

    fn fmt_rate(bps: u64, buf: &mut [u16; 64]) -> usize {
        let mut pos = 0usize;
        const KB: f64 = 1024.0;
        const MB: f64 = 1024.0 * 1024.0;
        if bps as f64 >= MB {
            let scaled = ((bps as f64 / MB) * 10.0).round() as u64;
            Self::push_u64(buf, &mut pos, scaled / 10);
            Self::push_ascii(buf, &mut pos, b".");
            Self::push_u64(buf, &mut pos, scaled % 10);
            Self::push_ascii(buf, &mut pos, b" MB/s");
        } else if bps as f64 >= KB {
            Self::push_u64(buf, &mut pos, (bps as f64 / KB).round() as u64);
            Self::push_ascii(buf, &mut pos, b" KB/s");
        } else {
            Self::push_u64(buf, &mut pos, bps);
            Self::push_ascii(buf, &mut pos, b" B/s");
        }
        pos
    }

    fn fmt_total(bytes: u64, buf: &mut [u16; 64], pos: &mut usize) {
        const MB: f64 = 1024.0 * 1024.0;
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        if bytes as f64 >= GB {
            let scaled = ((bytes as f64 / GB) * 100.0).round() as u64;
            Self::push_u64(buf, pos, scaled / 100);
            Self::push_ascii(buf, pos, b".");
            let frac = scaled % 100;
            if frac < 10 {
                Self::push_ascii(buf, pos, b"0");
            }
            Self::push_u64(buf, pos, frac);
            Self::push_ascii(buf, pos, b" GB");
        } else {
            Self::push_u64(buf, pos, (bytes as f64 / MB).round() as u64);
            Self::push_ascii(buf, pos, b" MB");
        }
    }

    fn reset_btn_rect(bounds: RectPx, dpi: u32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let btn_w = scale_px(44, dpi);
        let btn_h = scale_px(18, dpi);
        RectPx::new(
            bounds.x + bounds.w - pad_x - btn_w,
            bounds.y + scale_px(4, dpi),
            btn_w,
            btn_h,
        )
    }

    fn push_history(&mut self, down_bps: u64, up_bps: u64) {
        self.down_hist.rotate_left(1);
        self.up_hist.rotate_left(1);
        self.down_hist[HIST_LEN - 1] = (down_bps / 1024).min(u32::MAX as u64) as u32;
        self.up_hist[HIST_LEN - 1] = (up_bps / 1024).min(u32::MAX as u64) as u32;
    }
}

impl PanelModule for NetworkModule {
    fn short_label(&self) -> &'static [u16] {
        &SHORT_LBL
    }

    fn on_expand(&mut self, _hwnd: HWND) {
        self.reader.reset_baseline();
        self.last = self.reader.sample();
    }

    fn on_collapse(&mut self) {
        self.reader.reset_baseline();
    }

    fn update(&mut self, _hwnd: HWND, _snapshot: &SystemSnapshot) -> bool {
        let next = self.reader.sample();
        self.push_history(next.down_bps, next.up_bps);
        self.last = next;
        true
    }

    fn on_click(&mut self, _hwnd: HWND, x: i32, y: i32, bounds: RectPx, dpi: u32) -> bool {
        let btn = Self::reset_btn_rect(bounds, dpi);
        if hit_test(x, y, btn) {
            self.reader.reset_session();
            self.down_hist = [0; HIST_LEN];
            self.up_hist = [0; HIST_LEN];
            self.last.session_down = 0;
            self.last.session_up = 0;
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
        let muted_color = Rgba::new(132, 140, 158, 255).with_alpha(opacity);
        let down_col = Rgba::new(96, 165, 250, 240).with_alpha(opacity);
        let up_col = Rgba::new(52, 211, 153, 240).with_alpha(opacity);
        let card_bg = Rgba::new(255, 255, 255, 16).with_alpha(opacity);

        const HEADER: [u16; 7] = [
            b'N' as u16,
            b'E' as u16,
            b'T' as u16,
            b'W' as u16,
            b'O' as u16,
            b'R' as u16,
            b'K' as u16,
        ];
        canvas.draw_text(
            &HEADER,
            RectPx::new(
                content_x,
                bounds.y + scale_px(2, dpi),
                content_w / 2,
                header_h,
            ),
            fonts.title_hfont(),
            title_color,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let reset_btn = Self::reset_btn_rect(bounds, dpi);
        canvas.fill_rounded_rect(reset_btn, scale_px(5, dpi) as f32, card_bg);
        const RESET_LBL: [u16; 5] = [
            b'R' as u16,
            b'e' as u16,
            b's' as u16,
            b'e' as u16,
            b't' as u16,
        ];
        canvas.draw_text(
            &RESET_LBL,
            reset_btn,
            fonts.title_hfont(),
            muted_color,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Dual speed cards
        let gap = scale_px(8, dpi);
        let card_w = (content_w - gap) / 2;
        let card_h = scale_px(48, dpi);
        let card_y = bounds.y + header_h + scale_px(6, dpi);
        let down_card = RectPx::new(content_x, card_y, card_w, card_h);
        let up_card = RectPx::new(content_x + card_w + gap, card_y, card_w, card_h);
        canvas.fill_rounded_rect(down_card, scale_px(8, dpi) as f32, card_bg);
        canvas.fill_rounded_rect(up_card, scale_px(8, dpi) as f32, card_bg);

        let mut buf = [0u16; 64];
        const DOWN_LBL: [u16; 10] = [
            0x2193,
            b' ' as u16,
            b'D' as u16,
            b'O' as u16,
            b'W' as u16,
            b'N' as u16,
            b'L' as u16,
            b'O' as u16,
            b'A' as u16,
            b'D' as u16,
        ];
        const UP_LBL: [u16; 8] = [
            0x2191,
            b' ' as u16,
            b'U' as u16,
            b'P' as u16,
            b'L' as u16,
            b'O' as u16,
            b'A' as u16,
            b'D' as u16,
        ];

        canvas.draw_text(
            &DOWN_LBL,
            RectPx::new(
                down_card.x + scale_px(10, dpi),
                card_y + scale_px(5, dpi),
                card_w - scale_px(20, dpi),
                scale_px(16, dpi),
            ),
            fonts.title_hfont(),
            down_col,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let dlen = Self::fmt_rate(self.last.down_bps, &mut buf);
        canvas.draw_text(
            &buf[..dlen],
            RectPx::new(
                down_card.x + scale_px(10, dpi),
                card_y + scale_px(22, dpi),
                card_w - scale_px(20, dpi),
                scale_px(22, dpi),
            ),
            fonts.value.0,
            Rgba::new(242, 244, 248, 255).with_alpha(opacity),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        canvas.draw_text(
            &UP_LBL,
            RectPx::new(
                up_card.x + scale_px(10, dpi),
                card_y + scale_px(5, dpi),
                card_w - scale_px(20, dpi),
                scale_px(16, dpi),
            ),
            fonts.title_hfont(),
            up_col,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let ulen = Self::fmt_rate(self.last.up_bps, &mut buf);
        canvas.draw_text(
            &buf[..ulen],
            RectPx::new(
                up_card.x + scale_px(10, dpi),
                card_y + scale_px(22, dpi),
                card_w - scale_px(20, dpi),
                scale_px(22, dpi),
            ),
            fonts.value.0,
            Rgba::new(242, 244, 248, 255).with_alpha(opacity),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // 24-bar Sparkline chart
        let chart_y = card_y + card_h + scale_px(12, dpi);
        let chart_h = scale_px(56, dpi);
        canvas.fill_rounded_rect(
            RectPx::new(content_x, chart_y, content_w, chart_h),
            scale_px(8, dpi) as f32,
            Rgba::new(255, 255, 255, 10).with_alpha(opacity),
        );

        let mut peak = 100u32; // minimum 100 KB/s scale
        for i in 0..HIST_LEN {
            peak = peak.max(self.down_hist[i]).max(self.up_hist[i]);
        }

        let inner_pad = scale_px(8, dpi);
        let plot_x = content_x + inner_pad;
        let plot_w = (content_w - inner_pad * 2).max(1);
        let plot_h = (chart_h - inner_pad * 2).max(4);
        let slot_w = plot_w as f32 / HIST_LEN as f32;
        let bar_w = (slot_w * 0.55).floor().max(2.0) as i32;

        for i in 0..HIST_LEN {
            let bx = plot_x + (i as f32 * slot_w).round() as i32;
            let down_v = self.down_hist[i];
            let up_v = self.up_hist[i];

            let dh = ((down_v as f32 / peak as f32) * plot_h as f32).round() as i32;
            let dh = dh.max(if down_v > 0 { 2 } else { 1 }).min(plot_h);
            canvas.fill_rounded_rect(
                RectPx::new(bx, chart_y + inner_pad + plot_h - dh, bar_w, dh),
                1.0,
                Rgba::new(96, 165, 250, 175).with_alpha(opacity),
            );

            if up_v > 0 {
                let uh = ((up_v as f32 / peak as f32) * plot_h as f32).round() as i32;
                let uh = uh.max(2).min(plot_h);
                canvas.fill_rect(
                    RectPx::new(
                        bx,
                        chart_y + inner_pad + plot_h - uh,
                        bar_w,
                        scale_px(2, dpi).max(2),
                    ),
                    up_col,
                );
            }
        }

        // Footer: Session totals
        let foot_y = chart_y + chart_h + scale_px(8, dpi);
        let mut pos = 0usize;
        Self::push_ascii(&mut buf, &mut pos, b"Session:  ");
        if pos < buf.len() {
            buf[pos] = 0x2193;
            pos += 1;
        }
        Self::push_ascii(&mut buf, &mut pos, b" ");
        Self::fmt_total(self.last.session_down, &mut buf, &mut pos);
        Self::push_ascii(&mut buf, &mut pos, b"   ");
        if pos < buf.len() {
            buf[pos] = 0x2191;
            pos += 1;
        }
        Self::push_ascii(&mut buf, &mut pos, b" ");
        Self::fmt_total(self.last.session_up, &mut buf, &mut pos);

        canvas.draw_text(
            &buf[..pos],
            RectPx::new(content_x, foot_y, content_w, scale_px(18, dpi)),
            fonts.row_hfont(),
            muted_color,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

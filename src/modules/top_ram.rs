use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};
use windows::Win32::System::SystemInformation::GetTickCount;

use crate::metrics::processes::{collect_top_ram_apps, terminate_app_by_name_u16, AppRamEntry};
use crate::metrics::SystemSnapshot;
use crate::ui::canvas::{Canvas, Fonts, RectPx, Rgba};
use crate::ui::layout::scale_px;

use super::{hit_test, PanelModule};

const MAX_APPS: usize = 5;
const KILL_CONFIRM_MS: u32 = 2500;
const SHORT_LBL: [u16; 3] = [b'R' as u16, b'A' as u16, b'M' as u16];

pub struct TopRamModule {
    // Both buffers remain empty (capacity 0) whenever collapsed to strictly honor AGENTS.md.
    entries: Vec<AppRamEntry>,
    scratch_entries: Vec<AppRamEntry>,
    confirm_idx: Option<usize>,
    confirm_expire_tick: u32,
}

impl TopRamModule {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            scratch_entries: Vec::new(),
            confirm_idx: None,
            confirm_expire_tick: 0,
        }
    }

    #[inline]
    fn push_ascii(buf: &mut [u16; 96], pos: &mut usize, s: &[u8]) {
        for &b in s {
            if *pos >= buf.len() {
                break;
            }
            buf[*pos] = b as u16;
            *pos += 1;
        }
    }

    fn push_u64(buf: &mut [u16; 96], pos: &mut usize, mut n: u64) {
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

    fn push_fixed1(buf: &mut [u16; 96], pos: &mut usize, val: f64) {
        let scaled = (val.max(0.0) * 10.0).round() as u64;
        Self::push_u64(buf, pos, scaled / 10);
        Self::push_ascii(buf, pos, b".");
        Self::push_u64(buf, pos, scaled % 10);
    }

    fn push_fixed2(buf: &mut [u16; 96], pos: &mut usize, val: f64) {
        let scaled = (val.max(0.0) * 100.0).round() as u64;
        Self::push_u64(buf, pos, scaled / 100);
        Self::push_ascii(buf, pos, b".");
        let frac = scaled % 100;
        if frac < 10 {
            Self::push_ascii(buf, pos, b"0");
        }
        Self::push_u64(buf, pos, frac);
    }

    fn fmt_gb_pair_u16(used_bytes: u64, total_bytes: u64, buf: &mut [u16; 96]) -> usize {
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        let mut pos = 0usize;
        Self::push_fixed1(buf, &mut pos, used_bytes as f64 / GB);
        Self::push_ascii(buf, &mut pos, b" / ");
        Self::push_fixed1(buf, &mut pos, total_bytes as f64 / GB);
        Self::push_ascii(buf, &mut pos, b" GB");
        pos
    }

    fn fmt_bytes_u16(bytes: u64, buf: &mut [u16; 96]) -> usize {
        const MB: f64 = 1024.0 * 1024.0;
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        let mut pos = 0usize;
        if bytes as f64 >= GB {
            Self::push_fixed2(buf, &mut pos, bytes as f64 / GB);
            Self::push_ascii(buf, &mut pos, b" GB");
        } else {
            let mb = (bytes as f64 / MB).round() as u64;
            Self::push_u64(buf, &mut pos, mb);
            Self::push_ascii(buf, &mut pos, b" MB");
        }
        pos
    }

    fn fmt_name_with_count_u16(entry: &AppRamEntry, buf: &mut [u16; 96]) -> usize {
        let name = entry.name_slice();
        let copy_len = name.len().min(buf.len());
        buf[..copy_len].copy_from_slice(&name[..copy_len]);
        let mut pos = copy_len;
        if entry.proc_count > 1 {
            Self::push_ascii(buf, &mut pos, b" (");
            Self::push_u64(buf, &mut pos, entry.proc_count as u64);
            Self::push_ascii(buf, &mut pos, b")");
        }
        pos
    }

    fn kill_btn_rect(bounds: RectPx, dpi: u32, row_y: i32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let btn_w = scale_px(36, dpi);
        let btn_h = scale_px(17, dpi);
        RectPx::new(
            bounds.x + bounds.w - pad_x - btn_w,
            row_y + scale_px(1, dpi),
            btn_w,
            btn_h,
        )
    }

    fn is_confirming(&self, idx: usize) -> bool {
        if self.confirm_idx != Some(idx) {
            return false;
        }
        let now = unsafe { GetTickCount() };
        self.confirm_expire_tick.wrapping_sub(now) < KILL_CONFIRM_MS + 1000
    }
}

impl PanelModule for TopRamModule {
    fn short_label(&self) -> &'static [u16] {
        &SHORT_LBL
    }

    fn on_expand(&mut self, _hwnd: HWND) {
        self.confirm_idx = None;
        collect_top_ram_apps(MAX_APPS, &mut self.entries);
    }

    fn on_collapse(&mut self) {
        self.confirm_idx = None;
        self.entries = Vec::new();
        self.scratch_entries = Vec::new();
    }

    fn update(&mut self, _hwnd: HWND, _snapshot: &SystemSnapshot) -> bool {
        if let Some(ci) = self.confirm_idx {
            if !self.is_confirming(ci) {
                self.confirm_idx = None;
            }
        }
        if self.scratch_entries.capacity() < MAX_APPS {
            self.scratch_entries
                .reserve(MAX_APPS - self.scratch_entries.capacity());
        }
        collect_top_ram_apps(MAX_APPS, &mut self.scratch_entries);
        if self.scratch_entries != self.entries {
            core::mem::swap(&mut self.entries, &mut self.scratch_entries);
            true
        } else {
            false
        }
    }

    fn on_click(&mut self, _hwnd: HWND, x: i32, y: i32, bounds: RectPx, dpi: u32) -> bool {
        let header_h = scale_px(22, dpi);
        let row_start_y = bounds.y + header_h + scale_px(6, dpi);
        let row_step = scale_px(29, dpi);

        for idx in 0..self.entries.len() {
            let ry = row_start_y + idx as i32 * row_step;
            let btn = Self::kill_btn_rect(bounds, dpi, ry);
            if hit_test(x, y, btn) {
                if self.is_confirming(idx) {
                    let target = self.entries[idx].clone();
                    let _ = terminate_app_by_name_u16(target.name_slice());
                    self.confirm_idx = None;
                    collect_top_ram_apps(MAX_APPS, &mut self.entries);
                } else {
                    self.confirm_idx = Some(idx);
                    self.confirm_expire_tick =
                        unsafe { GetTickCount() }.wrapping_add(KILL_CONFIRM_MS);
                }
                return true;
            }
        }
        if self.confirm_idx.is_some() {
            self.confirm_idx = None;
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
        snapshot: &SystemSnapshot,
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
        let bar_bg = Rgba::new(255, 255, 255, 24).with_alpha(opacity);
        let bar_fg = Rgba::new(96, 165, 250, 220).with_alpha(opacity);
        let btn_bg = Rgba::new(255, 255, 255, 20).with_alpha(opacity);
        let btn_kill_bg = Rgba::new(248, 113, 113, 210).with_alpha(opacity);

        let mut u16_buf = [0u16; 96];

        const HEADER_TITLE: [u16; 7] = [
            b'T' as u16,
            b'O' as u16,
            b'P' as u16,
            b' ' as u16,
            b'R' as u16,
            b'A' as u16,
            b'M' as u16,
        ];
        canvas.draw_text(
            &HEADER_TITLE,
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

        let right_len = Self::fmt_gb_pair_u16(
            snapshot.ram_used_bytes,
            snapshot.ram_total_bytes,
            &mut u16_buf,
        );
        canvas.draw_text(
            &u16_buf[..right_len],
            RectPx::new(
                content_x + content_w / 2,
                bounds.y + scale_px(2, dpi),
                content_w - content_w / 2,
                header_h,
            ),
            fonts.row_hfont(),
            muted_color,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let max_bytes = self.entries.first().map(|e| e.bytes).unwrap_or(1).max(1);
        let row_start_y = bounds.y + header_h + scale_px(6, dpi);
        let row_step = scale_px(29, dpi);
        let bar_h = scale_px(3, dpi).max(2);
        let btn_w = scale_px(36, dpi);
        let val_col_w = scale_px(66, dpi);
        let gap = scale_px(6, dpi);
        let name_col_w = (content_w - val_col_w - btn_w - gap * 2).max(1);

        if self.entries.is_empty() {
            const EMPTY: [u16; 12] = [
                0x0110,
                b'a' as u16,
                b'n' as u16,
                b'g' as u16,
                b' ' as u16,
                b'q' as u16,
                b'u' as u16,
                0x00E9,
                b't' as u16,
                b'.' as u16,
                b'.' as u16,
                b'.' as u16,
            ];
            canvas.draw_text(
                &EMPTY,
                RectPx::new(content_x, row_start_y, content_w, scale_px(20, dpi)),
                fonts.row_hfont(),
                muted_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            return;
        }

        const X_LBL: [u16; 1] = [0x00D7]; // '×'
        const KILL_LBL: [u16; 4] = [b'K' as u16, b'i' as u16, b'l' as u16, b'l' as u16];

        for (idx, entry) in self.entries.iter().enumerate() {
            let y = row_start_y + idx as i32 * row_step;
            if y + scale_px(22, dpi) > bounds.y + bounds.h {
                break;
            }

            let n_len = Self::fmt_name_with_count_u16(entry, &mut u16_buf);
            canvas.draw_text(
                &u16_buf[..n_len],
                RectPx::new(content_x, y, name_col_w, scale_px(18, dpi)),
                fonts.row_hfont(),
                value_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );

            let v_len = Self::fmt_bytes_u16(entry.bytes, &mut u16_buf);
            canvas.draw_text(
                &u16_buf[..v_len],
                RectPx::new(
                    content_x + content_w - btn_w - gap - val_col_w,
                    y,
                    val_col_w,
                    scale_px(18, dpi),
                ),
                fonts.row_bold_hfont(),
                value_color,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let btn = Self::kill_btn_rect(bounds, dpi, y);
            let confirming = self.is_confirming(idx);
            canvas.fill_rounded_rect(
                btn,
                scale_px(5, dpi) as f32,
                if confirming { btn_kill_bg } else { btn_bg },
            );
            canvas.draw_text(
                if confirming { &KILL_LBL } else { &X_LBL },
                btn,
                fonts.title_hfont(),
                if confirming {
                    Rgba::new(18, 18, 22, 255).with_alpha(opacity)
                } else {
                    muted_color
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let bar_y = y + scale_px(21, dpi);
            canvas.fill_rounded_rect(
                RectPx::new(content_x, bar_y, content_w, bar_h),
                bar_h as f32 * 0.5,
                bar_bg,
            );
            let ratio = (entry.bytes as f64 / max_bytes as f64).clamp(0.04, 1.0);
            let fill_w = (content_w as f64 * ratio).round() as i32;
            canvas.fill_rounded_rect(
                RectPx::new(content_x, bar_y, fill_w.max(bar_h), bar_h),
                bar_h as f32 * 0.5,
                bar_fg,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_ram_on_demand_shrinks_on_collapse() {
        let mut module = TopRamModule::new();
        assert!(module.entries.is_empty());
        assert_eq!(module.entries.capacity(), 0);
        assert_eq!(module.scratch_entries.capacity(), 0);

        module.on_expand(HWND::default());
        assert!(!module.entries.is_empty(), "expected running processes");

        let _ = module.update(HWND::default(), &SystemSnapshot::default());

        module.on_collapse();
        assert!(module.entries.is_empty());
        assert_eq!(module.entries.capacity(), 0);
        assert_eq!(module.scratch_entries.capacity(), 0);
    }
}

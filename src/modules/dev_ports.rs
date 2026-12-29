use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
};
use windows::Win32::System::SystemInformation::GetTickCount;

use crate::metrics::ports::{collect_listening_ports, open_localhost_port, DevPortEntry};
use crate::metrics::processes::terminate_pid;
use crate::metrics::SystemSnapshot;
use crate::ui::canvas::{Canvas, Fonts, RectPx, Rgba};
use crate::ui::layout::scale_px;

use super::{hit_test, PanelModule};

const MAX_PORTS: usize = 5;
const KILL_CONFIRM_MS: u32 = 2500;
const SHORT_LBL: [u16; 4] = [b'P' as u16, b'O' as u16, b'R' as u16, b'T' as u16];

pub struct DevPortsModule {
    entries: Vec<DevPortEntry>,
    scratch: Vec<DevPortEntry>,
    dev_only: bool,
    confirm_pid: Option<u32>,
    confirm_expire_tick: u32,
}

impl DevPortsModule {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            scratch: Vec::new(),
            dev_only: true,
            confirm_pid: None,
            confirm_expire_tick: 0,
        }
    }

    fn fmt_port(port: u16, buf: &mut [u16; 16]) -> usize {
        buf[0] = b':' as u16;
        let mut n = port as u32;
        let mut digits = [0u16; 5];
        let mut dlen = 0usize;
        if n == 0 {
            digits[0] = b'0' as u16;
            dlen = 1;
        } else {
            while n > 0 {
                digits[dlen] = (b'0' as u32 + (n % 10)) as u16;
                dlen += 1;
                n /= 10;
            }
        }
        let mut pos = 1usize;
        for i in (0..dlen).rev() {
            buf[pos] = digits[i];
            pos += 1;
        }
        pos
    }

    fn filter_btn_rect(bounds: RectPx, dpi: u32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let refresh_w = scale_px(24, dpi);
        let gap = scale_px(6, dpi);
        let btn_w = scale_px(40, dpi);
        RectPx::new(
            bounds.x + bounds.w - pad_x - refresh_w - gap - btn_w,
            bounds.y + scale_px(3, dpi),
            btn_w,
            scale_px(19, dpi),
        )
    }

    fn refresh_btn_rect(bounds: RectPx, dpi: u32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let refresh_w = scale_px(24, dpi);
        RectPx::new(
            bounds.x + bounds.w - pad_x - refresh_w,
            bounds.y + scale_px(3, dpi),
            refresh_w,
            scale_px(19, dpi),
        )
    }

    fn open_btn_rect(bounds: RectPx, dpi: u32, row_y: i32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let kill_w = scale_px(36, dpi);
        let gap = scale_px(5, dpi);
        let open_w = scale_px(40, dpi);
        RectPx::new(
            bounds.x + bounds.w - pad_x - kill_w - gap - open_w,
            row_y + scale_px(2, dpi),
            open_w,
            scale_px(19, dpi),
        )
    }

    fn kill_btn_rect(bounds: RectPx, dpi: u32, row_y: i32) -> RectPx {
        let pad_x = scale_px(14, dpi);
        let kill_w = scale_px(36, dpi);
        RectPx::new(
            bounds.x + bounds.w - pad_x - kill_w,
            row_y + scale_px(2, dpi),
            kill_w,
            scale_px(19, dpi),
        )
    }

    fn is_confirming(&self, pid: u32) -> bool {
        if self.confirm_pid != Some(pid) {
            return false;
        }
        let now = unsafe { GetTickCount() };
        self.confirm_expire_tick.wrapping_sub(now) < KILL_CONFIRM_MS + 1000
    }
}

impl PanelModule for DevPortsModule {
    fn short_label(&self) -> &'static [u16] {
        &SHORT_LBL
    }

    fn on_expand(&mut self, _hwnd: HWND) {
        self.confirm_pid = None;
        collect_listening_ports(self.dev_only, MAX_PORTS, &mut self.entries);
    }

    fn on_collapse(&mut self) {
        self.confirm_pid = None;
        self.entries = Vec::new();
        self.scratch = Vec::new();
    }

    fn update(&mut self, _hwnd: HWND, _snapshot: &SystemSnapshot) -> bool {
        if let Some(cp) = self.confirm_pid {
            if !self.is_confirming(cp) {
                self.confirm_pid = None;
            }
        }
        if self.scratch.capacity() < MAX_PORTS {
            self.scratch.reserve(MAX_PORTS - self.scratch.capacity());
        }
        collect_listening_ports(self.dev_only, MAX_PORTS, &mut self.scratch);
        if self.scratch != self.entries {
            core::mem::swap(&mut self.entries, &mut self.scratch);
            true
        } else {
            false
        }
    }

    fn on_click(&mut self, _hwnd: HWND, x: i32, y: i32, bounds: RectPx, dpi: u32) -> bool {
        if hit_test(x, y, Self::filter_btn_rect(bounds, dpi)) {
            self.dev_only = !self.dev_only;
            self.confirm_pid = None;
            collect_listening_ports(self.dev_only, MAX_PORTS, &mut self.entries);
            return true;
        }
        if hit_test(x, y, Self::refresh_btn_rect(bounds, dpi)) {
            self.confirm_pid = None;
            collect_listening_ports(self.dev_only, MAX_PORTS, &mut self.entries);
            return true;
        }

        let header_h = scale_px(24, dpi);
        let row_start_y = bounds.y + header_h + scale_px(6, dpi);
        let row_step = scale_px(28, dpi);

        for idx in 0..self.entries.len() {
            let ry = row_start_y + idx as i32 * row_step;
            let entry = self.entries[idx].clone();
            if hit_test(x, y, Self::open_btn_rect(bounds, dpi, ry)) {
                open_localhost_port(entry.port);
                return true;
            }
            if hit_test(x, y, Self::kill_btn_rect(bounds, dpi, ry)) {
                if self.is_confirming(entry.pid) {
                    let _ = terminate_pid(entry.pid);
                    self.confirm_pid = None;
                    collect_listening_ports(self.dev_only, MAX_PORTS, &mut self.entries);
                } else {
                    self.confirm_pid = Some(entry.pid);
                    self.confirm_expire_tick =
                        unsafe { GetTickCount() }.wrapping_add(KILL_CONFIRM_MS);
                }
                return true;
            }
        }
        if self.confirm_pid.is_some() {
            self.confirm_pid = None;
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
        let header_h = scale_px(24, dpi);

        let title_color = Rgba::new(168, 176, 194, 255).with_alpha(opacity);
        let value_color = Rgba::new(242, 244, 248, 255).with_alpha(opacity);
        let muted_color = Rgba::new(132, 140, 158, 255).with_alpha(opacity);
        let green = Rgba::new(52, 211, 153, 240).with_alpha(opacity);
        let blue = Rgba::new(96, 165, 250, 235).with_alpha(opacity);
        let pill_bg = Rgba::new(255, 255, 255, 20).with_alpha(opacity);
        let open_bg = Rgba::new(96, 165, 250, 42).with_alpha(opacity);
        let kill_bg = Rgba::new(248, 113, 113, 210).with_alpha(opacity);

        const HEADER: [u16; 9] = [
            b'D' as u16,
            b'E' as u16,
            b'V' as u16,
            b' ' as u16,
            b'P' as u16,
            b'O' as u16,
            b'R' as u16,
            b'T' as u16,
            b'S' as u16,
        ];
        canvas.draw_text(
            &HEADER,
            RectPx::new(
                content_x,
                bounds.y + scale_px(1, dpi),
                content_w / 2,
                header_h,
            ),
            fonts.title_hfont(),
            title_color,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let filter_btn = Self::filter_btn_rect(bounds, dpi);
        canvas.fill_rounded_rect(
            filter_btn,
            scale_px(5, dpi) as f32,
            if self.dev_only { open_bg } else { pill_bg },
        );
        const DEV_LBL: [u16; 3] = [b'D' as u16, b'e' as u16, b'v' as u16];
        const ALL_LBL: [u16; 3] = [b'A' as u16, b'l' as u16, b'l' as u16];
        canvas.draw_text(
            if self.dev_only { &DEV_LBL } else { &ALL_LBL },
            filter_btn,
            fonts.title_hfont(),
            if self.dev_only { blue } else { value_color },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let refresh_btn = Self::refresh_btn_rect(bounds, dpi);
        canvas.fill_rounded_rect(refresh_btn, scale_px(5, dpi) as f32, pill_bg);
        const REF_LBL: [u16; 1] = [0x21BB]; // '↻'
        canvas.draw_text(
            &REF_LBL,
            refresh_btn,
            fonts.title_hfont(),
            value_color,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let row_start_y = bounds.y + header_h + scale_px(6, dpi);
        let row_step = scale_px(28, dpi);

        if self.entries.is_empty() {
            let msg = "Không có dev port đang mở";
            let mut u16_buf = [0u16; 48];
            let mut len = 0usize;
            for ch in msg.encode_utf16() {
                if len >= u16_buf.len() {
                    break;
                }
                u16_buf[len] = ch;
                len += 1;
            }
            canvas.draw_text(
                &u16_buf[..len],
                RectPx::new(
                    content_x,
                    row_start_y + scale_px(28, dpi),
                    content_w,
                    scale_px(24, dpi),
                ),
                fonts.row_hfont(),
                muted_color,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            return;
        }

        let dot_sz = scale_px(6, dpi).max(4);
        let port_col_w = scale_px(52, dpi);
        let open_w = scale_px(40, dpi);
        let kill_w = scale_px(36, dpi);
        let gap = scale_px(5, dpi);
        let name_x = content_x + dot_sz + scale_px(8, dpi) + port_col_w + scale_px(4, dpi);
        let name_w = (content_x + content_w - kill_w - gap - open_w - gap - name_x).max(1);

        let mut port_buf = [0u16; 16];
        const OPEN_LBL: [u16; 4] = [b'O' as u16, b'p' as u16, b'e' as u16, b'n' as u16];
        const X_LBL: [u16; 1] = [0x00D7];
        const KILL_LBL: [u16; 4] = [b'K' as u16, b'i' as u16, b'l' as u16, b'l' as u16];

        for (idx, entry) in self.entries.iter().enumerate() {
            let y = row_start_y + idx as i32 * row_step;
            if y + scale_px(22, dpi) > bounds.y + bounds.h {
                break;
            }

            // Status dot
            canvas.fill_rounded_rect(
                RectPx::new(content_x, y + scale_px(8, dpi), dot_sz, dot_sz),
                dot_sz as f32 * 0.5,
                green,
            );

            // Port number ":3000"
            let plen = Self::fmt_port(entry.port, &mut port_buf);
            canvas.draw_text(
                &port_buf[..plen],
                RectPx::new(
                    content_x + dot_sz + scale_px(8, dpi),
                    y,
                    port_col_w,
                    scale_px(22, dpi),
                ),
                fonts.row_bold_hfont(),
                value_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Process name
            canvas.draw_text(
                entry.name_slice(),
                RectPx::new(name_x, y, name_w, scale_px(22, dpi)),
                fonts.row_hfont(),
                muted_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );

            // Open button
            let ob = Self::open_btn_rect(bounds, dpi, y);
            canvas.fill_rounded_rect(ob, scale_px(5, dpi) as f32, open_bg);
            canvas.draw_text(
                &OPEN_LBL,
                ob,
                fonts.title_hfont(),
                blue,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Safe Kill button
            let kb = Self::kill_btn_rect(bounds, dpi, y);
            let confirming = self.is_confirming(entry.pid);
            canvas.fill_rounded_rect(
                kb,
                scale_px(5, dpi) as f32,
                if confirming { kill_bg } else { pill_bg },
            );
            canvas.draw_text(
                if confirming { &KILL_LBL } else { &X_LBL },
                kb,
                fonts.title_hfont(),
                if confirming {
                    Rgba::new(18, 18, 22, 255).with_alpha(opacity)
                } else {
                    muted_color
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_ports_drops_buffers_on_collapse() {
        let mut module = DevPortsModule::new();
        assert_eq!(module.entries.capacity(), 0);
        module.on_expand(HWND::default());
        module.on_collapse();
        assert_eq!(module.entries.capacity(), 0);
        assert_eq!(module.scratch.capacity(), 0);
    }
}

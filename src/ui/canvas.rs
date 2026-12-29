use core::mem::size_of;
use core::ptr::null_mut;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DrawTextW, SelectObject, SetBkMode,
    SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT,
    FF_SWISS, FW_BOLD, FW_MEDIUM, FW_NORMAL, FW_SEMIBOLD, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
    TRANSPARENT, VARIABLE_PITCH,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use super::layout::scale_px;
use super::win32_raii::{OwnedBitmap, OwnedDc, OwnedFont};

#[derive(Copy, Clone, Debug)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[inline]
    pub fn with_alpha(self, alpha_scale: f32) -> Self {
        let a = (self.a as f32 * alpha_scale.clamp(0.0, 1.0)).round() as u8;
        Self { a, ..self }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct RectPx {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectPx {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
}

pub struct ExpandedFonts {
    pub title: OwnedFont,
    pub row: OwnedFont,
    pub row_bold: OwnedFont,
}

pub struct Fonts {
    pub label: OwnedFont,
    pub value: OwnedFont,
    expanded: Option<ExpandedFonts>,
    pub dpi: u32,
}

impl Fonts {
    fn make_font(logical_px: i32, weight: u32, dpi: u32) -> OwnedFont {
        let height = -scale_px(logical_px, dpi);
        let hfont = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                ANTIALIASED_QUALITY.0 as u32,
                (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
                w!("Segoe UI"),
            )
        };
        OwnedFont(hfont)
    }

    pub fn for_dpi(dpi: u32) -> Self {
        Self {
            label: Self::make_font(11, FW_MEDIUM.0, dpi),
            value: Self::make_font(12, FW_BOLD.0, dpi),
            expanded: None,
            dpi,
        }
    }

    pub fn ensure_dpi(&mut self, dpi: u32) {
        if self.dpi != dpi {
            let had_expanded = self.expanded.is_some();
            *self = Self::for_dpi(dpi);
            if had_expanded {
                self.ensure_expanded();
            }
        }
    }

    pub fn ensure_expanded(&mut self) {
        if self.expanded.is_none() {
            self.expanded = Some(ExpandedFonts {
                title: Self::make_font(11, FW_SEMIBOLD.0, self.dpi),
                row: Self::make_font(11, FW_NORMAL.0, self.dpi),
                row_bold: Self::make_font(11, FW_SEMIBOLD.0, self.dpi),
            });
        }
    }

    pub fn drop_expanded(&mut self) {
        self.expanded = None;
    }

    #[inline]
    pub fn title_hfont(&self) -> HFONT {
        self.expanded
            .as_ref()
            .map(|e| e.title.0)
            .unwrap_or(self.label.0)
    }

    #[inline]
    pub fn row_hfont(&self) -> HFONT {
        self.expanded
            .as_ref()
            .map(|e| e.row.0)
            .unwrap_or(self.label.0)
    }

    #[inline]
    pub fn row_bold_hfont(&self) -> HFONT {
        self.expanded
            .as_ref()
            .map(|e| e.row_bold.0)
            .unwrap_or(self.value.0)
    }
}

struct DibSurface {
    bitmap: OwnedBitmap,
    hdc: OwnedDc,
    old_obj: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

impl DibSurface {
    fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);

        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.is_invalid() {
            return None;
        }
        let hdc = OwnedDc(hdc);

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut core::ffi::c_void = null_mut();
        let hbmp =
            unsafe { CreateDIBSection(hdc.0, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0).ok()? };
        if bits_ptr.is_null() {
            let _ = OwnedBitmap(hbmp);
            return None;
        }

        let old_obj = unsafe {
            let prev = SelectObject(hdc.0, HGDIOBJ(hbmp.0));
            SetBkMode(hdc.0, TRANSPARENT);
            SetTextColor(hdc.0, COLORREF(0x00FF_FFFF));
            prev
        };
        Some(Self {
            bitmap: OwnedBitmap(hbmp),
            hdc,
            old_obj,
            bits: bits_ptr as *mut u32,
            width: w,
            height: h,
        })
    }

    #[inline]
    fn as_slice_mut(&mut self) -> &mut [u32] {
        let len = (self.width * self.height) as usize;
        unsafe { core::slice::from_raw_parts_mut(self.bits, len) }
    }

    #[inline]
    fn as_slice(&self) -> &[u32] {
        let len = (self.width * self.height) as usize;
        unsafe { core::slice::from_raw_parts(self.bits, len) }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        if !self.hdc.0.is_invalid() && !self.old_obj.is_invalid() {
            unsafe {
                SelectObject(self.hdc.0, self.old_obj);
            }
        }
        let _ = &self.bitmap;
    }
}

pub struct Canvas {
    surface: Option<DibSurface>,
    // Single-row text scratch surface to avoid duplicating the full window DIBSection.
    text_scratch: Option<DibSurface>,
    view_w: i32,
    view_h: i32,
}

impl Canvas {
    pub fn new() -> Self {
        Self {
            surface: None,
            text_scratch: None,
            view_w: 0,
            view_h: 0,
        }
    }

    /// Ensures the backing surface is at least `alloc_w x alloc_h` and sets the active
    /// draw/present viewport to `view_w x view_h` (zero allocations across animation frames).
    pub fn prepare_frame(&mut self, view_w: i32, view_h: i32, alloc_w: i32, alloc_h: i32) -> bool {
        let vw = view_w.max(1);
        let vh = view_h.max(1);
        let aw = alloc_w.max(vw);
        let ah = alloc_h.max(vh);

        let needs_alloc = match self.surface.as_ref() {
            Some(s) => s.width < aw || s.height < ah,
            None => true,
        };
        if needs_alloc {
            self.surface = None;
            self.surface = DibSurface::new(aw, ah);
        }

        if self.surface.is_some() {
            self.view_w = vw;
            self.view_h = vh;
            true
        } else {
            self.view_w = 0;
            self.view_h = 0;
            false
        }
    }

    /// Shrinks backing surfaces back down to exact collapsed size when idle.
    pub fn shrink_to(&mut self, width: i32, height: i32) {
        let w = width.max(1);
        let h = height.max(1);
        let surf_mismatch = match self.surface.as_ref() {
            Some(s) => s.width != w || s.height != h,
            None => false,
        };
        if surf_mismatch {
            self.surface = None;
            self.surface = DibSurface::new(w, h);
        }
        let scratch_mismatch = match self.text_scratch.as_ref() {
            Some(s) => s.width > w || s.height > h,
            None => false,
        };
        if scratch_mismatch {
            self.text_scratch = None;
        }
        self.view_w = w;
        self.view_h = h;
    }

    fn ensure_scratch(&mut self, req_w: i32, req_h: i32) -> bool {
        let w = req_w.max(1);
        let h = req_h.max(1);
        let needs_alloc = match self.text_scratch.as_ref() {
            Some(s) => s.width < w || s.height < h,
            None => true,
        };
        if needs_alloc {
            let new_w = self.text_scratch.as_ref().map_or(w, |s| s.width.max(w));
            let new_h = self.text_scratch.as_ref().map_or(h, |s| s.height.max(h));
            self.text_scratch = None;
            self.text_scratch = DibSurface::new(new_w, new_h);
        }
        self.text_scratch.is_some()
    }

    #[inline(always)]
    fn div255(v: u32) -> u32 {
        let t = v + 128;
        (t + (t >> 8)) >> 8
    }

    #[inline]
    fn pack_premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
        let af = a as u32;
        let pr = Self::div255(r as u32 * af);
        let pg = Self::div255(g as u32 * af);
        let pb = Self::div255(b as u32 * af);
        (af << 24) | (pr << 16) | (pg << 8) | pb
    }

    #[inline]
    fn blend_premul(dst: u32, r: u8, g: u8, b: u8, src_a: u8) -> u32 {
        if src_a == 0 {
            return dst;
        }
        if src_a == 255 {
            return Self::pack_premul(r, g, b, 255);
        }
        let sa = src_a as u32;
        let inv = 255 - sa;

        let da = (dst >> 24) & 0xFF;
        let dr = (dst >> 16) & 0xFF;
        let dg = (dst >> 8) & 0xFF;
        let db = dst & 0xFF;

        let sr = Self::div255(r as u32 * sa);
        let sg = Self::div255(g as u32 * sa);
        let sb = Self::div255(b as u32 * sa);

        let oa = (sa + Self::div255(da * inv)).min(255);
        let or = (sr + Self::div255(dr * inv)).min(255);
        let og = (sg + Self::div255(dg * inv)).min(255);
        let ob = (sb + Self::div255(db * inv)).min(255);

        (oa << 24) | (or << 16) | (og << 8) | ob
    }

    #[inline]
    fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
        let qx = (px - cx).abs() - (hx - r);
        let qy = (py - cy).abs() - (hy - r);
        let ox = qx.max(0.0);
        let oy = qy.max(0.0);
        (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
    }

    #[inline]
    fn pill_pixel(d: f32, bg: Rgba, border: Rgba) -> u32 {
        let fill_cov = (0.5 - d).clamp(0.0, 1.0);
        if fill_cov <= 0.0 {
            return 0;
        }
        let bg_a = (bg.a as f32 * fill_cov).round() as u8;
        let mut out = Self::pack_premul(bg.r, bg.g, bg.b, bg_a);
        let border_cov = (fill_cov - (-0.5 - d).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        if border_cov > 0.0 {
            let ba = (border.a as f32 * border_cov).round() as u8;
            out = Self::blend_premul(out, border.r, border.g, border.b, ba);
        }
        out
    }

    pub fn clear_and_draw_pill(&mut self, radius: f32, bg: Rgba, border: Rgba) {
        let vw = self.view_w;
        let vh = self.view_h;
        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        let stride = surf.width as usize;
        let pixels = surf.as_slice_mut();

        let cx = vw as f32 * 0.5;
        let cy = vh as f32 * 0.5;
        let hx = (vw as f32 * 0.5) - 0.5;
        let hy = (vh as f32 * 0.5) - 0.5;
        let r = radius.min(hx).min(hy).max(0.0);

        let bg_solid = Self::pack_premul(bg.r, bg.g, bg.b, bg.a);
        let corner_x = (r.ceil() as i32 + 2).min(vw / 2);
        let corner_y = (r.ceil() as i32 + 2).min(vh / 2);

        // Top rounded rows (mirrored to bottom rows).
        for y in 0..corner_y {
            let py = y as f32 + 0.5;
            let top_off = y as usize * stride;
            let bot_off = (vh - 1 - y) as usize * stride;

            // Evaluate SDF only for left corner and mirror horizontally.
            for x in 0..corner_x {
                let px = x as f32 + 0.5;
                let d = Self::rounded_rect_sdf(px, py, cx, cy, hx, hy, r);
                let out = Self::pill_pixel(d, bg, border);
                let rx = (vw - 1 - x) as usize;
                pixels[top_off + x as usize] = out;
                pixels[top_off + rx] = out;
                pixels[bot_off + x as usize] = out;
                pixels[bot_off + rx] = out;
            }

            // Straight horizontal span between corners depends only on `py`.
            if corner_x < vw - corner_x {
                let d_mid = Self::rounded_rect_sdf(cx, py, cx, cy, hx, hy, r);
                let mid_px = Self::pill_pixel(d_mid, bg, border);
                let start = corner_x as usize;
                let end = (vw - corner_x) as usize;
                pixels[top_off + start..top_off + end].fill(mid_px);
                pixels[bot_off + start..bot_off + end].fill(mid_px);
            }
        }

        // Handle odd middle row if entire height is corners.
        if corner_y * 2 < vh {
            let edge_n = 2.min(vw / 2);
            let mid_y_start = corner_y;
            let mid_y_end = vh - corner_y;
            let mut edge_buf = [0u32; 2];
            for (ex, slot) in edge_buf.iter_mut().enumerate().take(edge_n as usize) {
                let px = ex as f32 + 0.5;
                let d = Self::rounded_rect_sdf(px, cy, cx, cy, hx, hy, r);
                *slot = Self::pill_pixel(d, bg, border);
            }
            for y in mid_y_start..mid_y_end {
                let row_off = y as usize * stride;
                for (ex, &px_val) in edge_buf.iter().enumerate().take(edge_n as usize) {
                    pixels[row_off + ex] = px_val;
                    pixels[row_off + (vw - 1) as usize - ex] = px_val;
                }
                if edge_n < vw - edge_n {
                    let s = edge_n as usize;
                    let e = (vw - edge_n) as usize;
                    pixels[row_off + s..row_off + e].fill(bg_solid);
                }
            }
        }
    }

    pub fn fill_rounded_rect(&mut self, rect: RectPx, radius: f32, color: Rgba) {
        let vw = self.view_w;
        let vh = self.view_h;
        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        if rect.w <= 0 || rect.h <= 0 || color.a == 0 {
            return;
        }
        let stride = surf.width as usize;
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = (rect.x + rect.w).min(vw);
        let y1 = (rect.y + rect.h).min(vh);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let cx = rect.x as f32 + rect.w as f32 * 0.5;
        let cy = rect.y as f32 + rect.h as f32 * 0.5;
        let hx = rect.w as f32 * 0.5;
        let hy = rect.h as f32 * 0.5;
        let r = radius.min(hx).min(hy).max(0.0);

        let left_inner = (rect.x as f32 + r + 1.0).ceil() as i32;
        let right_inner = ((rect.x + rect.w) as f32 - r - 1.0).floor() as i32;

        let pixels = surf.as_slice_mut();
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row_off = y as usize * stride;
            let in_flat_y =
                py >= rect.y as f32 + r + 0.5 && py <= (rect.y + rect.h) as f32 - r - 0.5;

            if in_flat_y && left_inner < right_inner {
                let l_end = left_inner.clamp(x0, x1);
                let r_start = right_inner.clamp(l_end, x1);
                for x in x0..l_end {
                    let d = Self::rounded_rect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, r);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let a = (color.a as f32 * cov).round() as u8;
                        let idx = row_off + x as usize;
                        pixels[idx] = Self::blend_premul(pixels[idx], color.r, color.g, color.b, a);
                    }
                }
                for x in l_end..r_start {
                    let idx = row_off + x as usize;
                    pixels[idx] =
                        Self::blend_premul(pixels[idx], color.r, color.g, color.b, color.a);
                }
                for x in r_start..x1 {
                    let d = Self::rounded_rect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, r);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let a = (color.a as f32 * cov).round() as u8;
                        let idx = row_off + x as usize;
                        pixels[idx] = Self::blend_premul(pixels[idx], color.r, color.g, color.b, a);
                    }
                }
            } else {
                for x in x0..x1 {
                    let d = Self::rounded_rect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, r);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let a = (color.a as f32 * cov).round() as u8;
                        let idx = row_off + x as usize;
                        pixels[idx] = Self::blend_premul(pixels[idx], color.r, color.g, color.b, a);
                    }
                }
            }
        }
    }

    pub fn fill_rect(&mut self, rect: RectPx, color: Rgba) {
        let vw = self.view_w;
        let vh = self.view_h;
        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        if rect.w <= 0 || rect.h <= 0 || color.a == 0 {
            return;
        }
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = (rect.x + rect.w).min(vw);
        let y1 = (rect.y + rect.h).min(vh);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = surf.width as usize;
        let pixels = surf.as_slice_mut();
        for y in y0..y1 {
            let row_off = y as usize * stride;
            for x in x0..x1 {
                let idx = row_off + x as usize;
                pixels[idx] = Self::blend_premul(pixels[idx], color.r, color.g, color.b, color.a);
            }
        }
    }

    pub fn draw_hline(&mut self, x1: i32, x2: i32, y: i32, color: Rgba) {
        let vw = self.view_w;
        let vh = self.view_h;
        let Some(surf) = self.surface.as_mut() else {
            return;
        };
        if y < 0 || y >= vh || color.a == 0 {
            return;
        }
        let sx = x1.max(0);
        let ex = x2.min(vw);
        let stride = surf.width;
        let pixels = surf.as_slice_mut();
        let row_off = (y * stride) as usize;
        for x in sx..ex {
            let idx = row_off + x as usize;
            pixels[idx] = Self::blend_premul(pixels[idx], color.r, color.g, color.b, color.a);
        }
    }

    pub fn draw_text(
        &mut self,
        text_utf16: &[u16],
        rect: RectPx,
        font: HFONT,
        color: Rgba,
        align_flags: DRAW_TEXT_FORMAT,
    ) {
        if text_utf16.is_empty() || color.a == 0 || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let vw = self.view_w;
        let vh = self.view_h;
        let dst_x0 = rect.x.max(0);
        let dst_y0 = rect.y.max(0);
        let dst_x1 = (rect.x + rect.w).min(vw);
        let dst_y1 = (rect.y + rect.h).min(vh);
        if dst_x0 >= dst_x1 || dst_y0 >= dst_y1 {
            return;
        }

        if !self.ensure_scratch(rect.w, rect.h) {
            return;
        }
        let (Some(surf), Some(scratch)) = (self.surface.as_mut(), self.text_scratch.as_mut())
        else {
            return;
        };

        let s_stride = surf.width;
        let m_stride = scratch.width;
        let m_height = scratch.height;

        // Clear target region in scratch surface to black (0x00000000)
        {
            let m_pixels = scratch.as_slice_mut();
            let clear_w = rect.w.min(m_stride) as usize;
            let clear_h = rect.h.min(m_height);
            for y in 0..clear_h {
                let row = (y * m_stride) as usize;
                m_pixels[row..row + clear_w].fill(0);
            }
        }

        let mut local_rect = RECT {
            left: 0,
            top: 0,
            right: rect.w,
            bottom: rect.h,
        };

        unsafe {
            let prev_font = SelectObject(scratch.hdc.0, HGDIOBJ(font.0));
            let slice =
                core::slice::from_raw_parts_mut(text_utf16.as_ptr() as *mut u16, text_utf16.len());
            DrawTextW(scratch.hdc.0, slice, &mut local_rect, align_flags);
            SelectObject(scratch.hdc.0, prev_font);
        }

        let m_pixels = scratch.as_slice();
        let s_pixels = surf.as_slice_mut();
        for dy in dst_y0..dst_y1 {
            let sy = dy - rect.y;
            let s_row = (dy * s_stride) as usize;
            let m_row = (sy * m_stride) as usize;
            for dx in dst_x0..dst_x1 {
                let sx = dx - rect.x;
                let mp = m_pixels[m_row + sx as usize];
                if mp == 0 {
                    continue;
                }
                let cov = mp & 0xFF;
                let eff_a = Self::div255(cov * color.a as u32);
                if eff_a > 0 {
                    let s_idx = s_row + dx as usize;
                    s_pixels[s_idx] =
                        Self::blend_premul(s_pixels[s_idx], color.r, color.g, color.b, eff_a as u8);
                }
            }
        }
    }

    pub fn present(&self, hwnd: HWND, x: i32, y: i32) {
        let Some(surf) = self.surface.as_ref() else {
            return;
        };
        let dst_pt = POINT { x, y };
        let src_pt = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: self.view_w,
            cy: self.view_h,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&dst_pt),
                Some(&size),
                surf.hdc.0,
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

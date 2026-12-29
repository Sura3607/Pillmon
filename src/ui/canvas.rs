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

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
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
    default_font: HGDIOBJ,
    current_font: HFONT,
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
            default_font: HGDIOBJ(null_mut()),
            current_font: HFONT(null_mut()),
            bits: bits_ptr as *mut u32,
            width: w,
            height: h,
        })
    }

    #[inline]
    fn select_font(&mut self, font: HFONT) {
        if self.current_font == font {
            return;
        }
        let prev = unsafe { SelectObject(self.hdc.0, HGDIOBJ(font.0)) };
        if self.default_font.is_invalid() {
            self.default_font = prev;
        }
        self.current_font = font;
    }

    #[inline]
    fn reset_font(&mut self) {
        if !self.default_font.is_invalid() {
            unsafe {
                SelectObject(self.hdc.0, self.default_font);
            }
            self.default_font = HGDIOBJ(null_mut());
            self.current_font = HFONT(null_mut());
        }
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
        self.reset_font();
        if !self.hdc.0.is_invalid() && !self.old_obj.is_invalid() {
            unsafe {
                SelectObject(self.hdc.0, self.old_obj);
            }
        }
        let _ = &self.bitmap;
    }
}

struct PillCache {
    w: i32,
    h: i32,
    radius_bits: u32,
    bg: Rgba,
    border: Rgba,
    pixels: Vec<u32>,
}

pub struct Canvas {
    surface: Option<DibSurface>,
    // Single-row text scratch surface to avoid duplicating the full window DIBSection.
    text_scratch: Option<DibSurface>,
    pill_cache: Option<PillCache>,
    view_w: i32,
    view_h: i32,
}

impl Canvas {
    pub fn new() -> Self {
        Self {
            surface: None,
            text_scratch: None,
            pill_cache: None,
            view_w: 0,
            view_h: 0,
        }
    }

    /// Deselects any cached HFONT from the scratch DC before fonts are deleted or recreated.
    pub fn reset_font_cache(&mut self) {
        if let Some(scratch) = self.text_scratch.as_mut() {
            scratch.reset_font();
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
        if let Some(cache) = self.pill_cache.as_ref() {
            if cache.w != w || cache.h != h {
                self.pill_cache = None;
            }
        }
        self.view_w = w;
        self.view_h = h;
    }

    /// Drops all backing surfaces and caches when hidden (fullscreen/manual hide).
    pub fn release_hidden_buffers(&mut self) {
        self.reset_font_cache();
        self.pill_cache = None;
        self.text_scratch = None;
        self.surface = None;
        self.view_w = 0;
        self.view_h = 0;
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

    #[inline(always)]
    fn prepare_src(r: u8, g: u8, b: u8, src_a: u8) -> (u32, u32, u32) {
        let sa = src_a as u32;
        let inv = 255 - sa;
        let sr = Self::div255(r as u32 * sa);
        let sg = Self::div255(g as u32 * sa);
        let sb = Self::div255(b as u32 * sa);
        (inv, (sr << 16) | sb, (sa << 16) | sg)
    }

    #[inline(always)]
    fn blend_premul_swar(dst: u32, inv: u32, src_rb: u32, src_ag: u32) -> u32 {
        let dst_rb = dst & 0x00FF_00FF;
        let dst_ag = (dst >> 8) & 0x00FF_00FF;
        let t_rb = dst_rb * inv + 0x0080_0080;
        let t_ag = dst_ag * inv + 0x0080_0080;
        let out_rb = src_rb + (((t_rb + ((t_rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF);
        let out_ag = src_ag + (((t_ag + ((t_ag >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF);
        out_rb | (out_ag << 8)
    }

    #[inline]
    fn blend_premul(dst: u32, r: u8, g: u8, b: u8, src_a: u8) -> u32 {
        if src_a == 0 {
            return dst;
        }
        if src_a == 255 {
            return Self::pack_premul(r, g, b, 255);
        }
        let (inv, src_rb, src_ag) = Self::prepare_src(r, g, b, src_a);
        Self::blend_premul_swar(dst, inv, src_rb, src_ag)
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
        let vw_u = vw as usize;
        let vh_u = vh as usize;
        let radius_bits = radius.to_bits();

        // Fast path: reuse cached SDF pill background via memcpy.
        if let Some(cache) = self.pill_cache.as_ref() {
            if cache.w == vw
                && cache.h == vh
                && cache.radius_bits == radius_bits
                && cache.bg == bg
                && cache.border == border
            {
                let pixels = surf.as_slice_mut();
                if stride == vw_u {
                    let len = vw_u * vh_u;
                    pixels[..len].copy_from_slice(&cache.pixels[..len]);
                } else {
                    for y in 0..vh_u {
                        let dst_off = y * stride;
                        let src_off = y * vw_u;
                        pixels[dst_off..dst_off + vw_u]
                            .copy_from_slice(&cache.pixels[src_off..src_off + vw_u]);
                    }
                }
                return;
            }
        }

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

        // Store freshly rasterized pill background in cache (reusing Vec allocation).
        let needed = vw_u * vh_u;
        let cache = self.pill_cache.get_or_insert_with(|| PillCache {
            w: 0,
            h: 0,
            radius_bits: 0,
            bg,
            border,
            pixels: Vec::with_capacity(needed),
        });
        cache.w = vw;
        cache.h = vh;
        cache.radius_bits = radius_bits;
        cache.bg = bg;
        cache.border = border;
        cache.pixels.clear();
        if cache.pixels.capacity() > needed.saturating_mul(2) {
            cache.pixels.shrink_to(needed);
        }
        cache
            .pixels
            .reserve(needed.saturating_sub(cache.pixels.capacity()));
        cache.pixels.clear();
        if stride == vw_u {
            cache.pixels.extend_from_slice(&pixels[..needed]);
        } else {
            cache.pixels.reserve(needed);
            for y in 0..vh_u {
                let src_off = y * stride;
                cache
                    .pixels
                    .extend_from_slice(&pixels[src_off..src_off + vw_u]);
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

        let is_opaque = color.a == 255;
        let packed = if is_opaque {
            Self::pack_premul(color.r, color.g, color.b, 255)
        } else {
            0
        };
        let (inv, src_rb, src_ag) = Self::prepare_src(color.r, color.g, color.b, color.a);

        let pixels = surf.as_slice_mut();
        let unclipped =
            x0 == rect.x && y0 == rect.y && x1 == rect.x + rect.w && y1 == rect.y + rect.h;

        if unclipped {
            let corner_x = (r.ceil() as i32 + 1).min(rect.w / 2);
            let corner_y = (r.ceil() as i32 + 1).min(rect.h / 2);
            let rx_end = rect.x + rect.w - 1;
            let ry_end = rect.y + rect.h - 1;

            // Top & bottom rounded rows with 4-way corner symmetry.
            for dy in 0..corner_y {
                let y_top = rect.y + dy;
                let y_bot = ry_end - dy;
                let py = y_top as f32 + 0.5;
                let top_off = y_top as usize * stride;
                let bot_off = y_bot as usize * stride;

                for dx in 0..corner_x {
                    let x_left = rect.x + dx;
                    let x_right = rx_end - dx;
                    let d = Self::rounded_rect_sdf(x_left as f32 + 0.5, py, cx, cy, hx, hy, r);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let a = (color.a as f32 * cov).round() as u8;
                        let tl = top_off + x_left as usize;
                        pixels[tl] = Self::blend_premul(pixels[tl], color.r, color.g, color.b, a);
                        if x_right != x_left {
                            let tr = top_off + x_right as usize;
                            pixels[tr] =
                                Self::blend_premul(pixels[tr], color.r, color.g, color.b, a);
                        }
                        if y_bot != y_top {
                            let bl = bot_off + x_left as usize;
                            pixels[bl] =
                                Self::blend_premul(pixels[bl], color.r, color.g, color.b, a);
                            if x_right != x_left {
                                let br = bot_off + x_right as usize;
                                pixels[br] =
                                    Self::blend_premul(pixels[br], color.r, color.g, color.b, a);
                            }
                        }
                    }
                }

                // Flat horizontal span between corners.
                let mid_s = (rect.x + corner_x) as usize;
                let mid_e = (rect.x + rect.w - corner_x) as usize;
                if mid_s < mid_e {
                    let d_mid = Self::rounded_rect_sdf(cx, py, cx, cy, hx, hy, r);
                    let cov = (0.5 - d_mid).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let a = (color.a as f32 * cov).round() as u8;
                        if a == 255 {
                            pixels[top_off + mid_s..top_off + mid_e].fill(packed);
                            if y_bot != y_top {
                                pixels[bot_off + mid_s..bot_off + mid_e].fill(packed);
                            }
                        } else {
                            let (m_inv, m_rb, m_ag) =
                                Self::prepare_src(color.r, color.g, color.b, a);
                            for px in &mut pixels[top_off + mid_s..top_off + mid_e] {
                                *px = Self::blend_premul_swar(*px, m_inv, m_rb, m_ag);
                            }
                            if y_bot != y_top {
                                for px in &mut pixels[bot_off + mid_s..bot_off + mid_e] {
                                    *px = Self::blend_premul_swar(*px, m_inv, m_rb, m_ag);
                                }
                            }
                        }
                    }
                }
            }

            // Middle flat rows: solid horizontal spans with zero SDF calls.
            let mid_y_start = rect.y + corner_y;
            let mid_y_end = rect.y + rect.h - corner_y;
            let xs = rect.x as usize;
            let xe = (rect.x + rect.w) as usize;
            if is_opaque {
                for y in mid_y_start..mid_y_end {
                    let row_off = y as usize * stride;
                    pixels[row_off + xs..row_off + xe].fill(packed);
                }
            } else {
                for y in mid_y_start..mid_y_end {
                    let row_off = y as usize * stride;
                    for px in &mut pixels[row_off + xs..row_off + xe] {
                        *px = Self::blend_premul_swar(*px, inv, src_rb, src_ag);
                    }
                }
            }
            return;
        }

        // Clipped fallback with flat horizontal span fast path.
        let left_inner = (rect.x as f32 + r + 1.0).ceil() as i32;
        let right_inner = ((rect.x + rect.w) as f32 - r - 1.0).floor() as i32;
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
                let span = &mut pixels[row_off + l_end as usize..row_off + r_start as usize];
                if is_opaque {
                    span.fill(packed);
                } else {
                    for px in span {
                        *px = Self::blend_premul_swar(*px, inv, src_rb, src_ag);
                    }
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
        let xs = x0 as usize;
        let xe = x1 as usize;
        let pixels = surf.as_slice_mut();
        if color.a == 255 {
            let packed = Self::pack_premul(color.r, color.g, color.b, 255);
            for y in y0..y1 {
                let row_off = y as usize * stride;
                pixels[row_off + xs..row_off + xe].fill(packed);
            }
        } else {
            let (inv, src_rb, src_ag) = Self::prepare_src(color.r, color.g, color.b, color.a);
            for y in y0..y1 {
                let row_off = y as usize * stride;
                for px in &mut pixels[row_off + xs..row_off + xe] {
                    *px = Self::blend_premul_swar(*px, inv, src_rb, src_ag);
                }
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
        if sx >= ex {
            return;
        }
        let stride = surf.width as usize;
        let pixels = surf.as_slice_mut();
        let row_off = y as usize * stride;
        let span = &mut pixels[row_off + sx as usize..row_off + ex as usize];
        if color.a == 255 {
            span.fill(Self::pack_premul(color.r, color.g, color.b, 255));
        } else {
            let (inv, src_rb, src_ag) = Self::prepare_src(color.r, color.g, color.b, color.a);
            for px in span {
                *px = Self::blend_premul_swar(*px, inv, src_rb, src_ag);
            }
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

        let s_stride = surf.width as usize;
        let m_stride = scratch.width as usize;
        let m_height = scratch.height;

        // Clear target region in scratch surface to black (0x00000000)
        {
            let m_pixels = scratch.as_slice_mut();
            let clear_w = (rect.w as usize).min(m_stride);
            let clear_h = rect.h.min(m_height) as usize;
            if clear_w == m_stride {
                m_pixels[..clear_h * m_stride].fill(0);
            } else {
                for y in 0..clear_h {
                    let row = y * m_stride;
                    m_pixels[row..row + clear_w].fill(0);
                }
            }
        }

        let mut local_rect = RECT {
            left: 0,
            top: 0,
            right: rect.w,
            bottom: rect.h,
        };

        scratch.select_font(font);
        unsafe {
            let slice =
                core::slice::from_raw_parts_mut(text_utf16.as_ptr() as *mut u16, text_utf16.len());
            DrawTextW(scratch.hdc.0, slice, &mut local_rect, align_flags);
        }

        let m_pixels = scratch.as_slice();
        let s_pixels = surf.as_slice_mut();
        let cr = color.r;
        let cg = color.g;
        let cb = color.b;
        let ca = color.a as u32;
        let span_len = (dst_x1 - dst_x0) as usize;
        let sx_start = (dst_x0 - rect.x) as usize;
        let dx_start = dst_x0 as usize;

        if ca == 255 {
            let cr_u = cr as u32;
            let cg_u = cg as u32;
            let cb_u = cb as u32;
            for dy in dst_y0..dst_y1 {
                let sy = (dy - rect.y) as usize;
                let s_row = dy as usize * s_stride + dx_start;
                let m_row = sy * m_stride + sx_start;
                let m_slice = &m_pixels[m_row..m_row + span_len];
                let s_slice = &mut s_pixels[s_row..s_row + span_len];
                for (mp, sp) in m_slice.iter().zip(s_slice.iter_mut()) {
                    let cov = *mp & 0xFF;
                    if cov == 0 {
                        continue;
                    }
                    if cov == 255 {
                        *sp = (255 << 24) | (cr_u << 16) | (cg_u << 8) | cb_u;
                    } else {
                        let inv = 255 - cov;
                        let sr = Self::div255(cr_u * cov);
                        let sg = Self::div255(cg_u * cov);
                        let sb = Self::div255(cb_u * cov);
                        *sp = Self::blend_premul_swar(*sp, inv, (sr << 16) | sb, (cov << 16) | sg);
                    }
                }
            }
        } else {
            let cr_u = cr as u32;
            let cg_u = cg as u32;
            let cb_u = cb as u32;
            for dy in dst_y0..dst_y1 {
                let sy = (dy - rect.y) as usize;
                let s_row = dy as usize * s_stride + dx_start;
                let m_row = sy * m_stride + sx_start;
                let m_slice = &m_pixels[m_row..m_row + span_len];
                let s_slice = &mut s_pixels[s_row..s_row + span_len];
                for (mp, sp) in m_slice.iter().zip(s_slice.iter_mut()) {
                    let cov = *mp & 0xFF;
                    if cov == 0 {
                        continue;
                    }
                    let eff_a = Self::div255(cov * ca);
                    if eff_a > 0 {
                        let inv = 255 - eff_a;
                        let sr = Self::div255(cr_u * eff_a);
                        let sg = Self::div255(cg_u * eff_a);
                        let sb = Self::div255(cb_u * eff_a);
                        *sp =
                            Self::blend_premul_swar(*sp, inv, (sr << 16) | sb, (eff_a << 16) | sg);
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_hidden_buffers_drops_and_recovers_cleanly() {
        let mut canvas = Canvas::new();
        assert!(canvas.prepare_frame(236, 32, 236, 32));
        canvas.clear_and_draw_pill(
            16.0,
            Rgba::new(18, 18, 22, 236),
            Rgba::new(255, 255, 255, 36),
        );
        assert!(canvas.surface.is_some());
        assert!(canvas.pill_cache.is_some());

        canvas.release_hidden_buffers();
        assert!(canvas.surface.is_none());
        assert!(canvas.text_scratch.is_none());
        assert!(canvas.pill_cache.is_none());

        assert!(canvas.prepare_frame(236, 32, 236, 32));
        canvas.clear_and_draw_pill(
            16.0,
            Rgba::new(18, 18, 22, 236),
            Rgba::new(255, 255, 255, 36),
        );
        assert!(canvas.surface.is_some());
        assert!(canvas.pill_cache.is_some());
    }
}

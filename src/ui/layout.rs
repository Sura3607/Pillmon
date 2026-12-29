use std::fs;
use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum AnchorPosition {
    TopLeft,
    TopCenter,
    TopRight,
    LeftTop,
    LeftCenter,
    LeftBottom,
    RightTop,
    RightCenter,
    RightBottom,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl AnchorPosition {
    pub const ALL: [AnchorPosition; 12] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::LeftTop,
        Self::LeftCenter,
        Self::LeftBottom,
        Self::RightTop,
        Self::RightCenter,
        Self::RightBottom,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    #[inline]
    pub const fn is_side(self) -> bool {
        matches!(
            self,
            Self::LeftTop
                | Self::LeftCenter
                | Self::LeftBottom
                | Self::RightTop
                | Self::RightCenter
                | Self::RightBottom
        )
    }

    #[inline]
    pub const fn is_bottom(self) -> bool {
        matches!(
            self,
            Self::BottomLeft | Self::BottomCenter | Self::BottomRight
        )
    }

    #[inline]
    pub const fn is_left(self) -> bool {
        matches!(
            self,
            Self::LeftTop | Self::LeftCenter | Self::LeftBottom | Self::TopLeft | Self::BottomLeft
        )
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopCenter => "top_center",
            Self::TopRight => "top_right",
            Self::LeftTop => "left_top",
            Self::LeftCenter => "left_center",
            Self::LeftBottom => "left_bottom",
            Self::RightTop => "right_top",
            Self::RightCenter => "right_center",
            Self::RightBottom => "right_bottom",
            Self::BottomLeft => "bottom_left",
            Self::BottomCenter => "bottom_center",
            Self::BottomRight => "bottom_right",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "top_left" => Some(Self::TopLeft),
            "top_center" => Some(Self::TopCenter),
            "top_right" => Some(Self::TopRight),
            "left_top" => Some(Self::LeftTop),
            "left_center" => Some(Self::LeftCenter),
            "left_bottom" => Some(Self::LeftBottom),
            "right_top" => Some(Self::RightTop),
            "right_center" => Some(Self::RightCenter),
            "right_bottom" => Some(Self::RightBottom),
            "bottom_left" => Some(Self::BottomLeft),
            "bottom_center" => Some(Self::BottomCenter),
            "bottom_right" => Some(Self::BottomRight),
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct MonitorBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorBounds {
    #[inline]
    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    #[inline]
    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    #[inline]
    pub const fn is_portrait(self) -> bool {
        self.height() > self.width()
    }

    #[inline]
    pub const fn center(self) -> POINT {
        POINT {
            x: self.left + self.width() / 2,
            y: self.top + self.height() / 2,
        }
    }
}

#[inline]
pub fn scale_px(logical: i32, dpi: u32) -> i32 {
    ((logical * dpi as i32) + 48) / 96
}

pub fn primary_monitor_center() -> POINT {
    let mut mi = MONITORINFO {
        cbSize: core::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let bounds = unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcWork;
            MonitorBounds {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            }
        } else {
            MonitorBounds {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    };
    bounds.center()
}

pub fn monitor_work_area_for_point(pt: POINT) -> (MonitorBounds, POINT) {
    let mut mi = MONITORINFO {
        cbSize: core::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let bounds = unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcWork;
            MonitorBounds {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            }
        } else {
            MonitorBounds {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    };
    (bounds, bounds.center())
}

pub fn is_on_same_monitor_as_hwnd(hwnd: HWND, other_hwnd: HWND) -> bool {
    if other_hwnd.0.is_null() {
        return true;
    }
    unsafe {
        let mon_self = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mon_other = MonitorFromWindow(other_hwnd, MONITOR_DEFAULTTONEAREST);
        mon_self == mon_other
    }
}

pub fn monitor_full_rect_for_hwnd(hwnd: HWND) -> Option<MonitorBounds> {
    let mut mi = MONITORINFO {
        cbSize: core::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcMonitor;
            Some(MonitorBounds {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
        } else {
            None
        }
    }
}

pub fn compute_pos_in_rect(
    work: MonitorBounds,
    anchor: AnchorPosition,
    width: i32,
    height: i32,
    dpi: u32,
) -> (i32, i32) {
    let margin = scale_px(8, dpi);
    let work_w = work.width();
    let work_h = work.height();

    let raw_x = match anchor {
        AnchorPosition::TopLeft
        | AnchorPosition::BottomLeft
        | AnchorPosition::LeftTop
        | AnchorPosition::LeftCenter
        | AnchorPosition::LeftBottom => work.left + margin,
        AnchorPosition::TopCenter | AnchorPosition::BottomCenter => {
            work.left + (work_w - width) / 2
        }
        AnchorPosition::TopRight
        | AnchorPosition::BottomRight
        | AnchorPosition::RightTop
        | AnchorPosition::RightCenter
        | AnchorPosition::RightBottom => work.right - width - margin,
    };

    let raw_y = match anchor {
        AnchorPosition::TopLeft | AnchorPosition::TopCenter | AnchorPosition::TopRight => {
            work.top + margin
        }
        AnchorPosition::BottomLeft | AnchorPosition::BottomCenter | AnchorPosition::BottomRight => {
            work.bottom - height - margin
        }
        AnchorPosition::LeftTop | AnchorPosition::RightTop => {
            if work.is_portrait() {
                work.top + work_h / 5 - height / 2
            } else {
                work.top + work_h / 4 - height / 2
            }
        }
        AnchorPosition::LeftCenter | AnchorPosition::RightCenter => {
            work.top + (work_h - height) / 2
        }
        AnchorPosition::LeftBottom | AnchorPosition::RightBottom => {
            if work.is_portrait() {
                work.top + (work_h * 4) / 5 - height / 2
            } else {
                work.top + (work_h * 3) / 4 - height / 2
            }
        }
    };

    let min_x = work.left + margin;
    let max_x = (work.right - width - margin).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - height - margin).max(min_y);

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

pub fn find_nearest_anchor_in_rect(
    work: MonitorBounds,
    drop_center: (i32, i32),
    horiz_size: (i32, i32),
    side_size: (i32, i32),
    dpi: u32,
) -> AnchorPosition {
    let mut best = AnchorPosition::TopCenter;
    let mut best_dist = i128::MAX;
    let w_span = work.width().max(1) as i128;
    let h_span = work.height().max(1) as i128;
    let w2 = w_span * w_span;
    let h2 = h_span * h_span;

    for anchor in AnchorPosition::ALL {
        let (w, h) = if anchor.is_side() {
            side_size
        } else {
            horiz_size
        };
        let (tx, ty) = compute_pos_in_rect(work, anchor, w, h, dpi);
        let cx = tx + w / 2;
        let cy = ty + h / 2;
        let dx = (drop_center.0 - cx) as i128;
        let dy = (drop_center.1 - cy) as i128;
        // Aspect-ratio-normalized distance squared (dx/W)^2 + (dy/H)^2 scaled by W^2*H^2.
        let dist = dx * dx * h2 + dy * dy * w2;
        if dist < best_dist {
            best_dist = dist;
            best = anchor;
        }
    }

    best
}

pub fn find_snap_target(
    drop_center: POINT,
    horiz_size: (i32, i32),
    side_size: (i32, i32),
    dpi: u32,
) -> (POINT, AnchorPosition) {
    let (work, mon_center) = monitor_work_area_for_point(drop_center);
    let anchor = find_nearest_anchor_in_rect(
        work,
        (drop_center.x, drop_center.y),
        horiz_size,
        side_size,
        dpi,
    );
    (mon_center, anchor)
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct PillConfig {
    pub anchor: AnchorPosition,
    pub monitor_x: i32,
    pub monitor_y: i32,
    pub has_monitor: bool,
    pub vertical_on_sides: bool,
    pub locked: bool,
    pub active_module: usize,
}

impl Default for PillConfig {
    fn default() -> Self {
        Self {
            anchor: AnchorPosition::TopCenter,
            monitor_x: 0,
            monitor_y: 0,
            has_monitor: false,
            vertical_on_sides: true,
            locked: false,
            active_module: 0,
        }
    }
}

impl PillConfig {
    fn config_path() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        let mut p = PathBuf::from(base);
        p.push("pillmon");
        p.push("config.ini");
        Some(p)
    }

    pub fn format_config(&self) -> String {
        fn push_u64(out: &mut Vec<u8>, mut n: u64) {
            let mut digits = [0u8; 20];
            let mut len = 0usize;
            if n == 0 {
                digits[0] = b'0';
                len = 1;
            } else {
                while n > 0 {
                    digits[len] = b'0' + (n % 10) as u8;
                    len += 1;
                    n /= 10;
                }
            }
            for i in (0..len).rev() {
                out.push(digits[i]);
            }
        }

        fn push_i32(out: &mut Vec<u8>, v: i32) {
            if v < 0 {
                out.push(b'-');
                push_u64(out, v.unsigned_abs() as u64);
            } else {
                push_u64(out, v as u64);
            }
        }

        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"anchor=");
        buf.extend_from_slice(self.anchor.as_str().as_bytes());
        buf.extend_from_slice(b"\nmonitor_x=");
        push_i32(&mut buf, self.monitor_x);
        buf.extend_from_slice(b"\nmonitor_y=");
        push_i32(&mut buf, self.monitor_y);
        buf.extend_from_slice(b"\nhas_monitor=");
        buf.push(if self.has_monitor { b'1' } else { b'0' });
        buf.extend_from_slice(b"\nvertical_on_sides=");
        buf.push(if self.vertical_on_sides { b'1' } else { b'0' });
        buf.extend_from_slice(b"\nlocked=");
        buf.push(if self.locked { b'1' } else { b'0' });
        buf.extend_from_slice(b"\nactive_module=");
        push_u64(&mut buf, self.active_module as u64);
        buf.push(b'\n');
        // SAFETY: all appended bytes are valid ASCII.
        unsafe { String::from_utf8_unchecked(buf) }
    }

    pub fn parse_config(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((key, val)) = trimmed.split_once('=') else {
                continue;
            };
            let val = val.trim();
            match key.trim() {
                "anchor" => {
                    if let Some(a) = AnchorPosition::from_str(val) {
                        cfg.anchor = a;
                    }
                }
                "monitor_x" => {
                    if let Ok(v) = val.parse::<i32>() {
                        cfg.monitor_x = v;
                    }
                }
                "monitor_y" => {
                    if let Ok(v) = val.parse::<i32>() {
                        cfg.monitor_y = v;
                    }
                }
                "has_monitor" => {
                    cfg.has_monitor = matches!(val, "1" | "true");
                }
                "vertical_on_sides" => {
                    cfg.vertical_on_sides = !matches!(val, "0" | "false");
                }
                "locked" => {
                    cfg.locked = matches!(val, "1" | "true");
                }
                "active_module" => {
                    if let Ok(v) = val.parse::<usize>() {
                        cfg.active_module = v.min(5);
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn load_config() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        match fs::read_to_string(path) {
            Ok(text) => Self::parse_config(&text),
            Err(_) => Self::default(),
        }
    }

    pub fn save_config(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, self.format_config());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK_PRIMARY: MonitorBounds = MonitorBounds {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    const WORK_LEFT_SEC: MonitorBounds = MonitorBounds {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1040,
    };

    #[test]
    fn compute_pos_all_12_anchors_and_clamp() {
        let dpi = 96;
        let m = 8;

        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::TopLeft, 236, 32, dpi),
            (m, m)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::TopCenter, 236, 32, dpi),
            ((1920 - 236) / 2, m)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::TopRight, 236, 32, dpi),
            (1920 - 236 - m, m)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::BottomLeft, 236, 32, dpi),
            (m, 1040 - 32 - m)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::BottomCenter, 236, 32, dpi),
            ((1920 - 236) / 2, 1040 - 32 - m)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::BottomRight, 236, 32, dpi),
            (1920 - 236 - m, 1040 - 32 - m)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::LeftTop, 56, 116, dpi),
            (m, 1040 / 4 - 116 / 2)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::LeftCenter, 56, 116, dpi),
            (m, (1040 - 116) / 2)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::LeftBottom, 56, 116, dpi),
            (m, (1040 * 3) / 4 - 116 / 2)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::RightTop, 56, 116, dpi),
            (1920 - 56 - m, 1040 / 4 - 116 / 2)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::RightCenter, 56, 116, dpi),
            (1920 - 56 - m, (1040 - 116) / 2)
        );
        assert_eq!(
            compute_pos_in_rect(WORK_PRIMARY, AnchorPosition::RightBottom, 56, 116, dpi),
            (1920 - 56 - m, (1040 * 3) / 4 - 116 / 2)
        );

        // Expanded card on negative-X monitor stays strictly inside that monitor.
        let (ex, ey) =
            compute_pos_in_rect(WORK_LEFT_SEC, AnchorPosition::RightBottom, 320, 212, dpi);
        assert_eq!(ex, -320 - m);
        assert!(ey >= m && ey + 212 <= 1040 - m);
    }

    #[test]
    fn nearest_anchor_picks_expected_edges() {
        let h = (236, 32);
        let s = (56, 116);
        let dpi = 96;

        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (80, 20), h, s, dpi),
            AnchorPosition::TopLeft
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (960, 20), h, s, dpi),
            AnchorPosition::TopCenter
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (1860, 20), h, s, dpi),
            AnchorPosition::TopRight
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (30, 260), h, s, dpi),
            AnchorPosition::LeftTop
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (30, 520), h, s, dpi),
            AnchorPosition::LeftCenter
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (30, 780), h, s, dpi),
            AnchorPosition::LeftBottom
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (1890, 260), h, s, dpi),
            AnchorPosition::RightTop
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (1890, 520), h, s, dpi),
            AnchorPosition::RightCenter
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (1890, 780), h, s, dpi),
            AnchorPosition::RightBottom
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (100, 1020), h, s, dpi),
            AnchorPosition::BottomLeft
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (960, 1020), h, s, dpi),
            AnchorPosition::BottomCenter
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_PRIMARY, (1840, 1020), h, s, dpi),
            AnchorPosition::BottomRight
        );

        // Secondary negative-X monitor.
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_LEFT_SEC, (-960, 24), h, s, dpi),
            AnchorPosition::TopCenter
        );
        assert_eq!(
            find_nearest_anchor_in_rect(WORK_LEFT_SEC, (-30, 520), h, s, dpi),
            AnchorPosition::RightCenter
        );
    }

    #[test]
    fn config_round_trip() {
        let orig = PillConfig {
            anchor: AnchorPosition::RightCenter,
            monitor_x: -960,
            monitor_y: 520,
            has_monitor: true,
            vertical_on_sides: false,
            locked: true,
            active_module: 3,
        };
        let encoded = orig.format_config();
        let decoded = PillConfig::parse_config(&encoded);
        assert_eq!(decoded, orig);
    }

    #[test]
    fn portrait_monitor_20_50_80_and_normalized_snap() {
        // 23.8" 1080x1920 portrait monitor placed on the right with negative-Y overhang.
        let portrait = MonitorBounds {
            left: 1920,
            top: -420,
            right: 3000,
            bottom: 1460,
        };
        assert!(portrait.is_portrait());
        let h_px = portrait.height(); // 1880
        let dpi = 96;
        let m = 8;

        assert_eq!(
            compute_pos_in_rect(portrait, AnchorPosition::LeftTop, 56, 116, dpi),
            (1920 + m, -420 + h_px / 5 - 116 / 2)
        );
        assert_eq!(
            compute_pos_in_rect(portrait, AnchorPosition::RightCenter, 56, 116, dpi),
            (3000 - 56 - m, -420 + (h_px - 116) / 2)
        );
        assert_eq!(
            compute_pos_in_rect(portrait, AnchorPosition::RightBottom, 56, 116, dpi),
            (3000 - 56 - m, -420 + (h_px * 4) / 5 - 116 / 2)
        );

        // Expanded card clamping at 96, 120, and 144 DPI stays strictly inside portrait work area.
        for &test_dpi in &[96u32, 120, 144] {
            let ew = scale_px(320, test_dpi);
            let eh = scale_px(212, test_dpi);
            let margin = scale_px(8, test_dpi);
            for anchor in AnchorPosition::ALL {
                let (px, py) = compute_pos_in_rect(portrait, anchor, ew, eh, test_dpi);
                assert!(px >= portrait.left + margin);
                assert!(px + ew <= portrait.right - margin);
                assert!(py >= portrait.top + margin);
                assert!(py + eh <= portrait.bottom - margin);
            }
        }

        // Aspect-ratio-normalized snapping across the tall portrait monitor.
        let hz = (236, 32);
        let sd = (56, 116);
        assert_eq!(
            find_nearest_anchor_in_rect(portrait, (1960, -400), hz, sd, dpi),
            AnchorPosition::TopLeft
        );
        // ~14% from top along left bezel -> LeftTop (not pulled up to TopLeft).
        assert_eq!(
            find_nearest_anchor_in_rect(portrait, (1945, -420 + (h_px * 14) / 100), hz, sd, dpi),
            AnchorPosition::LeftTop
        );
        assert_eq!(
            find_nearest_anchor_in_rect(portrait, (1945, -420 + h_px / 2), hz, sd, dpi),
            AnchorPosition::LeftCenter
        );
        assert_eq!(
            find_nearest_anchor_in_rect(portrait, (2975, -420 + (h_px * 80) / 100), hz, sd, dpi),
            AnchorPosition::RightBottom
        );
        assert_eq!(
            find_nearest_anchor_in_rect(portrait, (2460, 1440), hz, sd, dpi),
            AnchorPosition::BottomCenter
        );
    }
}

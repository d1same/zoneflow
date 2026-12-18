use serde::{Deserialize, Serialize};

/// Integer screen rectangle in physical virtual-screen coordinates (PerMonitorV2 pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct RectI {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectI {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn from_xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        let cw = if w > 0 { w } else { 0 };
        let ch = if h > 0 { h } else { 0 };
        Self {
            left: x,
            top: y,
            right: x.saturating_add(cw),
            bottom: y.saturating_add(ch),
        }
    }

    pub const fn width(&self) -> i32 {
        let d = self.right.saturating_sub(self.left);
        if d > 0 { d } else { 0 }
    }

    pub const fn height(&self) -> i32 {
        let d = self.bottom.saturating_sub(self.top);
        if d > 0 { d } else { 0 }
    }

    pub const fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub const fn center(&self) -> (i32, i32) {
        (
            self.left.saturating_add(self.right.saturating_sub(self.left) / 2),
            self.top.saturating_add(self.bottom.saturating_sub(self.top) / 2),
        )
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn inset(&self, dx: i32, dy: i32) -> Self {
        let l = self.left.saturating_add(dx);
        let t = self.top.saturating_add(dy);
        let r = self.right.saturating_sub(dx).max(l);
        let b = self.bottom.saturating_sub(dy).max(t);
        Self::new(l, t, r, b)
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn union_many(rects: &[Self]) -> Option<Self> {
        let mut iter = rects.iter().copied();
        let first = iter.next()?;
        Some(iter.fold(first, |acc, r| acc.union(&r)))
    }

    /// Distance squared from point (x, y) to the nearest point inside this rectangle.
    /// Returns 0 if the point is inside. Uses i64 saturating arithmetic to avoid overflow.
    pub fn dist_sq_to_point(&self, x: i32, y: i32) -> i64 {
        let dx = if x < self.left {
            (self.left as i64) - (x as i64)
        } else if x > self.right {
            (x as i64) - (self.right as i64)
        } else {
            0
        };
        let dy = if y < self.top {
            (self.top as i64) - (y as i64)
        } else if y > self.bottom {
            (y as i64) - (self.bottom as i64)
        } else {
            0
        };
        dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
    }

    /// Translates screen coordinates into monitor-local coordinates relative to `origin`.
    pub const fn offset(&self, dx: i32, dy: i32) -> Self {
        Self::new(
            self.left.saturating_add(dx),
            self.top.saturating_add(dy),
            self.right.saturating_add(dx),
            self.bottom.saturating_add(dy),
        )
    }
}

/// Normalized rectangle in [0.0, 1.0] coordinates relative to a monitor's work area.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NormRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Safely clamps normalized bounds, rejecting NaN and Infinity to safe defaults.
    pub fn clamped(self) -> Self {
        let w = if self.w.is_finite() {
            self.w.clamp(0.05, 1.0)
        } else {
            0.5
        };
        let h = if self.h.is_finite() {
            self.h.clamp(0.05, 1.0)
        } else {
            0.5
        };
        let x = if self.x.is_finite() {
            self.x.clamp(0.0, 1.0 - w)
        } else {
            0.0
        };
        let y = if self.y.is_finite() {
            self.y.clamp(0.0, 1.0 - h)
        } else {
            0.0
        };
        Self { x, y, w, h }
    }

    /// Converts normalized [0.0, 1.0] bounds to exact physical pixel bounds inside `work_area`.
    /// When adjacent normalized zones share an exact edge (`a.x + a.w == b.x`), both round
    /// identically so zero-gap zones align flush with zero 1px seams.
    pub fn to_screen_rect(self, work_area: RectI) -> RectI {
        let safe = self.clamped();
        let wa_w = work_area.width() as f64;
        let wa_h = work_area.height() as f64;
        let left = work_area.left.saturating_add(((safe.x as f64) * wa_w).round() as i32);
        let top = work_area.top.saturating_add(((safe.y as f64) * wa_h).round() as i32);
        let right = if (safe.x + safe.w) >= 0.9999 {
            work_area.right
        } else {
            work_area
                .left
                .saturating_add((((safe.x + safe.w) as f64) * wa_w).round() as i32)
        };
        let bottom = if (safe.y + safe.h) >= 0.9999 {
            work_area.bottom
        } else {
            work_area
                .top
                .saturating_add((((safe.y + safe.h) as f64) * wa_h).round() as i32)
        };
        RectI::new(
            left,
            top,
            right.max(left.saturating_add(1)),
            bottom.max(top.saturating_add(1)),
        )
    }
}

/// Physical monitor descriptor captured from Win32 display APIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    /// Stable hardware/EDID fingerprint (falls back to device name + resolution).
    pub id: String,
    /// Human-friendly display label (e.g. "DELL U2723QE (2560×1440)").
    pub friendly_name: String,
    /// Full physical bounds including taskbar.
    pub bounds: RectI,
    /// Usable work area excluding taskbar and docked appbars.
    pub work_area: RectI,
    /// Effective DPI (96 = 100%, 144 = 150%, 192 = 200%).
    pub dpi: u32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn scale_factor(&self) -> f32 {
        (self.dpi as f32 / 96.0).clamp(1.0, 4.0)
    }
}

/// Computes a deterministic topology key from the currently connected monitors,
/// used for automatic profile switching when docking/undocking.
pub fn topology_signature(monitors: &[MonitorInfo]) -> String {
    let mut ids: Vec<&str> = monitors.iter().map(|m| m.id.as_str()).collect();
    ids.sort_unstable();
    ids.join("|")
}

/// Computes the adjusted `SetWindowPos` rectangle that compensates for Windows 10/11
/// invisible DWM drop-shadow borders.
pub fn compensate_dwm_borders(
    target_visual: RectI,
    current_window_rect: RectI,
    current_extended_frame: RectI,
) -> RectI {
    let margin_left = current_extended_frame
        .left
        .saturating_sub(current_window_rect.left)
        .clamp(0, 32);
    let margin_top = current_extended_frame
        .top
        .saturating_sub(current_window_rect.top)
        .clamp(0, 32);
    let margin_right = current_window_rect
        .right
        .saturating_sub(current_extended_frame.right)
        .clamp(0, 32);
    let margin_bottom = current_window_rect
        .bottom
        .saturating_sub(current_extended_frame.bottom)
        .clamp(0, 32);

    RectI::new(
        target_visual.left.saturating_sub(margin_left),
        target_visual.top.saturating_sub(margin_top),
        target_visual.right.saturating_add(margin_right),
        target_visual.bottom.saturating_add(margin_bottom),
    )
}

/// Direction for keyboard zone navigation and multi-zone expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Finds which zone(s) the cursor at `(x, y)` activates.
pub fn hit_test_zones(
    zones: &[RectI],
    x: i32,
    y: i32,
    allow_border_span: bool,
    border_sensitivity_px: i32,
) -> Vec<usize> {
    if zones.is_empty() {
        return Vec::new();
    }

    let clamped_sens = border_sensitivity_px.clamp(0, 64);
    if allow_border_span && clamped_sens > 0 {
        let thresh_sq = (clamped_sens as i64) * (clamped_sens as i64);
        let nearby: Vec<usize> = zones
            .iter()
            .enumerate()
            .filter(|(_, r)| r.dist_sq_to_point(x, y) <= thresh_sq)
            .map(|(i, _)| i)
            .collect();
        if nearby.len() >= 2 {
            return nearby;
        }
    }

    if let Some((idx, _)) = zones
        .iter()
        .enumerate()
        .filter(|(_, r)| r.contains(x, y))
        .min_by_key(|(_, r)| (r.width() as i64) * (r.height() as i64))
    {
        return vec![idx];
    }

    let max_gap_sq = 48_i64 * 48_i64;
    if let Some((idx, _)) = zones
        .iter()
        .enumerate()
        .map(|(i, r)| (i, r.dist_sq_to_point(x, y)))
        .filter(|(_, d)| *d <= max_gap_sq)
        .min_by_key(|(_, d)| *d)
    {
        return vec![idx];
    }

    Vec::new()
}

/// Finds the best neighboring zone in `dir` from `current_rect`.
pub fn find_neighbor_zone(zones: &[RectI], current_rect: RectI, dir: Direction) -> Option<usize> {
    let (cx, cy) = current_rect.center();
    let mut best: Option<(usize, i64)> = None;

    for (idx, z) in zones.iter().enumerate() {
        if *z == current_rect {
            continue;
        }
        let (zx, zy) = z.center();
        let dx = (zx as i64) - (cx as i64);
        let dy = (zy as i64) - (cy as i64);

        let (primary, secondary) = match dir {
            Direction::Left => (-dx, dy.abs()),
            Direction::Right => (dx, dy.abs()),
            Direction::Up => (-dy, dx.abs()),
            Direction::Down => (dy, dx.abs()),
        };

        if primary <= 8 {
            continue;
        }
        let score = primary.saturating_add(secondary.saturating_mul(2));
        if best.is_none_or(|(_, best_score)| score < best_score) {
            best = Some((idx, score));
        }
    }

    best.map(|(idx, _)| idx)
}

/// Geometry for the Top-Edge Quick-Drop Bar centered near the top of a monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickDropBarGeometry {
    pub trigger_strip: RectI,
    pub pill_rect: RectI,
    pub mini_zones: Vec<RectI>,
}

impl QuickDropBarGeometry {
    pub fn compute(monitor: &MonitorInfo, norm_zones: &[NormRect]) -> Self {
        let scale = monitor.scale_factor();
        let wa = monitor.work_area;

        let pill_w = ((300.0 * scale).round() as i32)
            .min(wa.width().saturating_sub(32))
            .max(160);
        let pill_h = (132.0 * scale).round() as i32;
        let top_margin = (10.0 * scale).round() as i32;
        let pill_left = wa.left.saturating_add((wa.width().saturating_sub(pill_w)) / 2);
        let pill_top = wa.top.saturating_add(top_margin);
        let pill_rect = RectI::from_xywh(pill_left, pill_top, pill_w, pill_h);

        let trigger_w = (pill_w.saturating_add((120.0 * scale).round() as i32)).min(wa.width());
        let trigger_h = (22.0 * scale).round() as i32;
        let trigger_left = wa.left.saturating_add((wa.width().saturating_sub(trigger_w)) / 2);
        let trigger_strip = RectI::from_xywh(trigger_left, wa.top, trigger_w, trigger_h);

        let pad_x = (14.0 * scale).round() as i32;
        let header_h = (28.0 * scale).round() as i32;
        let pad_b = (12.0 * scale).round() as i32;
        let preview_area = RectI::new(
            pill_rect.left.saturating_add(pad_x),
            pill_rect.top.saturating_add(header_h),
            pill_rect.right.saturating_sub(pad_x),
            pill_rect.bottom.saturating_sub(pad_b),
        );

        let mini_gap = (3.0 * scale).round() as i32;
        let mini_zones = norm_zones
            .iter()
            .map(|nr| nr.to_screen_rect(preview_area).inset(mini_gap, mini_gap))
            .collect();

        Self {
            trigger_strip,
            pill_rect,
            mini_zones,
        }
    }

    pub fn hit_test_mini_zone(&self, x: i32, y: i32) -> Option<usize> {
        if !self.pill_rect.contains(x, y) {
            return None;
        }
        self.mini_zones
            .iter()
            .enumerate()
            .filter(|(_, r)| r.contains(x, y))
            .min_by_key(|(_, r)| (r.width() as i64) * (r.height() as i64))
            .map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dwm_border_compensation_matches_visual_bounds() {
        let target_visual = RectI::new(0, 0, 960, 1040);
        let current_window = RectI::new(93, 100, 907, 707);
        let current_extended = RectI::new(100, 100, 900, 700);

        let adjusted = compensate_dwm_borders(target_visual, current_window, current_extended);
        assert_eq!(adjusted, RectI::new(-7, 0, 967, 1047));
    }

    #[test]
    fn extreme_coordinates_never_overflow_or_panic() {
        let extreme = RectI::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert!(extreme.width() > 0);
        assert!(extreme.height() > 0);
        let _ = extreme.center();
        let _ = extreme.dist_sq_to_point(i32::MAX, i32::MIN);
        let _ = extreme.inset(100, 100);
        let _ = extreme.offset(500, -500);
    }

    #[test]
    fn norm_rect_rejects_nan_and_infinity() {
        let bad = NormRect::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN).clamped();
        assert!(bad.x.is_finite() && bad.y.is_finite() && bad.w.is_finite() && bad.h.is_finite());
        assert!(bad.w >= 0.05 && bad.h >= 0.05);
        assert!(bad.x + bad.w <= 1.0001 && bad.y + bad.h <= 1.0001);
    }

    #[test]
    fn border_span_hit_test_selects_adjacent_zones() {
        let zones = vec![
            RectI::new(8, 8, 956, 1032),
            RectI::new(964, 8, 1912, 1032),
        ];
        let hit = hit_test_zones(&zones, 960, 500, true, 24);
        assert_eq!(hit, vec![0, 1]);

        let hit_single = hit_test_zones(&zones, 300, 500, true, 24);
        assert_eq!(hit_single, vec![0]);
    }

    #[test]
    fn neighbor_navigation_moves_along_axis() {
        let zones = vec![
            RectI::new(0, 0, 960, 540),
            RectI::new(960, 0, 1920, 540),
            RectI::new(0, 540, 960, 1080),
            RectI::new(960, 540, 1920, 1080),
        ];
        assert_eq!(find_neighbor_zone(&zones, zones[0], Direction::Right), Some(1));
        assert_eq!(find_neighbor_zone(&zones, zones[0], Direction::Down), Some(2));
        assert_eq!(find_neighbor_zone(&zones, zones[0], Direction::Left), None);
        assert_eq!(find_neighbor_zone(&zones, zones[3], Direction::Up), Some(1));
    }

    #[test]
    fn quick_drop_bar_maps_mini_zones_inside_pill() {
        let mon = MonitorInfo {
            id: "MON1".into(),
            friendly_name: "Primary".into(),
            bounds: RectI::new(0, 0, 1920, 1080),
            work_area: RectI::new(0, 0, 1920, 1040),
            dpi: 96,
            is_primary: true,
        };
        let norm = vec![
            NormRect::new(0.0, 0.0, 0.5, 1.0),
            NormRect::new(0.5, 0.0, 0.5, 1.0),
        ];
        let qd = QuickDropBarGeometry::compute(&mon, &norm);
        assert!(qd.trigger_strip.contains(960, 5));
        let (c0x, c0y) = qd.mini_zones[0].center();
        let (c1x, c1y) = qd.mini_zones[1].center();
        assert_eq!(qd.hit_test_mini_zone(c0x, c0y), Some(0));
        assert_eq!(qd.hit_test_mini_zone(c1x, c1y), Some(1));
    }

    #[test]
    fn topology_signature_is_order_independent() {
        let m1 = MonitorInfo {
            id: "B".into(),
            friendly_name: "".into(),
            bounds: RectI::default(),
            work_area: RectI::default(),
            dpi: 96,
            is_primary: false,
        };
        let m2 = MonitorInfo {
            id: "A".into(),
            friendly_name: "".into(),
            bounds: RectI::default(),
            work_area: RectI::default(),
            dpi: 96,
            is_primary: true,
        };
        assert_eq!(
            topology_signature(&[m1.clone(), m2.clone()]),
            topology_signature(&[m2, m1])
        );
    }
}

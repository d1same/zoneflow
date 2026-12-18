use serde::{Deserialize, Serialize};

use crate::model::geometry::{NormRect, RectI};

/// Hard security bounds against crafted/corrupted JSON triggering stack overflow or memory amplification.
pub const MAX_SPLIT_DEPTH: usize = 8;
pub const MAX_ZONES_PER_LAYOUT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitAxis {
    /// Splits left | right (vertical divider line).
    Vertical,
    /// Splits top / bottom (horizontal divider line).
    Horizontal,
}

/// Resolution-independent binary split tree for Grid layouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SplitNode {
    Leaf,
    Split {
        axis: SplitAxis,
        /// Ratio of first child in [0.10, 0.90].
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

/// Identifies a divider inside a `SplitNode` tree for interactive dragging in the Layout Editor.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitDivider {
    pub path: Vec<bool>,
    pub axis: SplitAxis,
    pub parent_rect: NormRect,
    pub ratio: f32,
}

fn sanitize_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.10, 0.90)
    } else {
        0.5
    }
}

impl SplitNode {
    pub fn split_vertical(ratio: f32, first: SplitNode, second: SplitNode) -> Self {
        Self::Split {
            axis: SplitAxis::Vertical,
            ratio: sanitize_ratio(ratio),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    pub fn split_horizontal(ratio: f32, first: SplitNode, second: SplitNode) -> Self {
        Self::Split {
            axis: SplitAxis::Horizontal,
            ratio: sanitize_ratio(ratio),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    /// Collapses any branch deeper than `MAX_SPLIT_DEPTH`, caps total leaves, and clamps non-finite ratios.
    pub fn sanitize(&mut self) {
        let mut remaining = MAX_ZONES_PER_LAYOUT;
        self.sanitize_inner(0, &mut remaining);
    }

    fn sanitize_inner(&mut self, depth: usize, remaining_leaves: &mut usize) {
        if depth >= MAX_SPLIT_DEPTH || *remaining_leaves <= 1 {
            *self = SplitNode::Leaf;
            *remaining_leaves = remaining_leaves.saturating_sub(1);
            return;
        }
        match self {
            SplitNode::Leaf => {
                *remaining_leaves = remaining_leaves.saturating_sub(1);
            }
            SplitNode::Split {
                ratio,
                first,
                second,
                ..
            } => {
                *ratio = sanitize_ratio(*ratio);
                first.sanitize_inner(depth + 1, remaining_leaves);
                if *remaining_leaves == 0 {
                    // Collapse split if budget exhausted
                    let replacement = std::mem::replace(first.as_mut(), SplitNode::Leaf);
                    *self = replacement;
                } else {
                    second.sanitize_inner(depth + 1, remaining_leaves);
                }
            }
        }
    }

    pub fn leaf_count(&self) -> usize {
        self.leaf_count_bounded(0)
    }

    fn leaf_count_bounded(&self, depth: usize) -> usize {
        if depth >= MAX_SPLIT_DEPTH {
            return 1;
        }
        match self {
            SplitNode::Leaf => 1,
            SplitNode::Split { first, second, .. } => {
                (first.leaf_count_bounded(depth + 1) + second.leaf_count_bounded(depth + 1))
                    .min(MAX_ZONES_PER_LAYOUT)
            }
        }
    }

    /// Evaluates normalized leaf rectangles in deterministic left-to-right / top-to-bottom order.
    pub fn to_norm_rects(&self) -> Vec<NormRect> {
        let mut out = Vec::new();
        self.collect_rects(NormRect::new(0.0, 0.0, 1.0, 1.0), 0, &mut out);
        out
    }

    fn collect_rects(&self, bounds: NormRect, depth: usize, out: &mut Vec<NormRect>) {
        if out.len() >= MAX_ZONES_PER_LAYOUT {
            return;
        }
        if depth >= MAX_SPLIT_DEPTH {
            out.push(bounds);
            return;
        }
        match self {
            SplitNode::Leaf => out.push(bounds),
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let r = sanitize_ratio(*ratio);
                let (b1, b2) = split_norm_rect(bounds, *axis, r);
                first.collect_rects(b1, depth + 1, out);
                second.collect_rects(b2, depth + 1, out);
            }
        }
    }

    /// Collects all internal split dividers so the visual editor can drag them directly.
    pub fn dividers(&self) -> Vec<SplitDivider> {
        let mut out = Vec::new();
        let mut path = Vec::new();
        self.collect_dividers(NormRect::new(0.0, 0.0, 1.0, 1.0), 0, &mut path, &mut out);
        out
    }

    fn collect_dividers(
        &self,
        bounds: NormRect,
        depth: usize,
        path: &mut Vec<bool>,
        out: &mut Vec<SplitDivider>,
    ) {
        if depth >= MAX_SPLIT_DEPTH || out.len() >= MAX_ZONES_PER_LAYOUT {
            return;
        }
        if let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        {
            let r = sanitize_ratio(*ratio);
            out.push(SplitDivider {
                path: path.clone(),
                axis: *axis,
                parent_rect: bounds,
                ratio: r,
            });
            let (b1, b2) = split_norm_rect(bounds, *axis, r);
            path.push(false);
            first.collect_dividers(b1, depth + 1, path, out);
            path.pop();
            path.push(true);
            second.collect_dividers(b2, depth + 1, path, out);
            path.pop();
        }
    }

    /// Updates the ratio of the divider located at `path`.
    pub fn set_divider_ratio(&mut self, path: &[bool], new_ratio: f32) -> bool {
        match (path.split_first(), self) {
            (None, SplitNode::Split { ratio, .. }) => {
                *ratio = sanitize_ratio(new_ratio);
                true
            }
            (Some((&go_second, rest)), SplitNode::Split { first, second, .. }) => {
                if go_second {
                    second.set_divider_ratio(rest, new_ratio)
                } else {
                    first.set_divider_ratio(rest, new_ratio)
                }
            }
            _ => false,
        }
    }

    /// Splits leaf at `leaf_index` into two halves along `axis` (bounded by depth and max zones).
    #[cfg(test)]
    pub fn split_leaf(&mut self, leaf_index: usize, axis: SplitAxis) -> bool {
        self.split_leaf_at_ratio(leaf_index, axis, 0.5)
    }

    /// Splits leaf at `leaf_index` along `axis` at a specific `ratio` (e.g. exact cursor click position).
    pub fn split_leaf_at_ratio(&mut self, leaf_index: usize, axis: SplitAxis, ratio: f32) -> bool {
        if self.leaf_count() >= MAX_ZONES_PER_LAYOUT {
            return false;
        }
        let mut cursor = 0;
        let clamped_ratio = sanitize_ratio(ratio);
        self.split_leaf_inner(leaf_index, axis, clamped_ratio, 0, &mut cursor)
    }

    fn split_leaf_inner(
        &mut self,
        target: usize,
        axis: SplitAxis,
        split_ratio: f32,
        depth: usize,
        cursor: &mut usize,
    ) -> bool {
        match self {
            SplitNode::Leaf => {
                if *cursor == target {
                    if depth >= MAX_SPLIT_DEPTH {
                        return false;
                    }
                    *self = SplitNode::Split {
                        axis,
                        ratio: split_ratio,
                        first: Box::new(SplitNode::Leaf),
                        second: Box::new(SplitNode::Leaf),
                    };
                    true
                } else {
                    *cursor += 1;
                    false
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.split_leaf_inner(target, axis, split_ratio, depth + 1, cursor)
                    || second.split_leaf_inner(target, axis, split_ratio, depth + 1, cursor)
            }
        }
    }

    /// Removes/merges leaf at `leaf_index` into its sibling (cannot delete the sole remaining root leaf).
    pub fn remove_leaf(&mut self, leaf_index: usize) -> bool {
        if self.leaf_count() <= 1 {
            return false;
        }
        let mut cursor = 0;
        self.remove_leaf_inner(leaf_index, &mut cursor)
    }

    fn remove_leaf_inner(&mut self, target: usize, cursor: &mut usize) -> bool {
        match self {
            SplitNode::Leaf => {
                *cursor += 1;
                false
            }
            SplitNode::Split { first, second, .. } => {
                if matches!(first.as_ref(), SplitNode::Leaf) && *cursor == target {
                    let replacement = std::mem::replace(second.as_mut(), SplitNode::Leaf);
                    *self = replacement;
                    return true;
                }
                if first.remove_leaf_inner(target, cursor) {
                    return true;
                }
                if matches!(second.as_ref(), SplitNode::Leaf) && *cursor == target {
                    let replacement = std::mem::replace(first.as_mut(), SplitNode::Leaf);
                    *self = replacement;
                    return true;
                }
                second.remove_leaf_inner(target, cursor)
            }
        }
    }
}

fn split_norm_rect(bounds: NormRect, axis: SplitAxis, ratio: f32) -> (NormRect, NormRect) {
    match axis {
        SplitAxis::Vertical => {
            let w1 = bounds.w * ratio;
            let w2 = bounds.w - w1;
            (
                NormRect::new(bounds.x, bounds.y, w1, bounds.h),
                NormRect::new(bounds.x + w1, bounds.y, w2, bounds.h),
            )
        }
        SplitAxis::Horizontal => {
            let h1 = bounds.h * ratio;
            let h2 = bounds.h - h1;
            (
                NormRect::new(bounds.x, bounds.y, bounds.w, h1),
                NormRect::new(bounds.x, bounds.y + h1, bounds.w, h2),
            )
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LayoutKind {
    Grid(SplitNode),
    Canvas(Vec<NormRect>),
}

/// Named zone layout assignable to any monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneLayout {
    pub id: String,
    pub name: String,
    pub kind: LayoutKind,
    /// Spacing between zones and monitor work-area edges in logical pixels (`0` = flush zero-gap).
    pub spacing: i32,
    pub is_builtin: bool,
}

impl ZoneLayout {
    pub fn sanitize(&mut self) {
        self.spacing = self.spacing.clamp(0, 64);
        match &mut self.kind {
            LayoutKind::Grid(root) => root.sanitize(),
            LayoutKind::Canvas(rects) => {
                rects.truncate(MAX_ZONES_PER_LAYOUT);
                if rects.is_empty() {
                    rects.push(NormRect::new(0.0, 0.0, 1.0, 1.0));
                }
                for r in rects {
                    *r = r.clamped();
                }
            }
        }
    }

    pub fn normalized_zones(&self) -> Vec<NormRect> {
        match &self.kind {
            LayoutKind::Grid(root) => root.to_norm_rects(),
            LayoutKind::Canvas(rects) => rects
                .iter()
                .take(MAX_ZONES_PER_LAYOUT)
                .map(|r| r.clamped())
                .collect(),
        }
    }

    pub fn zone_count(&self) -> usize {
        match &self.kind {
            LayoutKind::Grid(root) => root.leaf_count(),
            LayoutKind::Canvas(rects) => rects.len().min(MAX_ZONES_PER_LAYOUT),
        }
    }

    /// Computes physical pixel rectangles for every zone on `work_area`.
    /// When `zero_gap` is true (or `self.spacing == 0`), zones sit flush edge-to-edge with 0 px gaps.
    pub fn compute_screen_rects_ex(&self, work_area: RectI, dpi: u32, zero_gap: bool) -> Vec<RectI> {
        let effective_spacing = if zero_gap { 0 } else { self.spacing.clamp(0, 64) };
        if effective_spacing == 0 {
            return self
                .normalized_zones()
                .into_iter()
                .map(|nr| nr.to_screen_rect(work_area))
                .collect();
        }

        let scale = (dpi as f32 / 96.0).clamp(1.0, 4.0);
        let gap = ((effective_spacing as f32) * scale).round() as i32;
        let half_gap = gap / 2;
        let outer_area = work_area.inset(half_gap, half_gap);

        self.normalized_zones()
            .into_iter()
            .map(|nr| nr.to_screen_rect(outer_area).inset(half_gap, half_gap))
            .collect()
    }

    #[cfg(test)]
    pub fn compute_screen_rects(&self, work_area: RectI, dpi: u32) -> Vec<RectI> {
        self.compute_screen_rects_ex(work_area, dpi, false)
    }
}

/// Rich built-in layout templates modeled after FancyZones + developer/ultrawide presets.
pub fn builtin_layouts() -> Vec<ZoneLayout> {
    vec![
        ZoneLayout {
            id: "builtin-columns-2".into(),
            name: "2 Columns".into(),
            kind: LayoutKind::Grid(SplitNode::split_vertical(
                0.5,
                SplitNode::Leaf,
                SplitNode::Leaf,
            )),
            spacing: 8,
            is_builtin: true,
        },
        ZoneLayout {
            id: "builtin-columns-3".into(),
            name: "3 Columns".into(),
            kind: LayoutKind::Grid(SplitNode::split_vertical(
                1.0 / 3.0,
                SplitNode::Leaf,
                SplitNode::split_vertical(0.5, SplitNode::Leaf, SplitNode::Leaf),
            )),
            spacing: 8,
            is_builtin: true,
        },
        ZoneLayout {
            id: "builtin-priority-grid".into(),
            name: "Priority Grid".into(),
            kind: LayoutKind::Grid(SplitNode::split_vertical(
                0.25,
                SplitNode::Leaf,
                SplitNode::split_vertical(2.0 / 3.0, SplitNode::Leaf, SplitNode::Leaf),
            )),
            spacing: 8,
            is_builtin: true,
        },
        ZoneLayout {
            id: "builtin-coding-ide".into(),
            name: "Coding IDE".into(),
            kind: LayoutKind::Grid(SplitNode::split_vertical(
                0.62,
                SplitNode::Leaf,
                SplitNode::split_horizontal(0.58, SplitNode::Leaf, SplitNode::Leaf),
            )),
            spacing: 8,
            is_builtin: true,
        },
        ZoneLayout {
            id: "builtin-grid-2x2".into(),
            name: "2x2 Grid".into(),
            kind: LayoutKind::Grid(SplitNode::split_vertical(
                0.5,
                SplitNode::split_horizontal(0.5, SplitNode::Leaf, SplitNode::Leaf),
                SplitNode::split_horizontal(0.5, SplitNode::Leaf, SplitNode::Leaf),
            )),
            spacing: 8,
            is_builtin: true,
        },
        ZoneLayout {
            id: "builtin-rows-2".into(),
            name: "2 Rows".into(),
            kind: LayoutKind::Grid(SplitNode::split_horizontal(
                0.5,
                SplitNode::Leaf,
                SplitNode::Leaf,
            )),
            spacing: 8,
            is_builtin: true,
        },
        ZoneLayout {
            id: "builtin-focus-canvas".into(),
            name: "Focus Center".into(),
            kind: LayoutKind::Canvas(vec![
                NormRect::new(0.12, 0.05, 0.76, 0.90),
                NormRect::new(0.0, 0.0, 0.48, 1.0),
                NormRect::new(0.52, 0.0, 0.48, 1.0),
            ]),
            spacing: 8,
            is_builtin: true,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_remove_preserves_valid_tree() {
        let mut root = SplitNode::Leaf;
        assert_eq!(root.leaf_count(), 1);
        assert!(root.split_leaf(0, SplitAxis::Vertical));
        assert_eq!(root.leaf_count(), 2);
        assert!(root.split_leaf(1, SplitAxis::Horizontal));
        assert_eq!(root.leaf_count(), 3);

        let rects = root.to_norm_rects();
        assert_eq!(rects.len(), 3);
        assert!((rects[0].w - 0.5).abs() < 1e-5);
        assert!((rects[1].h - 0.5).abs() < 1e-5);
        assert!((rects[2].y - 0.5).abs() < 1e-5);

        assert!(root.remove_leaf(1));
        assert_eq!(root.leaf_count(), 2);
        assert!(root.remove_leaf(1));
        assert_eq!(root.leaf_count(), 1);
        assert!(!root.remove_leaf(0));
    }

    #[test]
    fn screen_rects_respect_uniform_spacing_and_dpi() {
        let layouts = builtin_layouts();
        let cols2 = layouts.iter().find(|l| l.id == "builtin-columns-2").unwrap();
        let wa = RectI::new(0, 0, 1920, 1040);
        let rects = cols2.compute_screen_rects(wa, 144);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].left, 12);
        assert_eq!(rects[0].top, 12);
        assert_eq!(rects[1].right, 1908);
        assert_eq!(rects[1].left - rects[0].right, 12);
    }

    #[test]
    fn zero_gap_mode_is_pixel_flush_across_resolutions_and_dpis() {
        let layouts = builtin_layouts();
        let work_areas = [
            RectI::new(0, 0, 1920, 1040),
            RectI::new(0, 0, 2560, 1400),
            RectI::new(0, 0, 3840, 2112),
            RectI::new(-1920, 0, 0, 1040),
        ];
        for wa in work_areas {
            for dpi in [96, 120, 144, 192] {
                // 3 Columns: zone[0].right == zone[1].left, zone[1].right == zone[2].left, outer edges flush
                let cols3 = layouts.iter().find(|l| l.id == "builtin-columns-3").unwrap();
                let r = cols3.compute_screen_rects_ex(wa, dpi, true);
                assert_eq!(r[0].left, wa.left);
                assert_eq!(r[0].right, r[1].left);
                assert_eq!(r[1].right, r[2].left);
                assert_eq!(r[2].right, wa.right);
                assert_eq!(r[0].top, wa.top);
                assert_eq!(r[0].bottom, wa.bottom);

                // Coding IDE: left flush with right stack, top-right flush with bottom-right
                let ide = layouts.iter().find(|l| l.id == "builtin-coding-ide").unwrap();
                let ir = ide.compute_screen_rects_ex(wa, dpi, true);
                assert_eq!(ir[0].left, wa.left);
                assert_eq!(ir[0].right, ir[1].left);
                assert_eq!(ir[0].right, ir[2].left);
                assert_eq!(ir[1].bottom, ir[2].top);
                assert_eq!(ir[2].right, wa.right);
                assert_eq!(ir[2].bottom, wa.bottom);
            }
        }
    }

    #[test]
    fn deeply_nested_adversarial_tree_is_sanitized_without_overflow() {
        let mut node = SplitNode::Leaf;
        for _ in 0..80 {
            node = SplitNode::Split {
                axis: SplitAxis::Vertical,
                ratio: f32::NAN,
                first: Box::new(node),
                second: Box::new(SplitNode::Leaf),
            };
        }
        node.sanitize();
        let rects = node.to_norm_rects();
        assert!(!rects.is_empty() && rects.len() <= MAX_ZONES_PER_LAYOUT);
        assert!(rects.iter().all(|r| r.x.is_finite() && r.w.is_finite()));
    }

    #[test]
    fn divider_ratio_updates_clamped() {
        let mut root = SplitNode::split_vertical(0.5, SplitNode::Leaf, SplitNode::Leaf);
        let divs = root.dividers();
        assert_eq!(divs.len(), 1);
        assert!(root.set_divider_ratio(&divs[0].path, 0.99));
        let rects = root.to_norm_rects();
        assert!((rects[0].w - 0.90).abs() < 1e-5);
    }
}

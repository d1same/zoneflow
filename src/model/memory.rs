use std::collections::HashMap;

use crate::model::geometry::RectI;

/// Tracks a window's pre-snap bounds and its assigned zone(s) for Smart Window Memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnappedWindowRecord {
    pub hwnd: isize,
    pub original_rect: RectI,
    pub monitor_id: String,
    pub layout_id: String,
    pub zone_indices: Vec<usize>,
    pub last_snapped_rect: RectI,
}

#[derive(Debug, Default)]
pub struct WindowMemory {
    records: HashMap<isize, SnappedWindowRecord>,
}

impl WindowMemory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a snap event. Preserves the *initial* pre-snap `original_rect` if the window
    /// was already snapped and is merely moving from one zone to another.
    pub fn record_snap(
        &mut self,
        hwnd: isize,
        current_rect: RectI,
        monitor_id: String,
        layout_id: String,
        zone_indices: Vec<usize>,
        snapped_rect: RectI,
    ) {
        let original_rect = self
            .records
            .get(&hwnd)
            .map(|r| r.original_rect)
            .unwrap_or(current_rect);

        self.records.insert(
            hwnd,
            SnappedWindowRecord {
                hwnd,
                original_rect,
                monitor_id,
                layout_id,
                zone_indices,
                last_snapped_rect: snapped_rect,
            },
        );
    }

    pub fn get(&self, hwnd: isize) -> Option<&SnappedWindowRecord> {
        self.records.get(&hwnd)
    }

    /// Removes and returns the remembered pre-snap size when a user unsnaps a window.
    pub fn take_original_rect(&mut self, hwnd: isize) -> Option<RectI> {
        self.records.remove(&hwnd).map(|r| r.original_rect)
    }

    pub fn forget(&mut self, hwnd: isize) {
        self.records.remove(&hwnd);
    }

    pub fn prune<F: Fn(isize) -> bool>(&mut self, is_alive: F) {
        self.records.retain(|&hwnd, _| is_alive(hwnd));
    }

    pub fn all_records(&self) -> Vec<SnappedWindowRecord> {
        self.records.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_original_rect_across_multiple_zone_hops() {
        let mut mem = WindowMemory::new();
        let orig = RectI::new(100, 100, 900, 700);
        let z0 = RectI::new(0, 0, 960, 1040);
        let z1 = RectI::new(960, 0, 1920, 1040);

        mem.record_snap(42, orig, "M1".into(), "L1".into(), vec![0], z0);
        // Move to zone 1 while already snapped -> original_rect must still be `orig`
        mem.record_snap(42, z0, "M1".into(), "L1".into(), vec![1], z1);

        let rec = mem.get(42).unwrap();
        assert_eq!(rec.original_rect, orig);
        assert_eq!(rec.zone_indices, vec![1]);
        assert_eq!(mem.take_original_rect(42), Some(orig));
        assert!(mem.get(42).is_none());
    }
}

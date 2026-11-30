//! Where a fix leaves footprints: the rule live samples (`pipeline`) and
//! imported history (`imports`) share, so an import explores exactly what
//! the same trip would have explored live.
//!
//! A fix uncovers its own resolution-9 cell. When it follows the previous
//! footprint closely (within [`BRIDGE_MS`] and [`BRIDGE_M`]), the cells in
//! between are uncovered too, up to [`BRIDGE_CELLS`]. A fix that would mean
//! moving faster than [`MAX_SPEED_MPS`] from the previous one is a jump (a
//! GPS glitch, spoofing) and leaves nothing.
use h3o::CellIndex;

use crate::{
    math::{self, Point},
    odometer::MAX_SPEED_MPS,
};

/// Only fixes at least this good feed stays, distance and footprints.
pub const FINE_ACCURACY_M: f64 = 100.0;
/// Footprints between two fixes are filled in when they are at most this far apart.
pub const BRIDGE_MS: i64 = 5 * 60 * 1000;
pub const BRIDGE_M: f64 = 5_000.0;
pub const BRIDGE_CELLS: usize = 64;

/// What a good fix does to the scratch map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Still in the cell of the last footprint.
    Same,
    /// An implausible jump: no footprint.
    Jump,
    /// These cells are uncovered (the fix's own last).
    Cells(Vec<CellIndex>),
}

/// The step of a fix in `cell` at `position`, `at_ms`.
///
/// `last_cell` is the cell of the last footprint, left at `footprint_ms`;
/// `previous` is the previous good fix. The fix continues the last
/// footprint only when that previous fix left it: after a rejected jump it
/// did not, so the next fix starts over instead of drawing a line of cells
/// from wherever the last footprint was.
pub fn step(
    cell: CellIndex,
    position: Point,
    at_ms: i64,
    last_cell: Option<CellIndex>,
    previous: Option<(Point, i64)>,
    footprint_ms: i64,
) -> Step {
    if last_cell == Some(cell) {
        return Step::Same;
    }
    let recent = previous.filter(|(_, from_ms)| at_ms - from_ms <= BRIDGE_MS);
    if let Some((from, from_ms)) = recent {
        let seconds = ((at_ms - from_ms) as f64 / 1000.0).max(1.0);
        if math::distance(from, position) / seconds > MAX_SPEED_MPS {
            return Step::Jump;
        }
    }
    let connected = recent.filter(|(_, from_ms)| *from_ms == footprint_ms);
    Step::Cells(match (last_cell, connected) {
        (Some(from_cell), Some((from, _))) if math::distance(from, position) <= BRIDGE_M => {
            math::cells_between(from_cell, cell, BRIDGE_CELLS)
        }
        _ => vec![cell],
    })
}

/// A run of fixes in time order, as an import reads them: the state live
/// samples keep in `LiveState`, without the rest.
#[derive(Debug, Default)]
pub struct Trail {
    last_cell: Option<CellIndex>,
    previous: Option<(Point, i64)>,
    footprint_ms: i64,
}

impl Trail {
    /// The cells a fix uncovers (none for a coarse fix, a jump, or the cell
    /// it is already in). `accuracy` is in metres; `None` when the source
    /// gives none (it is a derived position, accurate enough).
    pub fn push(&mut self, lat: f64, lng: f64, at_ms: i64, accuracy: Option<f64>) -> Vec<CellIndex> {
        if accuracy.is_some_and(|metres| !(0.0..=FINE_ACCURACY_M).contains(&metres)) {
            return Vec::new();
        }
        let Some(cell) = math::cell_at(lat, lng, math::CELL_RESOLUTION) else { return Vec::new() };
        // Exports are not always in time order: a fix from before the last
        // one connects to nothing.
        if self.previous.is_some_and(|(_, ms)| at_ms < ms) {
            self.previous = None;
        }
        let position = (lat, lng);
        let step = step(cell, position, at_ms, self.last_cell, self.previous, self.footprint_ms);
        self.previous = Some((position, at_ms));
        match step {
            Step::Same => {
                self.footprint_ms = at_ms;
                Vec::new()
            }
            Step::Jump => Vec::new(),
            Step::Cells(cells) => {
                self.footprint_ms = at_ms;
                self.last_cell = Some(cell);
                cells
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    #[test]
    fn a_walk_fills_the_cells_between_its_fixes() {
        let mut trail = Trail::default();
        let first = trail.push(35.6812, 139.7671, 0, Some(10.0));
        assert_eq!(first.len(), 1);
        // ~1 km on, two minutes later: the cells in between too.
        let next = trail.push(35.6900, 139.7671, 2 * MINUTE, Some(10.0));
        assert!(next.len() > 1, "{next:?}");
        assert_eq!(next.last(), math::cell_at(35.6900, 139.7671, math::CELL_RESOLUTION).as_ref());
        assert!(trail.push(35.6900, 139.7671, 3 * MINUTE, Some(10.0)).is_empty(), "the same cell");
    }

    #[test]
    fn coarse_fixes_and_jumps_leave_nothing() {
        let mut trail = Trail::default();
        assert!(trail.push(35.6812, 139.7671, 0, Some(2_000.0)).is_empty());
        assert_eq!(trail.push(35.6812, 139.7671, MINUTE, None).len(), 1, "no accuracy: derived, good enough");
        // Sapporo a minute later.
        assert!(trail.push(43.0618, 141.3545, 2 * MINUTE, Some(5.0)).is_empty());
        // After the jump, the next fix starts over: no line of cells back to Tokyo.
        assert_eq!(trail.push(43.0620, 141.3545, 3 * MINUTE, Some(5.0)).len(), 1);
    }

    #[test]
    fn a_fix_from_before_the_last_connects_to_nothing() {
        let mut trail = Trail::default();
        trail.push(35.6812, 139.7671, 10 * MINUTE, Some(10.0));
        // Far away and "earlier": not a jump, not bridged.
        assert_eq!(trail.push(34.7025, 135.4959, 9 * MINUTE, Some(10.0)).len(), 1);
    }
}

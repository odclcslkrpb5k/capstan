//! Turning pictures, as phones store them lying on their side.

use crate::PIXEL;

/// How a picture is turned to be upright.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Turn {
    /// Quarters clockwise. Only the last two bits count.
    pub quarters: u8,
    /// Whether left and right change places before that.
    pub is_mirrored: bool,
}

impl Turn {
    /// Whether width and height change places.
    #[must_use]
    pub fn is_sideways(self) -> bool {
        self.quarters & 1 == 1
    }

    /// Turns the pixels of `from`, which is as large as `size`. What `to` has no room for is left out.
    pub fn turn(self, from: &[u8], (width, height): (usize, usize), to: &mut [u8]) {
        let (wide, high) = if self.is_sideways() { (height, width) } else { (width, height) };
        let (pixels, _) = from.as_chunks::<PIXEL>();
        let (places, _) = to.as_chunks_mut::<PIXEL>();
        let (right, bottom) = (width.saturating_sub(1), height.saturating_sub(1));
        let all = (0..high).flat_map(|y| (0..wide).map(move |x| (x, y)));
        for ((x, y), place) in all.zip(places) {
            let (column, line) = match self.quarters & 3 {
                0 => (x, y),
                1 => (y, bottom.saturating_sub(x)),
                2 => (right.saturating_sub(x), bottom.saturating_sub(y)),
                _ => (right.saturating_sub(y), x),
            };
            let column = if self.is_mirrored { right.saturating_sub(column) } else { column };
            let at = line.saturating_mul(width).saturating_add(column);
            *place = pixels.get(at).copied().unwrap_or_default();
        }
    }
}

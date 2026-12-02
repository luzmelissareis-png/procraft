//! The colours painted with lately, newest first, the same in every app: the app keeps them (they
//! outlast an artwork) and hands them to each canvas, whose paint strokes add their colour as they
//! end. Colours are 0xRRGGBB.

use std::sync::{Arc, Mutex};

/// How many colours the history keeps.
pub const HISTORY_SIZE: usize = 10;

#[derive(Default, uniffi::Object)]
pub struct ColourHistory {
    colours: Mutex<Vec<u32>>,
}

#[uniffi::export]
impl ColourHistory {
    #[uniffi::constructor]
    pub fn new() -> Arc<ColourHistory> {
        Arc::new(ColourHistory::default())
    }

    /// Newest first.
    pub fn colours(&self) -> Vec<u32> {
        self.kept().clone()
    }

    pub fn clear(&self) {
        self.kept().clear();
    }

    /// Puts back the colours an earlier run kept (newest first, as [`ColourHistory::colours`] gave
    /// them), into a history with none yet: one that has painted already is left as it is. Each
    /// colour counts once, and only the newest [`HISTORY_SIZE`] stay.
    pub fn restore(&self, colours: Vec<u32>) {
        let mut kept = self.kept();
        if !kept.is_empty() {
            return;
        }
        for c in colours {
            let c = c & 0xFF_FFFF;
            if kept.len() < HISTORY_SIZE && !kept.contains(&c) {
                kept.push(c);
            }
        }
    }

    /// The last colour painted with other than `current`, to go back to.
    pub fn previous(&self, current: u32) -> Option<u32> {
        let current = current & 0xFF_FFFF;
        self.kept().iter().copied().find(|&c| c != current)
    }
}

impl ColourHistory {
    fn kept(&self) -> std::sync::MutexGuard<'_, Vec<u32>> {
        self.colours.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A stroke was painted in `rgb`: it goes to the front.
    pub(crate) fn painted(&self, rgb: u32) {
        let rgb = rgb & 0xFF_FFFF;
        let mut kept = self.kept();
        kept.retain(|&c| c != rgb);
        kept.insert(0, rgb);
        kept.truncate(HISTORY_SIZE);
    }
}

/// An sRGB colour (0..1) as 0xRRGGBB.
pub(crate) fn hex([r, g, b]: [f32; 3]) -> u32 {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CanvasSession, PenSample, ToolKind};

    #[test]
    fn paint_strokes_add_their_colour_newest_first() {
        let h = ColourHistory::new();
        for c in 0..12 {
            h.painted(c);
        }
        h.painted(5);
        assert_eq!(h.colours().len(), HISTORY_SIZE);
        assert_eq!(h.colours().first(), Some(&5));
        assert_eq!(h.colours().get(1), Some(&11));
        assert_eq!(h.previous(5), Some(11));
        h.clear();
        assert_eq!(h.previous(5), None);

        // a canvas given it adds a paint stroke's colour as the stroke ends; erasing adds none
        let s = CanvasSession::new(64, 64);
        s.use_colour_history(h.clone());
        let at =
            |ms| vec![PenSample { x: 1.0, y: 1.0, pressure: 1.0, tilt: 0.0, orientation: 0.0, time_ms: ms, roll: 0.0 }];
        s.set_color(1.0, 0.0, 0.0);
        s.stroke_end(at(0.0));
        assert_eq!(h.colours(), vec![0xFF0000]);
        s.set_tool(ToolKind::Erase);
        s.set_color(0.0, 0.0, 1.0);
        s.stroke_end(at(10.0));
        assert_eq!(h.colours(), vec![0xFF0000]);
    }

    #[test]
    fn a_history_kept_from_an_earlier_run_is_put_back_newest_first() {
        let h = ColourHistory::new();
        // each colour once (the top byte is no part of a colour: 0x01000001 is 1), newest first
        h.restore(vec![3, 2, 2, 0x0100_0001, 1, 0]);
        assert_eq!(h.colours(), vec![3, 2, 1, 0]);
        // paint strokes go in front of them
        h.painted(9);
        assert_eq!(h.colours(), vec![9, 3, 2, 1, 0]);
        // a history that has painted already is left as it is
        h.restore(vec![7, 8]);
        assert_eq!(h.colours(), vec![9, 3, 2, 1, 0]);

        // only the newest few stay
        let h = ColourHistory::new();
        h.restore((0..30u32).rev().collect());
        assert_eq!(h.colours().len(), HISTORY_SIZE);
        assert_eq!(h.colours().first(), Some(&29));
        assert_eq!(h.colours().last(), Some(&20));

        // one cleared (the app's Clear) takes a kept history again, and an empty one changes nothing
        h.clear();
        h.restore(Vec::new());
        assert!(h.colours().is_empty());
        h.restore(vec![5]);
        assert_eq!(h.colours(), vec![5]);
    }
}

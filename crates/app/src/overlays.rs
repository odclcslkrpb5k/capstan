//! Subtitles that are pictures: made ready for the window, turned with the film, and put where they belong on it.

use std::sync::Arc;

use capstan_talk::{Drawing, Quarters};
use capstan_time::Offset;
use paranoid_ui::{Image, Rect, Size};

/// What is seen of them from one time until another.
#[derive(Debug, Clone, Default)]
pub(crate) struct Span {
    pub(crate) from: Offset,
    pub(crate) until: Offset,
    /// The frame that places are counted in.
    frame: Size,
    /// None where nothing is seen. They stay the same while they are shown: the toolkit makes them ready once.
    parts: Vec<(Arc<Image>, Rect)>,
}

/// One of them, where it is in a frame of the size `of` that lies over the picture of the film.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Overlay {
    pub(crate) image: Arc<Image>,
    pub(crate) place: Rect,
    pub(crate) of: Size,
}

impl Span {
    /// It takes some ms if the drawing is as large as a screen, and so is not done where the window is served.
    pub(crate) fn new(from: Offset, until: Offset, drawing: Option<&Drawing>) -> Self {
        let Some(own) = drawing else { return Self { from, until, ..Self::default() } };
        let parts = own.parts.iter().filter_map(|part| {
            let colour =
                |dot: &u8| part.colours.get(usize::from(*dot)).copied().unwrap_or_default();
            let size = Size::new(part.size.0.into(), part.size.1.into());
            let image = Image::new(size, part.dots.iter().map(colour).collect())?;
            let place = Rect::new(part.at.0.into(), part.at.1.into(), size.w(), size.h());
            Some((Arc::new(image), place))
        });
        let frame = Size::new(own.frame.0.into(), own.frame.1.into());
        Self { from, until, frame, parts: parts.collect() }
    }

    pub(crate) fn has(&self, at: Offset) -> bool {
        self.from <= at && at < self.until
    }

    /// The same, a quarter of a turn further clockwise for each.
    pub(crate) fn turned(mut self, by: Quarters) -> Self {
        for _ in 0..by.number() {
            let below = |place: Rect| self.frame.h().saturating_sub(place.bottom());
            let turned = self.parts.iter().filter_map(|(image, place)| {
                Some((
                    Arc::new(quarter(image)?),
                    Rect::new(below(*place), place.x(), place.h(), place.w()),
                ))
            });
            self.parts = turned.collect();
            self.frame = Size::new(self.frame.h(), self.frame.w());
        }
        self
    }

    /// Where they go on a film that is seen in this size, or in this shape.
    pub(crate) fn overlays(&self, film: Size) -> Vec<Overlay> {
        let (left, above, of) = covered(self.frame, film);
        let overlay = |(image, place): &(Arc<Image>, Rect)| Overlay {
            image: Arc::clone(image),
            place: place.moved(left.saturating_neg(), above.saturating_neg()),
            of,
        };
        self.parts.iter().map(overlay).collect()
    }
}

/// A picture turned by a quarter clockwise: each row from the left is a column from below.
fn quarter(own: &Image) -> Option<Image> {
    let wide = usize::try_from(own.size().w()).ok().filter(|own| *own > 0)?;
    let rows: Vec<_> = own.pixels().chunks_exact(wide).collect();
    let column = |x: usize| rows.iter().rev().filter_map(move |row| row.get(x).copied());
    let pixels = (0..wide).flat_map(column).collect();
    Image::new(Size::new(own.size().h(), own.size().w()), pixels)
}

/// Which part of the frame that subtitles are placed in lies over the film's picture: how far from the left and from above it begins, and how large it is.
///
/// A disc of high definition has a frame of 16 by 9 with the film in the middle of it, and black above and below, or beside. That black is cut off in most
/// copies, and the subtitles are not made anew. So what has square dots and another shape than the film is not squeezed into it, but goes beyond it on two
/// sides. The dots of a DVD are not square, and nothing says of what shape they are: its frame is as large as the film.
fn covered(frame: Size, film: Size) -> (i32, i32, Size) {
    let [w, h, wide, high] = [frame.w(), frame.h(), film.w(), film.h()].map(i64::from);
    let whole = (0, 0, frame);
    let is_square =
        w.saturating_mul(9) == h.saturating_mul(16) || w.saturating_mul(16) == h.saturating_mul(9);
    if !is_square || wide <= 0 || high <= 0 {
        return whole;
    }
    // As wide as the frame, or as high, whichever leaves nothing of the film without any.
    let height = w.saturating_mul(high).checked_div(wide).unwrap_or(h);
    let width = h.saturating_mul(wide).checked_div(high).unwrap_or(w);
    let part = |own: i64, most: i32| i32::try_from(own).unwrap_or(most).clamp(1, most.max(1));
    let (height, width) = (part(height, frame.h()), part(width, frame.w()));
    let half = |all: i32, part: i32| all.saturating_sub(part) / 2;
    if height < frame.h() {
        (0, half(frame.h(), height), Size::new(frame.w(), height))
    } else {
        (half(frame.w(), width), 0, Size::new(width, frame.h()))
    }
}

#[cfg(test)]
mod tests {
    use capstan_talk::Part;

    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 128];
    const CLEAR: [u8; 4] = [0; 4];

    fn at(own: u64) -> Offset {
        Offset::from_nanos(own)
    }

    /// Three dots beside each other, over three others: red, blue, clear; blue, blue, red.
    fn span(place: (u16, u16), frame: (u16, u16)) -> Span {
        let (colours, dots) = (vec![CLEAR, RED, BLUE], vec![1, 2, 0, 2, 2, 1]);
        let part = Part { at: place, size: (3, 2), is_forced: false, colours, dots };
        let own = Drawing { frame, parts: vec![part] };
        Span::new(at(5), at(9), Some(&own))
    }

    #[test]
    fn a_drawing_is_seen_from_its_beginning_until_its_end() {
        let own = span((10, 20), (160, 90));
        assert_eq!([4, 5, 8, 9].map(|time| own.has(at(time))), [false, true, true, false]);
        let all = own.overlays(Size::new(320, 180));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].image.pixels(), [RED, BLUE, CLEAR, BLUE, BLUE, RED]);
        assert_eq!((all[0].place, all[0].of), (Rect::new(10, 20, 3, 2), Size::new(160, 90)));
        assert_eq!(Span::new(at(5), at(9), None).overlays(Size::new(320, 180)), []);
    }

    #[test]
    fn it_is_turned_with_the_film() {
        let turned = |number| span((10, 20), (160, 90)).turned(Quarters::new(number).unwrap());
        let one = turned(1).overlays(Size::new(90, 160));
        assert_eq!(one[0].image.size(), Size::new(2, 3));
        assert_eq!(one[0].image.pixels(), [BLUE, RED, BLUE, BLUE, RED, CLEAR]);
        // It was 68 from below, which is left now.
        assert_eq!((one[0].place, one[0].of), (Rect::new(68, 10, 2, 3), Size::new(90, 160)));
        let two = turned(2).overlays(Size::new(160, 90));
        assert_eq!(two[0].image.pixels(), [RED, BLUE, BLUE, CLEAR, BLUE, RED]);
        assert_eq!(two[0].place, Rect::new(147, 68, 3, 2));
        let three = turned(3).overlays(Size::new(90, 160));
        assert_eq!(three[0].image.pixels(), [CLEAR, RED, BLUE, BLUE, RED, BLUE]);
        assert_eq!(three[0].place, Rect::new(20, 147, 2, 3));
    }

    #[test]
    fn what_was_cut_off_a_film_is_not_cut_off_its_subtitles_frame() {
        let place = |frame, film| {
            let own = span((10, 20), frame).overlays(film);
            (own[0].place, own[0].of)
        };
        let whole = (Rect::new(10, 20, 3, 2), Size::new(1920, 1080));
        assert_eq!(place((1920, 1080), Size::new(1280, 720)), whole);
        // Below what is left of the film's 140 rows above it, and so in the black: cut above and below.
        let wide = (Rect::new(10, -120, 3, 2), Size::new(1920, 800));
        assert_eq!(place((1920, 1080), Size::new(1920, 800)), wide);
        assert_eq!(place((1920, 1080), Size::new(960, 400)), wide);
        // Cut on the left and on the right.
        let narrow = (Rect::new(-230, 20, 3, 2), Size::new(1440, 1080));
        assert_eq!(place((1920, 1080), Size::new(1440, 1080)), narrow);
        // A DVD's, whose film may be of either shape.
        for film in [Size::new(1024, 576), Size::new(768, 576)] {
            assert_eq!(place((720, 576), film), (Rect::new(10, 20, 3, 2), Size::new(720, 576)));
        }
    }
}

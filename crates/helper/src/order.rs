//! In which order pictures are seen, where a film tells no times but only what is stored after what, as AVI does: a picture that others before
//! it are made of too is stored ahead of those. Only the codec knows which these are, by the first bits of each.
//!
//! Films are looked at from where decoding can begin, and no farther than is asked.

use std::collections::VecDeque;

use crate::codec::Run;

/// How far a picture is seen from where it is stored, at the most: H.264 allows 16, and MPEG-4 two or three are used of. In a film that says
/// more, pictures stay where they are.
const FAR: usize = 32;

/// So many groups are remembered. A drag goes to and fro between neighbours.
const GROUPS: usize = 4;

/// Samples in a row whose heads were read.
struct Group {
    first: usize,
    run: Run,
}

/// What is known of a film. Numbers are those of its samples as they are stored, and places are what those would be as they are seen.
#[derive(Default)]
pub(crate) struct Order(VecDeque<Group>);

impl Order {
    /// The group that begins with a sample. `make` gives a decoder for it.
    fn group(&mut self, first: usize, make: impl FnOnce() -> Option<Run>) -> Option<&mut Group> {
        let there = self.0.iter().position(|own| own.first == first);
        let own = match there.and_then(|at| self.0.remove(at)) {
            Some(own) => own,
            None => Group { first, run: make()? },
        };
        // The one used last is at the back.
        self.0.push_back(own);
        if self.0.len() > GROUPS {
            self.0.pop_front();
        }
        self.0.back_mut()
    }

    /// Where a sample is seen. `next` reads one, and has none where the film ends.
    pub(crate) fn place(
        &mut self,
        (first, number): (usize, usize),
        make: impl FnOnce() -> Option<Run>,
        next: impl Fn(usize) -> Option<Vec<u8>>,
    ) -> usize {
        let Some(own) = self.group(first, make) else { return number };
        let at = number.saturating_sub(first);
        loop {
            if let Some(place) = own.run.place(at) {
                return first.saturating_add(place);
            }
            if own.run.len() > at.saturating_add(FAR) {
                return number;
            }
            // The last that others are made of is seen last.
            if !own.read(&next) {
                return first.saturating_add(own.run.len().saturating_sub(1)).max(number);
            }
        }
    }

    /// The sample that is seen at a place.
    pub(crate) fn number(
        &mut self,
        (first, place): (usize, usize),
        make: impl FnOnce() -> Option<Run>,
        next: impl Fn(usize) -> Option<Vec<u8>>,
    ) -> usize {
        let Some(own) = self.group(first, make) else { return place };
        let wanted = place.saturating_sub(first);
        // Which it is may only be told by many that are stored after it.
        let mut found = own.find(Some(wanted), wanted);
        while found.is_none() && own.run.len() <= wanted.saturating_add(FAR) {
            let is_more = own.read(&next);
            found = own.find(Some(wanted), wanted);
            if !is_more {
                break;
            }
        }
        // Where the film ends, some decoders do not tell where its last ones are.
        let found = found.or_else(|| own.find(None, wanted));
        first.saturating_add(found.unwrap_or(wanted))
    }
}

impl Group {
    /// The last one that is told to be seen at a place, or that has none, not far from another.
    fn find(&self, place: Option<usize>, near: usize) -> Option<usize> {
        let from = near.saturating_sub(FAR);
        (from..self.run.len()).rev().find(|at| self.run.place(*at) == place)
    }

    /// Reads the head of one more.
    fn read(&mut self, next: &impl Fn(usize) -> Option<Vec<u8>>) -> bool {
        let Some(bytes) = next(self.first.saturating_add(self.run.len())) else {
            self.run.end();
            return false;
        };
        let before = self.run.len();
        self.run.push(&bytes);
        self.run.len() > before
    }
}

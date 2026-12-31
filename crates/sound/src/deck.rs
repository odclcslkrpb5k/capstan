//! The films that a voice reads: the one that is heard, the one to come, and for a moment the one before. What is read of them goes into the
//! store without a seam.

use capstan_keeper::Why;
use capstan_talk::{BLOCK, CHANNELS, Track};

use crate::store::Store;
use crate::{End, Open, Source, Want, sample_after};

struct Part<S> {
    source: S,
    track: Track,
}

/// What comes after the film.
enum After<S> {
    /// Silence, as far as is known.
    Nothing,
    /// It is not opened yet.
    Offered(Open<S>),
    Ready(Part<S>),
}

/// The film that is heard, and those beside it.
pub(crate) struct Deck<S> {
    /// Its number, as in [`crate::Run`].
    film: u64,
    now: Part<S>,
    /// The first sample after it, where it is known what follows.
    end: Option<u64>,
    after: After<S>,
    /// The one before, with its end, until it is known that nobody wants to go back into it.
    before: Option<(Part<S>, u64)>,
}

impl<S: Source> Deck<S> {
    /// With one film.
    pub(crate) fn new(mut source: S) -> Result<Self, Why> {
        let track = source.track()?;
        let now = Part { source, track };
        Ok(Self { film: 0, now, end: None, after: After::Nothing, before: None })
    }

    pub(crate) fn track(&self) -> Track {
        self.now.track
    }

    /// Goes back into the film before, if that is the one that is wanted.
    pub(crate) fn turn_to(&mut self, film: u64) {
        if film < self.film
            && let Some((before, end)) = self.before.take()
        {
            let after = std::mem::replace(&mut self.now, before);
            self.film = self.film.saturating_sub(1);
            (self.after, self.end) = (After::Ready(after), Some(end));
        }
    }

    /// Takes what is offered for this film, and lets go of the one before once that is not wanted any more.
    fn look(&mut self, want: &Want<S>) {
        let mut slot = want.open();
        if slot.run.is_some_and(|own| own.film == self.film) {
            self.before = None;
        }
        let offer = slot.offer.take_if(|own| own.film == self.film);
        drop(slot);
        if let Some(own) = offer {
            self.end = Some(sample_after(own.end, self.now.track.rate));
            self.after = After::Offered(own.open);
        }
    }

    /// Whether the next film is there, and its sound can go on where this one's ends. It may take as long as a block that does not come, and by now
    /// all of this film is in the store.
    fn is_ready(&mut self) -> bool {
        self.after = match std::mem::replace(&mut self.after, After::Nothing) {
            After::Offered(open) => {
                let part = open().ok().and_then(|mut source| {
                    let track = source.track().ok()?;
                    let is_like = track.rate == self.now.track.rate;
                    let is_alone = track.is_alone && self.now.track.is_alone;
                    (is_like && is_alone).then_some(Part { source, track })
                });
                part.map_or(After::Nothing, After::Ready)
            }
            // It is there already if somebody went back into this film.
            own @ (After::Nothing | After::Ready(_)) => own,
        };
        matches!(self.after, After::Ready(_))
    }
}

/// What goes into a store: a film from some place on, and then the next.
pub(crate) struct Reel<'d, S> {
    deck: &'d mut Deck<S>,
    want: &'d Want<S>,
    store: &'d Store,
    /// The next sample, of the film that is read.
    next: u64,
    /// That is the one after the film that is heard.
    is_joined: bool,
}

impl<'d, S: Source> Reel<'d, S> {
    pub(crate) fn new(
        deck: &'d mut Deck<S>,
        want: &'d Want<S>,
        store: &'d Store,
        next: u64,
    ) -> Self {
        Self { deck, want, store, next, is_joined: false }
    }

    /// Puts the next block into the store.
    pub(crate) fn fill(&mut self) -> Result<(), End> {
        self.deck.look(self.want);
        let long = u64::try_from(BLOCK).unwrap_or(u64::MAX);
        let block = match &mut self.deck.after {
            // If there is no more of it, that is said once it is the one that is heard.
            After::Ready(own) if self.is_joined => {
                own.source.block(self.next).unwrap_or_else(|_why| vec![0.0; BLOCK * CHANNELS])
            }
            After::Nothing | After::Offered(_) | After::Ready(_) => {
                self.deck.now.source.block(self.next).map_err(End::Over)?
            }
        };
        let left = self.deck.end.filter(|_| !self.is_joined);
        let left = left.and_then(|own| own.checked_sub(self.next)).filter(|own| *own < long);
        let Some(left) = left else {
            self.store.put(&block);
            self.next = self.next.saturating_add(long);
            return Ok(());
        };
        let count = usize::try_from(left).unwrap_or(BLOCK).saturating_mul(CHANNELS);
        self.store.put(block.get(..count).unwrap_or(&block));
        self.next = self.next.saturating_add(left);
        if self.deck.is_ready() {
            (self.is_joined, self.next) = (true, 0);
            self.want.set(|own| own.joined = Some(self.deck.film.saturating_add(1)));
        } else {
            self.deck.end = None;
        }
        Ok(())
    }

    /// Where the film that is heard gives way to the next, if that is on its way.
    pub(crate) fn joint(&self) -> Option<u64> {
        self.deck.end.filter(|_| self.is_joined)
    }

    /// The next film is heard. Which sound that has.
    pub(crate) fn turn(&mut self) -> Track {
        let deck = &mut *self.deck;
        if let After::Ready(next) = std::mem::replace(&mut deck.after, After::Nothing)
            && let Some(end) = deck.end.take()
        {
            deck.before = Some((std::mem::replace(&mut deck.now, next), end));
            deck.film = deck.film.saturating_add(1);
        }
        self.is_joined = false;
        deck.track()
    }

    pub(crate) fn is_partial(&self) -> bool {
        self.deck.now.source.is_partial()
    }
}

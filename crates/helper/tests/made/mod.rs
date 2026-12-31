//! Shorten films, made here: nothing at hand writes any. `FFmpeg` 7.1 reads them as they are meant (2026-12-31).

/// Bits, the highest of each byte first.
#[derive(Default)]
struct Bits {
    own: Vec<u8>,
    count: usize,
}

impl Bits {
    fn bit(&mut self, is_set: bool) {
        if self.count.is_multiple_of(8) {
            self.own.push(0);
        }
        let last = self.own.last_mut().unwrap();
        *last |= u8::from(is_set) << (7 - self.count % 8);
        self.count += 1;
    }

    /// A number: as many zeros as its higher bits say, a one, and the lower bits.
    fn number(&mut self, own: u32, low: u32) {
        for _ in 0..own >> low {
            self.bit(false);
        }
        self.bit(true);
        for at in (0..low).rev() {
            self.bit(own >> at & 1 == 1);
        }
    }

    /// One of the head: first how many lower bits it has.
    fn told(&mut self, own: u32) {
        let low = own.bit_width();
        self.number(low, 2);
        self.number(own, low);
    }
}

/// Samples a second.
pub(crate) const RATE: u32 = 48_000;

/// Samples of a block, of each channel.
pub(crate) const LONG: u32 = 256;

/// The sample at a place in a tone of 480 Hz, which goes up and down in straight lines, a quarter as loud as can be.
pub(crate) fn tone(at: u32) -> i16 {
    let up = (at % 100).min(100 - at % 100);
    i16::try_from(up * 327).unwrap() - 8175
}

/// A film of so many blocks of both channels. The left one has the tone in some of them; all else is silent.
pub(crate) fn shorten(blocks: u32, is_loud: impl Fn(u32) -> bool) -> Vec<u8> {
    /// How many lower bits of the tone's samples are stored as they are.
    const LOW: u32 = 11;
    let mut bits = Bits::default();
    // Samples of 16 bits with the lowest byte first; two channels; and so on: no numbers for guessing, no means, nothing passed over.
    for own in [5, 2, LONG, 0, 0, 0] {
        bits.told(own);
    }
    // The head of the WAV file that it was made of.
    let bytes = blocks * LONG * 4;
    let mut head = b"RIFF".to_vec();
    head.extend((bytes + 36).to_le_bytes());
    head.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    head.extend(RATE.to_le_bytes());
    head.extend((RATE * 4).to_le_bytes());
    head.extend(b"\x04\0\x10\0data");
    head.extend(bytes.to_le_bytes());
    bits.number(9, 2);
    bits.number(u32::try_from(head.len()).unwrap(), 5);
    for own in head {
        bits.number(own.into(), 8);
    }
    for block in 0..blocks {
        if is_loud(block) {
            // Samples as they are; the least of the lower bits is the sign.
            bits.number(0, 2);
            bits.number(LOW, 3);
            for at in 0..LONG {
                let own = i32::from(tone(block * LONG + at));
                bits.number((own << 1 ^ own >> 31).cast_unsigned(), LOW + 1);
            }
        } else {
            bits.number(8, 2);
        }
        bits.number(8, 2);
    }
    bits.number(4, 2);
    let mut film = b"ajkg\x02".to_vec();
    // (Its size is one of whole words.)
    bits.own.resize(bits.own.len().next_multiple_of(4) + 4, 0);
    film.extend(bits.own);
    film
}

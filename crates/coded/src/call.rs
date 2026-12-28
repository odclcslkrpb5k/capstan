//! What the helper and the one that has the driver say to each other. Anything else than this ends the latter, and so does any error of the
//! driver: the helper sees the socket close, and decodes by itself from there on.

use crate::{MOST_ACROSS, MOST_BYTES, Malformed, NUMBER, Pass, Reader, Writer};

/// Bytes of a [`crate::Job`] at the most.
const MOST_JOB: i32 = 64 << 20;

/// The first word: how large the pictures are, in macroblocks. For others there is another process.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Start {
    pub across: u16,
    pub down: u16,
}

/// To decode a picture. Its job lies at the beginning of the memory for that, and its coded blocks right after.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Call {
    pub number: u32,
    /// Bytes of the job, and of the blocks.
    pub job: u32,
    pub coded: u32,
    /// Whether the picture is to be handed over too, and not only to be there for others that are made of it: that takes longer than to
    /// make it.
    pub is_wanted: bool,
}

/// The picture with this number is made, and if it was wanted it lies in the memory for pictures: brightness, and then both colours in turn, with nothing between lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Made {
    pub number: u32,
}

/// Writing and reading, for something with so many numbers.
macro_rules! said {
    ($name:ident, $count:literal) => {
        impl $name {
            pub const LENGTH: usize = $count * NUMBER;

            /// # Errors
            /// Where a number is out of bounds.
            pub fn write(mut self) -> Result<Vec<u8>, Malformed> {
                let mut to = Writer(Vec::new());
                self.pass(&mut to)?;
                Ok(to.0)
            }

            /// # Errors
            /// Where a number is out of bounds.
            pub fn read(bytes: &[u8; Self::LENGTH]) -> Result<Self, Malformed> {
                let mut own = Self::default();
                own.pass(&mut Reader(bytes))?;
                Ok(own)
            }
        }
    };
}

said!(Start, 2);
said!(Call, 4);
said!(Made, 1);

impl Start {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.across, 1..=MOST_ACROSS.into())?;
        to.within(&mut self.down, 1..=MOST_ACROSS.into())
    }
}

impl Call {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.number, 0..=i32::MAX)?;
        to.within(&mut self.job, 1..=MOST_JOB)?;
        to.within(&mut self.coded, 1..=i32::try_from(MOST_BYTES).unwrap_or(i32::MAX))?;
        to.flag(&mut self.is_wanted)
    }
}

impl Made {
    fn pass(&mut self, to: &mut impl Pass) -> Result<(), Malformed> {
        to.within(&mut self.number, 0..=i32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_comes_as_it_was_and_within_bounds() {
        let start = Start { across: 120, down: 68 };
        let bytes: [u8; Start::LENGTH] = start.write().unwrap().try_into().unwrap();
        assert_eq!(Start::read(&bytes), Ok(start));
        assert_eq!(Start::read(&[0; Start::LENGTH]), Err(Malformed));
        assert_eq!(Start { across: MOST_ACROSS + 1, down: 1 }.write(), Err(Malformed));
        let call = Call { number: 7, job: 1000, coded: MOST_BYTES, is_wanted: true };
        let bytes: [u8; Call::LENGTH] = call.write().unwrap().try_into().unwrap();
        assert_eq!(Call::read(&bytes), Ok(call));
        assert_eq!(Call::read(&[0xFF; Call::LENGTH]), Err(Malformed));
        assert_eq!(Call { coded: MOST_BYTES + 1, ..call }.write(), Err(Malformed));
        let bytes: [u8; Made::LENGTH] = Made { number: 7 }.write().unwrap().try_into().unwrap();
        assert_eq!(Made::read(&bytes), Ok(Made { number: 7 }));
    }
}

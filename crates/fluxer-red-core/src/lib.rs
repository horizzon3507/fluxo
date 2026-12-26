//! A safe API over fluxer-red's Blood core. The Blood side is `blood/core/exports.blood`.

mod ffi;
mod gateway;
mod room;

use std::fmt;

pub use gateway::{
    Channel, Close, Community, CustomStatus, Directory, Focus, Gateway, MemberRow, Members, Notice,
    Own, Person, Relationship, Rules, ServerEmoji, Step, Volume,
};
pub use room::{
    Block, BlockKind, Embed, EmbedField, EmbedMedia, File, Message, Page, Reaction, Reply, Room,
    Run, RunKind, Sticker,
};

/// The fields shared by all gateway frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub op: u64,
    pub seq: Option<u64>,
    pub event: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    NotUtf8,
    BadEnvelope,
    /// The core has no space for another gateway or room.
    Full,
    /// The Blood code stopped on a runtime check. This is a bug in the core.
    Trap {
        code: i32,
        message: String,
    },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 => f.write_str("the frame isn't UTF-8"),
            Self::BadEnvelope => f.write_str("the frame isn't a JSON object with an opcode"),
            Self::Full => f.write_str("the core has no space left"),
            Self::Trap { code, message } => {
                write!(f, "the Blood core stopped (code {code}): {message}")
            }
        }
    }
}

impl std::error::Error for CoreError {}

/// Reads the envelope of one gateway frame.
pub fn read_envelope(frame: &[u8]) -> Result<Envelope, CoreError> {
    // Longer than any event name today; a longer one takes a second call.
    let mut name = vec![0; 64];
    loop {
        let mut numbers = [0; 3];
        let len = match ffi::read_envelope(frame, &mut numbers, &mut name)? {
            -1 => return Err(CoreError::NotUtf8),
            len => usize::try_from(len).map_err(|_| CoreError::BadEnvelope)?,
        };
        if len > name.len() {
            name.resize(len, 0);
            continue;
        }
        name.truncate(len);
        let event = String::from_utf8(name).map_err(|_| CoreError::NotUtf8)?;
        let [op, has_seq, seq] = numbers;
        return Ok(Envelope {
            op,
            seq: (has_seq == 1).then_some(seq),
            event: (!event.is_empty()).then_some(event),
        });
    }
}

/// Calls again with a bigger buffer if the text doesn't fit in the first.
fn whole(
    size: usize,
    mut write: impl FnMut(&mut [u8]) -> Result<i64, CoreError>,
) -> Result<String, CoreError> {
    let mut out = vec![0; size];
    loop {
        let len = usize::try_from(write(&mut out)?).map_err(|_| CoreError::NotUtf8)?;
        if len <= out.len() {
            out.truncate(len);
            return String::from_utf8(out).map_err(|_| CoreError::NotUtf8);
        }
        out.resize(len, 0);
    }
}

#[cfg(test)]
mod tests;

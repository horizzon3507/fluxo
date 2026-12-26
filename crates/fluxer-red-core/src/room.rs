//! The messages of one channel. `blood/core/room.blood` has the rules; this owns its handle.

use serde::Deserialize;

use crate::{CoreError, Person, ffi, whole};

/// The messages of one channel. It does no I/O.
#[derive(Debug)]
pub struct Room(ffi::RoomHandle);

/// What a room has now, oldest message first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct Page {
    pub messages: Vec<Message>,
    /// The server has older messages.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Message {
    pub id: String,
    /// Empty unless the server echoed what the sender put on the request.
    #[serde(default)]
    pub nonce: String,
    pub kind: u64,
    pub author: Person,
    /// When it was sent, as ISO 8601.
    pub time: String,
    pub edited: bool,
    #[serde(default)]
    pub pinned: bool,
    pub blocks: Vec<Block>,
    /// What its author wrote, to edit.
    pub source: String,
    /// The message it answers, if it answers one.
    pub reply: Option<Reply>,
    pub files: Vec<File>,
    /// The people it names. System messages are about the first.
    pub people: Vec<Person>,
    pub reactions: Vec<Reaction>,
    #[serde(default)]
    pub embeds: Vec<Embed>,
    #[serde(default)]
    pub stickers: Vec<Sticker>,
}

/// A card attached to a message, as a link preview or a bot message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct Embed {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub url: String,
    /// `0xRRGGBB`, or 0 for none.
    #[serde(default)]
    pub color: u64,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_url: String,
    #[serde(default)]
    pub footer: String,
    /// ISO 8601, or empty.
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub image: Option<EmbedMedia>,
    #[serde(default)]
    pub thumbnail: Option<EmbedMedia>,
    #[serde(default)]
    pub fields: Vec<EmbedField>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct EmbedMedia {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub width: u64,
    #[serde(default)]
    pub height: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct EmbedField {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub inline: bool,
}

/// A sticker sent with a message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct Sticker {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// 1 = PNG, 2 = APNG, 3 = Lottie, 4 = GIF.
    #[serde(default)]
    pub format: u64,
}

/// An emoji people put on a message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct Reaction {
    /// The emoji itself, or the name of a custom one.
    pub name: String,
    /// Of a custom emoji, or empty.
    pub id: String,
    pub count: u64,
    /// The account is one of them.
    pub mine: bool,
}

/// Something attached to a message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct File {
    pub id: String,
    pub name: String,
    /// The media type, as `image/png`, or empty.
    pub kind: String,
    /// In bytes.
    pub size: u64,
    /// Where it is, or empty when it expired. It is signed, so it has to be used as it is.
    pub url: String,
    /// In pixels, or 0 for what isn't an image or a video.
    pub width: u64,
    pub height: u64,
    /// Hidden until the person asks for it.
    pub covered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Reply {
    /// Empty when the message is gone.
    pub id: String,
    pub author: Person,
    pub text: String,
}

/// Part of a message that takes whole lines.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Block {
    pub kind: BlockKind,
    /// How big a heading is, from 1 to 3, or how deep an item is, from 0.
    pub level: u64,
    /// The number of an item in a numbered list, or empty.
    pub marker: String,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockKind {
    Text,
    Heading,
    Small,
    Quote,
    Item,
    Code,
}

/// Text that is drawn the same way from end to end.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Run {
    /// Empty for a mention of a person, a role or a channel.
    pub text: String,
    /// Some of the constants below, added together.
    pub style: u64,
    pub kind: RunKind,
    /// The address of a link, or the ID of what the others name.
    pub target: String,
}

impl Run {
    pub const STRONG: u64 = 1;
    pub const EMPHASIS: u64 = 2;
    pub const UNDERLINE: u64 = 4;
    pub const STRIKE: u64 = 8;
    pub const SPOILER: u64 = 16;
    pub const CODE: u64 = 32;

    pub fn is(&self, style: u64) -> bool {
        self.style & style != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    #[serde(rename = "")]
    Plain,
    Link,
    User,
    Role,
    Channel,
    Emoji,
    Everyone,
    Time,
}

impl Room {
    /// `me` is the ID of the account.
    pub fn new(channel: &str, me: &str) -> Result<Self, CoreError> {
        ffi::RoomHandle::new(channel, me).map(Self)
    }

    /// Puts in the newest messages, as the API lists them. `size` is how many were asked for.
    pub fn put_newest(&mut self, page: &str, size: u64) -> Result<(), CoreError> {
        done(self.0.page(page, size, false)?)
    }

    /// Puts in the messages from before the oldest one.
    pub fn put_older(&mut self, page: &str, size: u64) -> Result<(), CoreError> {
        done(self.0.page(page, size, true)?)
    }

    /// Handles a frame of the gateway. Returns whether anything changed.
    pub fn receive(&mut self, frame: &str) -> Result<bool, CoreError> {
        let result = self.0.receive(frame)?;
        done(result.min(0))?;
        Ok(result == 1)
    }

    /// Who the last frame says is writing. The name is empty if the frame doesn't have it.
    pub fn typist(&mut self) -> Result<Option<Person>, CoreError> {
        let typist = whole(256, |out| self.0.typist(out))?;
        if typist.is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&typist).map_err(|_| CoreError::BadEnvelope)
    }

    pub fn read(&mut self) -> Result<Page, CoreError> {
        let page = whole(64 * 1024, |out| self.0.read(out))?;
        serde_json::from_str(&page).map_err(|_| CoreError::BadEnvelope)
    }
}

fn done(result: i64) -> Result<(), CoreError> {
    match result {
        0 => Ok(()),
        -1 => Err(CoreError::NotUtf8),
        _ => Err(CoreError::BadEnvelope),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: u64, content: &str) -> String {
        let content = serde_json::to_string(content).unwrap();
        format!(
            r#"{{"id":"{id}","channel_id":"7","type":0,"author":{{"id":"1","username":"ana"}},
            "content":{content},"timestamp":"2026-08-31T09:14:02.000Z","edited_timestamp":null}}"#
        )
    }

    #[test]
    fn every_kind_of_text_comes_through() {
        let mut room = Room::new("7", "1").unwrap();
        let content = "# t\n-# p\n> q\n- i\na <@1> <@&1> <#1> <:e:1> <t:1735135200:R> @here https://a.b\n```x```";
        room.put_newest(&format!("[{}]", message(1, content)), 50)
            .unwrap();
        let page = room.read().unwrap();
        assert!(!page.more);
        assert_eq!(page.messages[0].source, content);
        let kinds: Vec<_> = page.messages[0].blocks.iter().map(|b| b.kind).collect();
        use BlockKind::*;
        assert_eq!(kinds, [Heading, Small, Quote, Item, Text, Code]);
        assert_eq!(page.messages[0].blocks[4].runs.len(), 14);
        assert!(
            page.messages[0].blocks[4]
                .runs
                .iter()
                .any(|r| r.kind == RunKind::Time && r.text == "R" && r.target == "1735135200")
        );
    }

    #[test]
    fn bad_input_leaves_the_room_as_it_was() {
        let mut room = Room::new("7", "1").unwrap();
        room.put_newest(&format!("[{}]", message(1, "oi 🌱")), 50)
            .unwrap();
        let before = room.read().unwrap();
        assert_eq!(room.put_newest("{}", 50), Err(CoreError::BadEnvelope));
        let bad = r#"{"op":0,"s":1,"t":"MESSAGE_CREATE","d":{"id":"2","channel_id":"7"}}"#;
        assert_eq!(room.receive(bad), Err(CoreError::BadEnvelope));
        assert_eq!(room.read().unwrap(), before);
    }

    #[test]
    fn hostile_text_does_not_hold_the_app() {
        let mut room = Room::new("7", "1").unwrap();
        let start = std::time::Instant::now();
        for piece in [
            "*_", "**a ", "[", "[a](", "<", "`a``", "||__**", "(((", "> ", "```",
        ] {
            let content = piece.repeat(4000 / piece.len());
            room.put_newest(&format!("[{}]", message(1, &content)), 50)
                .unwrap();
            assert_eq!(room.read().unwrap().messages.len(), 1);
            eprintln!("{piece}: {:?}", start.elapsed());
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}

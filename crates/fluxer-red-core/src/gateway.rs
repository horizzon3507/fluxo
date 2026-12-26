//! The gateway protocol. `blood/core/gateway.blood` has the rules; this owns its handle.

use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;

use crate::{CoreError, ffi, whole};

/// Follows one session across connections. It does no I/O.
#[derive(Debug)]
pub struct Gateway(ffi::Handle);

/// What a frame asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Idle,
    /// Start heartbeats this far apart and send the hail.
    Hello(Duration),
    /// Send a heartbeat now.
    Beat,
    /// Open a new connection.
    Reconnect,
    /// The session is gone. Send the hail again on this connection.
    Lost,
    /// A new session started, with this frame as its state.
    Ready,
    /// The old session goes on, with nothing missed.
    Resumed,
    Event,
    /// A community, a channel, a direct message or the account itself changed.
    Directory,
    /// A community came whole again. Its messages may have been missed until now.
    Synced,
    /// The member list changed.
    Members,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Community {
    pub id: String,
    /// Empty when the server never said it, as for one that is down since the start.
    pub name: String,
    /// The icon hash on the media CDN, or empty.
    #[serde(default)]
    pub icon: String,
    /// False while the server can't reach it.
    pub available: bool,
    /// Categories come right before their channels.
    pub channels: Vec<Channel>,
    /// Each known member's display role color (`0xRRGGBB`), by user ID.
    #[serde(default)]
    pub colors: BTreeMap<String, u64>,
    /// Custom emojis belonging to this community.
    #[serde(default)]
    pub emojis: Vec<ServerEmoji>,
}

/// A custom emoji belonging to a community.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct ServerEmoji {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub animated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Channel {
    pub id: String,
    pub kind: u64,
    /// Empty when the server never named it. A direct message is named by its people.
    pub name: String,
    /// The category it is in, or empty.
    pub parent: String,
    /// Where a link channel goes, or empty.
    pub url: String,
    /// The other people in a direct message.
    pub people: Vec<Person>,
    /// The newest message, or empty.
    pub last: String,
    /// The last message the account read, or empty.
    pub seen: String,
    /// Something here is new to the account and not muted.
    pub unread: bool,
    /// How many unread messages are for the account.
    pub mentions: u64,
    /// Whether the account can send messages here.
    #[serde(default)]
    pub can_write: bool,
    /// Whether the account can delete other people's messages here.
    #[serde(default)]
    pub can_delete: bool,
    /// Whether the account can pin or unpin messages here.
    #[serde(default)]
    pub can_pin: bool,
}

/// A new message to tell the account about.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Notice {
    pub id: String,
    pub channel: String,
    pub author: String,
    /// On one line, with what spoilers hide left out.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// The avatar hash on the media CDN, or empty.
    #[serde(default)]
    pub avatar: String,
}

/// A relationship with another person: 1 friend, 2 blocked, 3 incoming request, 4 outgoing request.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Relationship {
    pub id: String,
    pub kind: u64,
    pub user: Person,
}

impl Relationship {
    pub const FRIEND: u64 = 1;
    pub const BLOCKED: u64 = 2;
    pub const INCOMING: u64 = 3;
    pub const OUTGOING: u64 = 4;
}

/// Every place the account can open, in the order to show it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct Directory {
    pub communities: Vec<Community>,
    pub direct: Vec<Channel>,
    #[serde(default)]
    pub relationships: Vec<Relationship>,
}

/// What the app has on the screen. Any of it can be empty, for none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focus {
    pub community: String,
    /// The channel with its member list open.
    pub list: String,
    /// How many hundreds of rows of the list to get. The server gives 10 at most.
    pub pages: u64,
}

/// A heading or a person.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MemberRow {
    /// The person's ID, or for a heading a role's ID, `online` or `offline`.
    pub id: String,
    /// Empty if the server never said it.
    pub name: String,
    /// `online`, `idle`, `dnd` or `offline`. Empty for a heading.
    pub status: String,
    /// How many people a heading has under it.
    pub count: u64,
    /// The person's avatar hash on the media CDN, or empty.
    #[serde(default)]
    pub avatar: String,
    /// The person's per-community avatar hash, or empty.
    #[serde(default)]
    pub guild_avatar: String,
    /// The person's display role color (`0xRRGGBB`), or `0` for none.
    #[serde(default)]
    pub color: u64,
}

/// Who is in a channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Members {
    pub channel: String,
    /// Everyone in the channel, even who the list leaves out.
    pub total: u64,
    pub online: u64,
    /// How many rows the whole list has.
    pub size: u64,
    /// The first rows of the list.
    pub rows: Vec<MemberRow>,
}

/// The account itself. Any text can be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Own {
    pub username: String,
    /// The display name.
    pub name: String,
    /// The avatar hash on the media CDN.
    pub avatar: String,
    pub bio: String,
    pub pronouns: String,
    /// `online`, `idle`, `dnd` or `invisible`.
    pub status: String,
    /// When the status ends and the one that comes after it, as the server writes them, or empty.
    pub status_until: String,
    pub status_after: String,
    pub custom: CustomStatus,
    /// The nickname in each community, or empty where there is none.
    pub nicks: BTreeMap<String, String>,
    /// The communities that don't let the account change its nickname.
    pub fixed: Vec<String>,
    /// How loud each place is, by community, with direct messages under an empty ID.
    pub rules: BTreeMap<String, Rules>,
}

/// The account's notification settings in a community, or for direct messages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Rules {
    pub volume: Volume,
    /// Grows with each change.
    pub version: u64,
    /// By channel or category.
    pub channels: BTreeMap<String, Volume>,
}

/// How loud a community or a channel is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Volume {
    /// 0 for every message, 1 for mentions, 2 for nothing and 3 for the one of the place above.
    pub level: u64,
    /// The level for showing what is unread in lists.
    pub badges: u64,
    pub muted: bool,
    /// When the mute ends, as the server writes it, or empty when it doesn't.
    pub until: String,
    /// How long the mute was chosen for, in milliseconds.
    pub window: i64,
    pub collapsed: bool,
    pub flags: u64,
}

impl Volume {
    pub const INHERIT: u64 = 3;
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            level: Self::INHERIT,
            badges: Self::INHERIT,
            muted: false,
            until: String::new(),
            window: 0,
            collapsed: false,
            flags: 0,
        }
    }
}

/// The line under the name. Any of it can be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
pub struct CustomStatus {
    pub text: String,
    /// The emoji itself, or the name of a custom one.
    pub emoji: String,
    /// Of a custom emoji.
    pub emoji_id: String,
    /// When it ends, as the server writes it.
    pub until: String,
}

/// What to do after a connection closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    Retry,
    /// The token is no good.
    SignedOut,
    /// This version of the app can't talk to the server.
    Outdated,
}

impl Gateway {
    pub fn new() -> Result<Self, CoreError> {
        ffi::Handle::new().map(Self)
    }

    pub fn receive(&mut self, frame: &[u8]) -> Result<Step, CoreError> {
        let mut interval = [0];
        Ok(match self.0.receive(now(), frame, &mut interval)? {
            0 => Step::Idle,
            1 => Step::Hello(Duration::from_millis(interval[0])),
            2 => Step::Beat,
            3 => Step::Reconnect,
            4 => Step::Lost,
            5 => Step::Ready,
            6 => Step::Resumed,
            7 => Step::Event,
            8 => Step::Directory,
            9 => Step::Synced,
            10 => Step::Members,
            -1 => return Err(CoreError::NotUtf8),
            _ => return Err(CoreError::BadEnvelope),
        })
    }

    /// The first message on a connection: Resume if there is a session, or Identify.
    /// It has the token, so it must never reach a log.
    pub fn hail(&mut self, token: &str, os: &str) -> Result<String, CoreError> {
        whole(512, |out| self.0.hail(token, os, out))
    }

    /// The message for when the app goes from `last` to `open`, if there is one to send. `sync` asks
    /// for the community as it is now.
    pub fn subscribe(last: &Focus, open: &Focus, sync: bool) -> Result<Option<String>, CoreError> {
        let message = whole(256, |out| ffi::subscribe(last, open, sync, out))?;
        Ok((!message.is_empty()).then_some(message))
    }

    /// The last member list the server sent.
    pub fn members(&mut self) -> Result<Members, CoreError> {
        let members = whole(16 * 1024, |out| self.0.members(out))?;
        serde_json::from_str(&members).map_err(|_| CoreError::BadEnvelope)
    }

    pub fn directory(&mut self) -> Result<Directory, CoreError> {
        let directory = whole(4096, |out| self.0.directory(now(), out))?;
        serde_json::from_str(&directory).map_err(|_| CoreError::BadEnvelope)
    }

    pub fn own(&mut self) -> Result<Own, CoreError> {
        let own = whole(1024, |out| self.0.own(out))?;
        serde_json::from_str(&own).map_err(|_| CoreError::BadEnvelope)
    }

    /// The message that shows the account's status to others, if it changed since the last one.
    pub fn presence(&mut self) -> Result<Option<String>, CoreError> {
        // It always fits, because a second call has nothing to say.
        let mut out = [0; 256];
        let len = usize::try_from(self.0.presence(&mut out)?).unwrap_or(0);
        let text = out.get(..len).ok_or(CoreError::BadEnvelope)?;
        let text = std::str::from_utf8(text).map_err(|_| CoreError::NotUtf8)?;
        Ok((!text.is_empty()).then(|| text.to_owned()))
    }

    /// What the last frame wants the account to be told, if anything.
    pub fn notice(&mut self) -> Result<Option<Notice>, CoreError> {
        let notice = whole(1024, |out| self.0.notice(out))?;
        if notice.is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&notice).map_err(|_| CoreError::BadEnvelope)
    }

    /// A heartbeat, or `None` if the last one was never answered and the connection is dead.
    /// `asked` is for a heartbeat the server asked for, which doesn't wait for that answer.
    pub fn beat(&mut self, asked: bool) -> Result<Option<String>, CoreError> {
        let mut out = [0; 64];
        let len = usize::try_from(self.0.beat(asked, &mut out)?).unwrap_or(0);
        let text = out.get(..len).ok_or(CoreError::BadEnvelope)?;
        let text = std::str::from_utf8(text).map_err(|_| CoreError::NotUtf8)?;
        Ok((!text.is_empty()).then(|| text.to_owned()))
    }

    /// Call it when a connection closes. `None` is a drop without a close code.
    pub fn close(&mut self, code: Option<u16>) -> Result<Close, CoreError> {
        Ok(match self.0.close(code.unwrap_or(1006).into())? {
            0 => Close::Retry,
            1 => Close::SignedOut,
            _ => Close::Outdated,
        })
    }
}

/// Milliseconds since 1970.
fn now() -> u64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &[u8] = br#"{"op":10,"d":{"heartbeat_interval":41250}}"#;
    const READY: &[u8] = br#"{"op":0,"s":1,"t":"READY","d":{"session_id":"abc","guilds":[]}}"#;

    #[test]
    fn a_session_survives_a_drop_and_moves_between_threads() {
        let mut gateway = Gateway::new().unwrap();
        let hello = Step::Hello(Duration::from_millis(41250));
        assert_eq!(gateway.receive(HELLO), Ok(hello));
        assert!(gateway.hail("t", "Linux").unwrap().contains(r#""op":2"#));
        assert_eq!(gateway.receive(READY), Ok(Step::Ready));
        assert_eq!(gateway.close(None), Ok(Close::Retry));
        std::thread::spawn(move || {
            assert_eq!(
                gateway.hail("t", "Linux").unwrap(),
                r#"{"op":6,"d":{"token":"t","session_id":"abc","seq":1}}"#
            );
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_heartbeat_without_an_answer_means_a_dead_connection() {
        let mut gateway = Gateway::new().unwrap();
        assert_eq!(
            gateway.beat(false).unwrap().unwrap(),
            r#"{"op":1,"d":null}"#
        );
        assert_eq!(gateway.beat(false), Ok(None));
        assert!(gateway.beat(true).unwrap().is_some());
        gateway.receive(br#"{"op":11}"#).unwrap();
        assert!(gateway.beat(false).unwrap().is_some());
    }

    #[test]
    fn a_long_token_and_bad_frames_are_handled() {
        let mut gateway = Gateway::new().unwrap();
        let token = "x".repeat(2000);
        assert!(gateway.hail(&token, "Linux").unwrap().contains(&token));
        assert_eq!(gateway.receive(b"\xff"), Err(CoreError::NotUtf8));
        assert_eq!(gateway.receive(b""), Err(CoreError::BadEnvelope));
        assert_eq!(gateway.receive(b"[]"), Err(CoreError::BadEnvelope));
        assert!(gateway.receive(HELLO).is_ok());
    }

    #[test]
    fn a_change_of_community_is_told_once() {
        let on = |id: &str| Focus {
            community: id.into(),
            ..Focus::default()
        };
        assert_eq!(Gateway::subscribe(&on(""), &on(""), true), Ok(None));
        let first = Gateway::subscribe(&on(""), &on("1"), true);
        assert!(first.unwrap().unwrap().contains(r#""1":{"active":true"#));
        let long = "9".repeat(300);
        let moved = Gateway::subscribe(&on("1"), &on(&long), true);
        let moved = moved.unwrap().unwrap();
        assert!(moved.contains(&long) && moved.contains(r#""1":{"active":false"#));
    }

    #[test]
    fn a_long_list_of_communities_comes_whole() {
        let mut gateway = Gateway::new().unwrap();
        assert_eq!(gateway.directory(), Ok(Directory::default()));
        let guilds: Vec<String> = (0..500)
            .map(|i| format!(r#"{{"id":"{i}","properties":{{"name":"Olá \"{i}\" 🌱"}}}}"#))
            .collect();
        let ready = format!(
            r#"{{"op":0,"s":1,"t":"READY","d":{{"session_id":"abc","guilds":[{}]}}}}"#,
            guilds.join(",")
        );
        assert_eq!(gateway.receive(ready.as_bytes()), Ok(Step::Ready));
        let communities = gateway.directory().unwrap().communities;
        assert_eq!(communities.len(), 500);
        assert_eq!(communities[499].name, "Olá \"499\" 🌱");
    }

    #[test]
    fn a_new_message_comes_with_a_notice() {
        let mut gateway = Gateway::new().unwrap();
        let ready = br#"{"op":0,"s":1,"t":"READY","d":{"session_id":"abc","user":{"id":"1"},"guilds":[],"private_channels":[{"id":"200","type":1}]}}"#;
        gateway.receive(ready).unwrap();
        assert_eq!(gateway.notice(), Ok(None));
        let text = "é".repeat(2000);
        let message = format!(
            r#"{{"op":0,"s":2,"t":"MESSAGE_CREATE","d":{{"id":"900","channel_id":"200","content":"{text}","author":{{"id":"2","username":"bia"}}}}}}"#
        );
        assert_eq!(gateway.receive(message.as_bytes()), Ok(Step::Directory));
        let notice = gateway.notice().unwrap().unwrap();
        assert_eq!((notice.channel.as_str(), notice.text), ("200", text));
        let direct = &gateway.directory().unwrap().direct[0];
        assert_eq!((direct.unread, direct.mentions), (true, 1));
    }

    #[test]
    fn channel_permissions_come_through_the_directory() {
        let mut gateway = Gateway::new().unwrap();
        let ready = br#"{"op":0,"s":1,"t":"READY","d":{"session_id":"abc","user":{"id":"1"},"guilds":[{"id":"10","properties":{"name":"Com","owner_id":"2"},"roles":[{"id":"10","name":"@everyone","permissions":"3072"},{"id":"90","name":"Equipe","permissions":"8192"}],"members":[{"user":{"id":"1"},"roles":["90"]}],"channels":[{"id":"100","type":5,"name":"avisos","position":0,"permission_overwrites":[{"id":"10","type":0,"allow":"0","deny":"2048"}]},{"id":"102","type":0,"name":"geral","position":1}]}],"private_channels":[{"id":"200","type":1}]}}"#;
        assert_eq!(gateway.receive(ready), Ok(Step::Ready));
        let directory = gateway.directory().unwrap();
        let channels = &directory.communities[0].channels;
        assert_eq!(
            (channels[0].can_write, channels[0].can_delete),
            (false, true)
        );
        assert_eq!(
            (channels[1].can_write, channels[1].can_delete),
            (true, true)
        );
        assert_eq!(
            (
                directory.direct[0].can_write,
                directory.direct[0].can_delete
            ),
            (true, false)
        );
    }

    #[test]
    fn many_gateways_come_and_go() {
        for _ in 0..10_000 {
            Gateway::new().unwrap().receive(READY).unwrap();
        }
    }
}

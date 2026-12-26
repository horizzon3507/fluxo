//! Sends, edits and deletes messages, and reacts to them.

use serde::Deserialize;
use serde_json::{Value, json};
use ureq::http::Method;

use crate::{Attachment, Instance, NetError, Person, Secret, Transfer, files::form};

/// A message to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// The server sends a message once for each of these, for 5 minutes. A retry has to keep it.
    pub nonce: String,
    pub text: String,
    /// The message it answers.
    pub reply: Option<String>,
    pub files: Vec<Attachment>,
}

/// What a reaction is made with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emoji {
    /// The emoji itself, or the name of a custom one.
    pub name: String,
    /// Of a custom emoji, or empty.
    pub id: String,
}

/// Each returns what happened as a frame of the live connection, for whoever reads the channel. So
/// the change shows even while that connection is down.
impl Instance {
    /// `transfer` follows a message with files, and `moved` is called as it goes.
    pub fn send(
        &self,
        token: &Secret,
        channel: &str,
        draft: &Draft,
        transfer: &Transfer,
        moved: impl Fn() + 'static,
    ) -> Result<String, NetError> {
        let mut body = json!({ "content": draft.text, "nonce": draft.nonce });
        if let Some(id) = &draft.reply {
            body["message_reference"] = json!({ "message_id": id });
        }
        let url = self.url(&format!("/channels/{channel}/messages"));
        let sent: Value = if draft.files.is_empty() {
            self.http
                .json(Method::POST, &url, Some(token), Some(&body))?
        } else {
            let files = draft.files.iter().enumerate();
            body["attachments"] = files
                .map(|(i, file)| json!({ "id": i, "filename": file.name }))
                .collect();
            // The nonce is new for each message, so no file has the boundary by chance.
            let boundary = format!("fluxer-red-{}", draft.nonce);
            let mut form = form(&body, &draft.files, &boundary);
            form.bytes = transfer.follow(form.bytes, form.length, moved);
            self.http.upload(&url, token, form)?
        };
        Ok(frame("MESSAGE_CREATE", &sent))
    }

    pub fn edit(
        &self,
        token: &Secret,
        channel: &str,
        id: &str,
        text: &str,
    ) -> Result<String, NetError> {
        let url = self.url(&format!("/channels/{channel}/messages/{id}"));
        let body = json!({ "content": text });
        let edited: Value = self
            .http
            .json(Method::PATCH, &url, Some(token), Some(&body))?;
        Ok(frame("MESSAGE_UPDATE", &edited))
    }

    pub fn delete(&self, token: &Secret, channel: &str, id: &str) -> Result<String, NetError> {
        let url = self.url(&format!("/channels/{channel}/messages/{id}"));
        match self.http.empty(Method::DELETE, &url, Some(token), None) {
            Ok(()) => {}
            // Someone else, or a try without an answer, deleted it first.
            Err(NetError::Api { code, .. }) if code == "UNKNOWN_MESSAGE" => {}
            Err(error) => return Err(error),
        }
        let gone = json!({ "id": id, "channel_id": channel });
        Ok(frame("MESSAGE_DELETE", &gone))
    }

    /// Adds a reaction of the account with the ID `me`, or takes it away.
    pub fn react(
        &self,
        token: &Secret,
        me: &str,
        channel: &str,
        id: &str,
        emoji: &Emoji,
        on: bool,
    ) -> Result<String, NetError> {
        let name = match emoji.id.as_str() {
            "" => emoji.name.clone(),
            id => format!("{}:{id}", emoji.name),
        };
        let name = escape(&name);
        let url = self.url(&format!(
            "/channels/{channel}/messages/{id}/reactions/{name}/@me"
        ));
        let (method, event) = if on {
            (Method::PUT, "MESSAGE_REACTION_ADD")
        } else {
            (Method::DELETE, "MESSAGE_REACTION_REMOVE")
        };
        self.http.empty(method, &url, Some(token), None)?;
        let mut data = json!({
            "user_id": me,
            "channel_id": channel,
            "message_id": id,
            "emoji": { "name": emoji.name },
        });
        if !emoji.id.is_empty() {
            data["emoji"]["id"] = json!(emoji.id);
        }
        Ok(frame(event, &data))
    }

    /// Lists the people who reacted to a message with `emoji`, optionally paging after a user ID.
    pub fn reaction_users(
        &self,
        token: &Secret,
        channel: &str,
        id: &str,
        emoji: &Emoji,
        after: Option<&str>,
    ) -> Result<Vec<Person>, NetError> {
        let name = emoji_part(emoji);
        let path = match after {
            Some(after) if !after.is_empty() => format!(
                "/channels/{channel}/messages/{id}/reactions/{name}?limit=100&after={}",
                escape(after)
            ),
            _ => format!("/channels/{channel}/messages/{id}/reactions/{name}?limit=100"),
        };
        let url = self.url(&path);
        let raw: Vec<WireReactor> = self.http.json(Method::GET, &url, Some(token), None)?;
        Ok(raw
            .into_iter()
            .map(|u| Person {
                id: u.id,
                name: u
                    .global_name
                    .filter(|n| !n.is_empty())
                    .unwrap_or(u.username),
                avatar: u.avatar.unwrap_or_default(),
            })
            .collect())
    }

    /// Removes one user's reaction from a message. Requires `MANAGE_MESSAGES` for other users.
    /// Does not return a synthetic gateway frame because the room reducer only deduplicates the
    /// signed-in account's own reactions; the gateway delivers the authoritative removal event.
    pub fn remove_reaction(
        &self,
        token: &Secret,
        channel: &str,
        id: &str,
        emoji: &Emoji,
        user: &str,
    ) -> Result<(), NetError> {
        let name = emoji_part(emoji);
        let target = escape(user);
        let url = self.url(&format!(
            "/channels/{channel}/messages/{id}/reactions/{name}/{target}"
        ));
        self.http.empty(Method::DELETE, &url, Some(token), None)?;
        Ok(())
    }

    /// Says that the account is writing in a channel. It stands for about 10 seconds.
    pub fn typing(&self, token: &Secret, channel: &str) -> Result<(), NetError> {
        let url = self.url(&format!("/channels/{channel}/typing"));
        self.http.empty(Method::POST, &url, Some(token), None)
    }

    /// Marks the channel read up to a message. The live connection tells every session about it.
    pub fn mark_read(&self, token: &Secret, channel: &str, id: &str) -> Result<(), NetError> {
        let url = self.url(&format!("/channels/{channel}/messages/{id}/ack"));
        let body = json!({});
        self.http
            .empty(Method::POST, &url, Some(token), Some(&body))
    }

    /// Reads the pinned messages of a channel, newest first.
    pub fn pins(&self, token: &Secret, channel: &str) -> Result<Vec<crate::Message>, NetError> {
        let url = self.url(&format!("/channels/{channel}/messages/pins"));
        let raw = self.http.text(Method::GET, &url, Some(token))?;
        let body: serde_json::Value =
            serde_json::from_str(&raw).map_err(|error| NetError::BadAnswer(error.to_string()))?;
        let items = body
            .get("items")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| NetError::BadAnswer("missing items array in pins response".into()))?;
        let raw_messages: Vec<&serde_json::Value> = items
            .iter()
            .filter_map(|item| item.get("message"))
            .collect();
        let array_json = serde_json::to_string(&raw_messages)
            .map_err(|error| NetError::BadAnswer(error.to_string()))?;
        let mut room = fluxer_red_core::Room::new(channel, "")
            .map_err(|error| NetError::BadAnswer(error.to_string()))?;
        room.put_newest(&array_json, 100)
            .map_err(|error| NetError::BadAnswer(error.to_string()))?;
        let mut messages = room
            .read()
            .map_err(|error| NetError::BadAnswer(error.to_string()))?
            .messages;
        messages.reverse();
        Ok(messages)
    }

    /// Pins a message in a channel.
    pub fn pin(&self, token: &Secret, channel: &str, id: &str) -> Result<(), NetError> {
        let url = self.url(&format!("/channels/{channel}/pins/{id}"));
        self.http.empty(Method::PUT, &url, Some(token), None)
    }

    /// Unpins a message in a channel.
    pub fn unpin(&self, token: &Secret, channel: &str, id: &str) -> Result<(), NetError> {
        let url = self.url(&format!("/channels/{channel}/pins/{id}"));
        self.http.empty(Method::DELETE, &url, Some(token), None)
    }
}

#[derive(Deserialize)]
struct WireReactor {
    id: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    global_name: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
}

fn emoji_part(emoji: &Emoji) -> String {
    let name = match emoji.id.as_str() {
        "" => emoji.name.clone(),
        id => format!("{}:{id}", emoji.name),
    };
    escape(&name)
}

/// Text as one part of the path of an address.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn frame(event: &str, data: &Value) -> String {
    json!({ "op": 0, "t": event, "d": data }).to_string()
}

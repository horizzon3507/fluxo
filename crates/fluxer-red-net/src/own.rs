//! Changes the account's status, its profile and its name in a community.

use fluxer_red_core::CustomStatus;
use serde_json::{Value, json};
use ureq::http::Method;

use crate::{Instance, NetError, Secret};

/// Something to change about the account. An empty text takes the old one away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// `online`, `idle`, `dnd` or `invisible`.
    Status(String),
    Custom(CustomStatus),
    Profile {
        name: String,
        pronouns: String,
        bio: String,
    },
    Nick {
        community: String,
        nick: String,
    },
}

impl Instance {
    /// The live connection tells every session about the change, this one too.
    pub fn change(&self, token: &Secret, change: &Change) -> Result<(), NetError> {
        let (path, body) = match change {
            Change::Status(status) => (
                "/users/@me/settings".to_owned(),
                // Another client may have set a time to go back to the old one.
                json!({ "status": status, "status_resets_at": null, "status_resets_to": null }),
            ),
            Change::Custom(custom) => (
                "/users/@me/settings".to_owned(),
                json!({ "custom_status": custom_status(custom) }),
            ),
            Change::Profile {
                name,
                pronouns,
                bio,
            } => (
                "/users/@me".to_owned(),
                json!({ "global_name": filled(name), "pronouns": filled(pronouns), "bio": filled(bio) }),
            ),
            Change::Nick { community, nick } => (
                format!("/guilds/{community}/members/@me"),
                json!({ "nick": filled(nick) }),
            ),
        };
        self.http
            .empty(Method::PATCH, &self.url(&path), Some(token), Some(&body))
    }
}

fn filled(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn custom_status(custom: &CustomStatus) -> Value {
    if custom.text.is_empty() && custom.emoji.is_empty() && custom.emoji_id.is_empty() {
        return Value::Null;
    }
    let mut body = json!({ "text": filled(&custom.text), "expires_at": filled(&custom.until) });
    if custom.emoji_id.is_empty() {
        body["emoji_name"] = json!(filled(&custom.emoji));
    } else {
        body["emoji_id"] = json!(custom.emoji_id);
    }
    body
}

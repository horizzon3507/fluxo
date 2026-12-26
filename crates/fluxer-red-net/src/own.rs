//! Changes the account's status, its profile, its name in a community and what it hears of each place.

use std::collections::BTreeMap;

use fluxer_red_core::{CustomStatus, Volume};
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
    /// How loud a community is, or direct messages with an empty ID.
    Volume {
        community: String,
        volume: Volume,
    },
    /// The same for its channels. The server forgets the ones that aren't here.
    Channels {
        community: String,
        channels: BTreeMap<String, Volume>,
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
            Change::Volume { community, volume } => (
                rules_path(community),
                json!({
                    "message_notifications": volume.level,
                    "muted": volume.muted,
                    "mute_config": mute(volume),
                }),
            ),
            Change::Channels {
                community,
                channels,
            } => {
                let channels: serde_json::Map<_, _> = channels
                    .iter()
                    .map(|(id, volume)| (id.clone(), channel(volume)))
                    .collect();
                (
                    rules_path(community),
                    json!({ "channel_overrides": channels }),
                )
            }
        };
        self.http
            .empty(Method::PATCH, &self.url(&path), Some(token), Some(&body))
    }
}

fn rules_path(community: &str) -> String {
    let community = if community.is_empty() {
        "@me"
    } else {
        community
    };
    format!("/users/@me/guilds/{community}/settings")
}

fn mute(volume: &Volume) -> Value {
    if !volume.muted || volume.until.is_empty() {
        return Value::Null;
    }
    json!({ "end_time": volume.until, "selected_time_window": volume.window })
}

fn channel(volume: &Volume) -> Value {
    let badges = (volume.badges != Volume::INHERIT).then_some(volume.badges);
    let mut body = json!({
        "collapsed": volume.collapsed,
        "message_notifications": volume.level,
        "muted": volume.muted,
        "mute_config": mute(volume),
        "unread_badges": badges,
    });
    if volume.flags != 0 {
        body["flags"] = json!(volume.flags);
    }
    body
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

use serde::Deserialize;
use serde_json::json;
use ureq::http::Method;

use crate::{Instance, NetError, Secret};

/// Summary of a server invite returned before joining.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InviteInfo {
    pub code: String,
    pub guild_id: String,
    pub guild_name: String,
    pub guild_icon: Option<String>,
    pub channel_name: Option<String>,
    pub member_count: Option<u64>,
    pub online_count: Option<u64>,
}

/// Where an accepted invite lands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InviteAccepted {
    pub code: String,
    pub guild_id: Option<String>,
    pub channel_id: Option<String>,
}

#[derive(Deserialize)]
struct WireInviteGuild {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

#[derive(Deserialize)]
struct WireInviteChannel {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct WireInvite {
    code: String,
    #[serde(default)]
    guild: Option<WireInviteGuild>,
    #[serde(default)]
    channel: Option<WireInviteChannel>,
    #[serde(default)]
    approximate_member_count: Option<u64>,
    #[serde(default)]
    approximate_presence_count: Option<u64>,
}

#[derive(Deserialize)]
struct WireDirectChannel {
    id: String,
}

#[derive(Deserialize)]
struct WireCreatedInvite {
    code: String,
}

/// Extracts an invite code from either a bare code (`fluxer-br`) or a full invite URL.
pub fn parse_invite_code(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let candidate = without_query
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim();
    if candidate.is_empty()
        || candidate
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    {
        return None;
    }
    Some(candidate.to_owned())
}

impl Instance {
    /// Sends a friend request by username (optionally `name#discriminator`).
    pub fn add_friend(&self, token: &Secret, target: &str) -> Result<(), NetError> {
        let trimmed = target.trim().trim_start_matches('@');
        let body = if let Some((username, disc)) = trimmed.split_once('#') {
            json!({ "username": username.trim(), "discriminator": disc.trim() })
        } else {
            json!({ "username": trimmed })
        };
        self.http.empty(
            Method::POST,
            &self.url("/users/@me/relationships"),
            Some(token),
            Some(&body),
        )
    }

    /// Sets a relationship with `user_id` (`1` to accept a friend request, `2` to block).
    pub fn put_relationship(
        &self,
        token: &Secret,
        user_id: &str,
        kind: u64,
    ) -> Result<(), NetError> {
        self.http.empty(
            Method::PUT,
            &self.url(&format!("/users/@me/relationships/{user_id}")),
            Some(token),
            Some(&json!({ "type": kind })),
        )
    }

    /// Removes a friend, cancels/declines a request, or unblocks a person.
    pub fn remove_relationship(&self, token: &Secret, user_id: &str) -> Result<(), NetError> {
        self.http.empty(
            Method::DELETE,
            &self.url(&format!("/users/@me/relationships/{user_id}")),
            Some(token),
            None,
        )
    }

    /// Opens or creates a direct message channel with `recipient_id`, returning its channel ID.
    pub fn open_dm(&self, token: &Secret, recipient_id: &str) -> Result<String, NetError> {
        let channel: WireDirectChannel = self.http.json(
            Method::POST,
            &self.url("/users/@me/channels"),
            Some(token),
            Some(&json!({ "recipient_id": recipient_id })),
        )?;
        Ok(channel.id)
    }

    /// Looks up a server invite without joining yet.
    pub fn preview_invite(&self, token: &Secret, code: &str) -> Result<InviteInfo, NetError> {
        let code = parse_invite_code(code)
            .ok_or_else(|| NetError::BadAnswer("invalid invite code".into()))?;
        let wire: WireInvite = self.http.json(
            Method::GET,
            &self.url(&format!("/invites/{code}?with_counts=true")),
            Some(token),
            None,
        )?;
        let (guild_id, guild_name, guild_icon) = match wire.guild {
            Some(g) => (g.id, g.name, g.icon),
            None => (String::new(), String::new(), None),
        };
        Ok(InviteInfo {
            code: wire.code,
            guild_id,
            guild_name,
            guild_icon,
            channel_name: wire.channel.and_then(|c| c.name),
            member_count: wire.approximate_member_count,
            online_count: wire.approximate_presence_count,
        })
    }

    /// Accepts a server invite and joins its community.
    pub fn accept_invite(&self, token: &Secret, code: &str) -> Result<InviteAccepted, NetError> {
        let code = parse_invite_code(code)
            .ok_or_else(|| NetError::BadAnswer("invalid invite code".into()))?;
        let wire: WireInvite = self.http.json(
            Method::POST,
            &self.url(&format!("/invites/{code}")),
            Some(token),
            Some(&json!({})),
        )?;
        Ok(InviteAccepted {
            code: wire.code,
            guild_id: wire.guild.map(|g| g.id),
            channel_id: wire.channel.and_then(|c| c.id),
        })
    }

    /// Creates a server invite for `channel_id`, returning its shareable invite code.
    pub fn create_invite(&self, token: &Secret, channel_id: &str) -> Result<String, NetError> {
        let created: WireCreatedInvite = self.http.json(
            Method::POST,
            &self.url(&format!("/channels/{channel_id}/invites")),
            Some(token),
            Some(&json!({})),
        )?;
        Ok(created.code)
    }

    /// Shareable web URL for an invite code on this instance.
    pub fn invite_url(&self, code: &str) -> String {
        format!("{}/invite/{code}", self.webapp)
    }
}

#[cfg(test)]
mod tests {
    use super::parse_invite_code;

    #[test]
    fn invite_codes_are_extracted_from_bare_codes_and_urls() {
        assert_eq!(parse_invite_code("fluxer-br").as_deref(), Some("fluxer-br"));
        assert_eq!(
            parse_invite_code("https://fluxer.com/invite/rust_2026/").as_deref(),
            Some("rust_2026")
        );
        assert_eq!(
            parse_invite_code("https://fluxer.gg/abc123?utm=1").as_deref(),
            Some("abc123")
        );
        assert_eq!(parse_invite_code("   "), None);
        assert_eq!(parse_invite_code("bad code!"), None);
    }
}

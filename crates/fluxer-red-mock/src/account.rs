//! The account's own profile, status and names.

use serde_json::{Value, json};

use crate::{Mock, State};

impl Mock {
    /// The account as its own client sees it.
    pub fn account(&self) -> Value {
        self.state().gateway.user.clone()
    }

    /// The settings that go with the account to every client.
    pub fn account_settings(&self) -> Value {
        self.state().gateway.user_settings.clone()
    }

    /// The account's nickname in a community.
    pub fn nick(&self, community: &str) -> Option<String> {
        let mut state = self.state();
        let member = state.gateway.own_member(community)?;
        member["nick"].as_str().map(str::to_owned)
    }

    /// The notification settings of a community, or of direct messages for none.
    pub fn notifications(&self, community: Option<&str>) -> Value {
        let state = self.state();
        let mut settings = state.gateway.settings.iter();
        settings
            .find(|s| s["guild_id"].as_str() == community)
            .cloned()
            .unwrap_or_default()
    }

    /// The status the last client said it has.
    pub fn shown_status(&self) -> Option<String> {
        self.state().gateway.shown_status.clone()
    }

    /// Changes something as another client of the account would. `path` starts after the version.
    pub fn change(&self, path: &str, body: &Value) {
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let (status, answer) = patch(&parts, body, &mut self.state());
        assert_eq!(status, 200, "{answer}");
    }
}

pub(crate) fn patch(path: &[&str], body: &Value, state: &mut State) -> (u16, Value) {
    let gateway = &mut state.gateway;
    match path {
        ["users", "@me"] => {
            if too_long(body, &[("global_name", 32), ("pronouns", 40), ("bio", 320)]) {
                return invalid();
            }
            merge(&mut gateway.user, body);
            let user = gateway.user.clone();
            gateway.dispatch("USER_UPDATE", &user);
            (200, user)
        }
        ["users", "@me", "settings"] => {
            if too_long(&body["custom_status"], &[("text", 128)]) {
                return invalid();
            }
            merge(&mut gateway.user_settings, body);
            let settings = gateway.user_settings.clone();
            gateway.dispatch("USER_SETTINGS_UPDATE", &settings);
            (200, settings)
        }
        ["users", "@me", "guilds", community, "settings"] => {
            let id = match *community {
                "@me" => Value::Null,
                id => json!(id),
            };
            let at = gateway.settings.iter().position(|s| s["guild_id"] == id);
            let mut settings = at.map_or_else(
                || json!({ "guild_id": id, "message_notifications": 3, "muted": false, "version": 0 }),
                |at| gateway.settings.remove(at),
            );
            merge(&mut settings, body);
            settings["version"] = json!(settings["version"].as_u64().unwrap_or(0) + 1);
            gateway.settings.push(settings.clone());
            gateway.dispatch("USER_GUILD_SETTINGS_UPDATE", &settings);
            (200, settings)
        }
        ["guilds", community, "members", "@me"] => {
            if too_long(body, &[("nick", 32)]) {
                return invalid();
            }
            let Some(member) = gateway.own_member(community) else {
                return crate::not_found();
            };
            merge(member, body);
            let mut member = member.clone();
            let answer = member.clone();
            member["guild_id"] = json!(community);
            gateway.dispatch("GUILD_MEMBER_UPDATE", &member);
            (200, answer)
        }
        _ => crate::not_found(),
    }
}

fn merge(old: &mut Value, new: &Value) {
    for (key, value) in new.as_object().into_iter().flatten() {
        old[key] = value.clone();
    }
}

/// An empty text is refused too, as the real one does.
fn too_long(body: &Value, limits: &[(&str, usize)]) -> bool {
    limits.iter().any(|(key, limit)| {
        body[key]
            .as_str()
            .is_some_and(|text| text.is_empty() || text.encode_utf16().count() > *limit)
    })
}

fn invalid() -> (u16, Value) {
    (
        400,
        json!({ "code": "INVALID_FORM_BODY", "message": "Invalid form body" }),
    )
}

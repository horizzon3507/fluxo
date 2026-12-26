use serde::Deserialize;
use ureq::http::Method;

use crate::{Instance, NetError, Secret};

/// The user fields returned by `/users/{id}` and `/users/{id}/profile`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ProfileUser {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
    #[serde(default)]
    pub discriminator: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub accent_color: Option<u64>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub pronouns: Option<String>,
    #[serde(default)]
    pub bot: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ProfileDetails {
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub pronouns: Option<String>,
    #[serde(default)]
    pub accent_color: Option<u64>,
    #[serde(default)]
    pub banner: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GuildMemberProfile {
    #[serde(default)]
    pub nick: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub joined_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct MutualGuild {
    pub id: String,
    #[serde(default)]
    pub nick: Option<String>,
}

/// A person's profile, optionally in the context of one community.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Profile {
    pub user: ProfileUser,
    #[serde(default)]
    pub user_profile: Option<ProfileDetails>,
    #[serde(default)]
    pub guild_member: Option<GuildMemberProfile>,
    #[serde(default)]
    pub guild_member_profile: Option<ProfileDetails>,
    #[serde(default)]
    pub mutual_guilds: Vec<MutualGuild>,
}

impl Profile {
    pub fn display_name(&self) -> &str {
        self.guild_member
            .as_ref()
            .and_then(|m| m.nick.as_deref())
            .filter(|s| !s.is_empty())
            .or_else(|| self.user.global_name.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or(&self.user.username)
    }

    pub fn bio(&self) -> &str {
        self.guild_member_profile
            .as_ref()
            .and_then(|p| p.bio.as_deref())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.user_profile
                    .as_ref()
                    .and_then(|p| p.bio.as_deref())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| self.user.bio.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or("")
    }

    pub fn pronouns(&self) -> &str {
        self.guild_member_profile
            .as_ref()
            .and_then(|p| p.pronouns.as_deref())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.user_profile
                    .as_ref()
                    .and_then(|p| p.pronouns.as_deref())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| self.user.pronouns.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or("")
    }

    pub fn accent_color(&self) -> Option<u64> {
        self.guild_member_profile
            .as_ref()
            .and_then(|p| p.accent_color)
            .or_else(|| self.user_profile.as_ref().and_then(|p| p.accent_color))
            .or(self.user.accent_color)
    }

    pub fn joined_at(&self) -> Option<&str> {
        self.guild_member
            .as_ref()
            .and_then(|m| m.joined_at.as_deref())
            .filter(|s| !s.is_empty())
    }

    pub fn avatar(&self) -> Option<&str> {
        self.user.avatar.as_deref().filter(|s| !s.is_empty())
    }

    pub fn guild_avatar(&self) -> Option<&str> {
        self.guild_member
            .as_ref()
            .and_then(|m| m.avatar.as_deref())
            .filter(|s| !s.is_empty())
    }
}

impl Instance {
    /// Fetches a person's profile, optionally including their membership in `community`.
    pub fn profile(
        &self,
        token: &Secret,
        user_id: &str,
        community: Option<&str>,
    ) -> Result<Profile, NetError> {
        let query = match community.filter(|id| !id.is_empty()) {
            Some(id) => format!("?with_mutual_guilds=true&guild_id={id}"),
            None => "?with_mutual_guilds=true".to_owned(),
        };
        let path = format!("/users/{user_id}/profile{query}");
        match self
            .http
            .json::<Profile>(Method::GET, &self.url(&path), Some(token), None)
        {
            Ok(profile) => Ok(profile),
            Err(NetError::Api { status: 404, .. }) => {
                // Fall back to `/users/{id}` if the server does not expose `/profile`.
                let user: ProfileUser = self.http.json(
                    Method::GET,
                    &self.url(&format!("/users/{user_id}")),
                    Some(token),
                    None,
                )?;
                Ok(Profile {
                    user,
                    ..Profile::default()
                })
            }
            Err(err) => Err(err),
        }
    }
}

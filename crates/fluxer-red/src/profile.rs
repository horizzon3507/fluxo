//! A person's profile card, opened from the member list, a message author or the account bar.

use fluxer_red_net::{
    Asset, GuildMemberProfile, MutualGuild, NetError, Profile, ProfileDetails, ProfileUser,
    Relationship,
};
use jiff::Timestamp;
use rune::{Color, El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::{app::State, avatars, login, session::Session, social};

/// What is already known about a person before their profile arrives from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSeed {
    pub user_id: String,
    pub community: Option<String>,
    pub name: String,
    pub username: Option<String>,
    pub avatar: Option<Asset>,
    pub status: Option<String>,
    pub color: u64,
    pub focus_return: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Loading,
    Ready(Box<Profile>),
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileCard {
    seed: ProfileSeed,
    phase: Phase,
}

impl ProfileCard {
    #[cfg(test)]
    pub fn user_id(&self) -> &str {
        &self.seed.user_id
    }

    pub fn avatar_asset(&self) -> Option<Asset> {
        if let Phase::Ready(profile) = &self.phase {
            if let (Some(community), Some(hash)) = (&self.seed.community, profile.guild_avatar()) {
                return Some(Asset::MemberAvatar {
                    community: community.clone(),
                    user: profile.user.id.clone(),
                    hash: hash.to_owned(),
                });
            }
            if let Some(hash) = profile.avatar() {
                return Some(Asset::Avatar {
                    user: profile.user.id.clone(),
                    hash: hash.to_owned(),
                });
            }
        }
        self.seed.avatar.clone()
    }
}

impl State {
    /// Opens the profile card for a person and asks the server for their full profile.
    pub fn open_profile(&mut self, seed: ProfileSeed) {
        let user_id = seed.user_id.clone();
        let community = seed.community.clone();
        self.profile = Some(ProfileCard {
            seed,
            phase: Phase::Loading,
        });
        self.show_avatars();
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.profile(
                account.user.id.clone(),
                account.token.clone(),
                user_id,
                community,
            );
        }
    }

    pub fn close_profile(&mut self) {
        self.profile = None;
    }

    pub fn on_profile(
        &mut self,
        requester: &str,
        user: &str,
        community: Option<&str>,
        result: Result<Profile, NetError>,
    ) {
        let Session::SignedIn { account, .. } = &self.session else {
            return;
        };
        if account.user.id != requester {
            return;
        }
        let Some(card) = &mut self.profile else {
            return;
        };
        if card.seed.user_id != user || card.seed.community.as_deref() != community {
            return;
        }
        card.phase = match result {
            Ok(profile) => Phase::Ready(Box::new(profile)),
            Err(_) => Phase::Failed,
        };
        self.show_avatars();
    }
}

pub fn overlays(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some(card) = &s.profile else {
        return;
    };
    let loaded = match &card.phase {
        Phase::Ready(profile) => Some(profile.as_ref()),
        _ => None,
    };
    let name = loaded
        .map(Profile::display_name)
        .filter(|n| !n.is_empty())
        .unwrap_or(&card.seed.name);
    let name = if name.is_empty() {
        "Pessoa desconhecida"
    } else {
        name
    };
    let username = loaded
        .map(|p| p.user.username.as_str())
        .filter(|u| !u.is_empty())
        .or(card.seed.username.as_deref());
    let pronouns = loaded.map(Profile::pronouns).unwrap_or("");
    let bio = loaded.map(Profile::bio).unwrap_or("");
    let is_bot = loaded.is_some_and(|p| p.user.bot);
    let joined = loaded.and_then(Profile::joined_at).and_then(format_date);
    let mutual_count = loaded.map_or(0, |p| p.mutual_guilds.len());

    let accent = loaded
        .and_then(Profile::accent_color)
        .filter(|&c| c != 0)
        .or_else(|| (card.seed.color != 0).then_some(card.seed.color));
    let banner_fill = accent.map(rgb_color).unwrap_or(k.c.layer_01);
    let name_color = avatars::role_color(card.seed.color, k);

    let mut header = col().w_full().gap(4.0);
    let mut name_row = row().w_full().gap(8.0).items_center().child(
        text(name.to_owned())
            .key("profile-name")
            .font(k.ty.body_medium)
            .color(name_color)
            .min_w(0.0)
            .truncate(),
    );
    if is_bot {
        name_row = name_row.child(
            row()
                .px(6.0)
                .py(2.0)
                .radius(k.radius.sm)
                .fill(k.c.bg_accent)
                .shrink_by(0.0)
                .child(text("BOT").font(k.ty.small_medium).color(k.c.white)),
        );
    }
    header = header.child(name_row);

    let subtitle = match (username, !pronouns.is_empty()) {
        (Some(u), true) => Some(format!("@{u} · {pronouns}")),
        (Some(u), false) => Some(format!("@{u}")),
        (None, true) => Some(pronouns.to_owned()),
        (None, false) => None,
    };
    if let Some(sub) = subtitle {
        header = header.child(
            text(sub)
                .key("profile-handle")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .min_w(0.0)
                .truncate(),
        );
    }

    if let Some(status) = card.seed.status.as_deref() {
        let (word, fill) = match status {
            "online" => ("Online", k.c.success.icon),
            "idle" => ("Ausente", k.c.warning.icon),
            "dnd" => ("Não perturbe", k.c.danger.icon),
            _ => ("Offline", k.c.text_muted),
        };
        let away = status == "offline";
        let dot = row().w(8.0).h(8.0).radius(4.0).shrink_by(0.0).a11y_hidden();
        let dot = if away {
            dot.border(1.5, fill)
        } else {
            dot.fill(fill)
        };
        header = header.child(
            row()
                .key("profile-status")
                .gap(6.0)
                .items_center()
                .child(dot)
                .child(text(word).font(k.ty.small).color(k.c.text_muted)),
        );
    }

    let mut body = col()
        .key("profile-body")
        .w_full()
        .px(16.0)
        .pb(16.0)
        .gap(12.0)
        .child(
            el().key("profile-banner")
                .w_full()
                .h(48.0)
                .radius(k.radius.sm)
                .fill(banner_fill),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(avatars::face(s, card.avatar_asset(), name, 56.0, k))
                .child(header.grow(1.0).min_w(0.0)),
        );

    if !bio.is_empty() {
        body = body.child(
            col()
                .key("profile-bio")
                .w_full()
                .gap(4.0)
                .padding(10.0)
                .radius(k.radius.sm)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_base)
                .child(text("Sobre").font(k.ty.small_medium).color(k.c.text_muted))
                .child(
                    text(bio.to_owned())
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .wrap(),
                ),
        );
    }

    if joined.is_some() || mutual_count > 0 {
        let mut meta = col().key("profile-meta").w_full().gap(4.0);
        if let Some(date) = joined {
            meta = meta.child(
                text(format!("Na comunidade desde {date}"))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            );
        }
        if mutual_count > 0 {
            let label = if mutual_count == 1 {
                "1 comunidade em comum".to_owned()
            } else {
                format!("{mutual_count} comunidades em comum")
            };
            meta = meta.child(text(label).font(k.ty.small).color(k.c.text_muted));
        }
        body = body.child(meta);
    }

    match &card.phase {
        Phase::Loading => {
            body = body.child(login::busy("Carregando perfil…", k).key("profile-loading"));
        }
        Phase::Failed => {
            body = body.child(
                text("Não foi possível carregar mais detalhes.")
                    .key("profile-failed")
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .wrap(),
            );
        }
        Phase::Ready(_) => {}
    }

    let is_self = match &s.session {
        Session::SignedIn { account, .. } => account.user.id == card.seed.user_id,
        _ => true,
    };
    if !is_self {
        let dm_user = card.seed.user_id.clone();
        let mut actions = row().key("profile-actions").w_full().gap(8.0).child(
            Button::new("Mensagem")
                .variant(ButtonVariant::Contrast)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.close_profile();
                    s.start_dm(dm_user.clone(), tx);
                })
                .build(k)
                .key("profile-dm"),
        );
        let rel_kind = s
            .directory()
            .and_then(|dir| social::relationship_of(dir, &card.seed.user_id))
            .map(|r| r.kind);
        let uid = card.seed.user_id.clone();
        match rel_kind {
            Some(Relationship::FRIEND) => {
                actions = actions.child(
                    Button::new("Remover amigo")
                        .on_press(move |s: &mut State| s.remove_friend(uid.clone()))
                        .build(k)
                        .key("profile-relationship"),
                );
            }
            Some(Relationship::INCOMING) => {
                actions = actions.child(
                    Button::new("Aceitar pedido")
                        .on_press(move |s: &mut State| s.accept_friend(uid.clone()))
                        .build(k)
                        .key("profile-relationship"),
                );
            }
            Some(Relationship::OUTGOING) => {
                actions = actions.child(
                    Button::new("Cancelar pedido")
                        .on_press(move |s: &mut State| s.remove_friend(uid.clone()))
                        .build(k)
                        .key("profile-relationship"),
                );
            }
            Some(Relationship::BLOCKED) => {
                actions = actions.child(
                    Button::new("Desbloquear")
                        .on_press(move |s: &mut State| s.remove_friend(uid.clone()))
                        .build(k)
                        .key("profile-relationship"),
                );
            }
            _ => {
                if let Some(handle) = username.map(str::to_owned) {
                    actions = actions.child(
                        Button::new("Adicionar amigo")
                            .on_press(move |s: &mut State| {
                                s.send_friend_request_to(handle.clone());
                            })
                            .build(k)
                            .key("profile-relationship"),
                    );
                }
            }
        }
        body = body.child(actions);
    }

    let close = |s: &mut State| s.close_profile();
    let mut dialog = Dialog::new("profile-card", "Perfil")
        .width(320.0)
        .fit()
        .open(true)
        .close_button(true)
        .on_close(close)
        .child(body);
    if let Some(target) = &card.seed.focus_return {
        dialog = dialog.focus_return(target.clone());
    }
    dialog.build(k, layer);
}

fn rgb_color(rgb: u64) -> Color {
    Color::srgb((rgb & 0xFF_FFFF) as u32)
}

fn format_date(iso: &str) -> Option<String> {
    let ts: Timestamp = iso.parse().ok()?;
    let d = ts.to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
    let month = match d.month() {
        1 => "jan",
        2 => "fev",
        3 => "mar",
        4 => "abr",
        5 => "mai",
        6 => "jun",
        7 => "jul",
        8 => "ago",
        9 => "set",
        10 => "out",
        11 => "nov",
        _ => "dez",
    };
    Some(format!("{} de {} de {}", d.day(), month, d.year()))
}

/// Opens a sample profile card with rich details, for scenes.
pub fn sample(s: &mut State) {
    s.profile = Some(ProfileCard {
        seed: ProfileSeed {
            user_id: "2".into(),
            community: Some("10".into()),
            name: "Bia".into(),
            username: Some("bia".into()),
            avatar: Some(Asset::Avatar {
                user: "2".into(),
                hash: "ava-bia".into(),
            }),
            status: Some("idle".into()),
            color: 0x61AFEF,
            focus_return: None,
        },
        phase: Phase::Ready(Box::new(Profile {
            user: ProfileUser {
                id: "2".into(),
                username: "bia".into(),
                global_name: Some("Bia".into()),
                avatar: Some("ava-bia".into()),
                accent_color: Some(0x61AFEF),
                ..ProfileUser::default()
            },
            user_profile: Some(ProfileDetails {
                bio: Some("Design, café e tipografia.".into()),
                pronouns: Some("ela/dela".into()),
                accent_color: Some(0x61AFEF),
                banner: None,
            }),
            guild_member: Some(GuildMemberProfile {
                nick: Some("Bia (Design)".into()),
                avatar: None,
                roles: vec!["91".into()],
                joined_at: Some("2025-03-14T12:00:00Z".into()),
            }),
            guild_member_profile: None,
            mutual_guilds: vec![
                MutualGuild {
                    id: "10".into(),
                    nick: None,
                },
                MutualGuild {
                    id: "12".into(),
                    nick: None,
                },
            ],
        })),
    });
}

#[cfg(test)]
mod tests {
    use rune::{Env, Key, KeyEvent, Runtime};

    use super::*;
    use crate::{app, session::Event};

    fn scene(name: &str) -> Runtime<State> {
        let spec = app::spec();
        let (_, set) = spec
            .scenes
            .iter()
            .find(|(n, _)| *n == name)
            .expect("scene exists");
        let mut state = State::new();
        set(&mut state);
        let mut rt = Runtime::new(state, spec.view, (1080.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    fn press(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is drawn"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..5 {
            rt.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn opening_a_profile_from_the_member_list_shows_the_card_and_escape_closes_it() {
        let mut rt = scene("chat-people");
        assert!(rt.state.profile.is_none());

        press(&mut rt, "person-2");
        assert_eq!(
            rt.state.profile.as_ref().map(ProfileCard::user_id),
            Some("2")
        );
        assert!(rt.find("profile-body").is_some());
        assert!(rt.find("profile-loading").is_some());

        rt.key(KeyEvent::from(Key::Escape));
        for _ in 0..5 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.profile.is_none());
        assert!(rt.find("profile-body").is_none());
    }

    #[test]
    fn opening_a_profile_from_a_message_author_and_account_footer() {
        let mut rt = scene("chat");
        press(&mut rt, "author");
        assert!(rt.state.profile.is_some());
        assert!(rt.find("profile-body").is_some());

        rt.update(|s, _| s.close_profile());
        rt.frame(1.0 / 60.0);

        press(&mut rt, "account-profile");
        assert_eq!(
            rt.state.profile.as_ref().map(ProfileCard::user_id),
            Some("1")
        );
        assert!(rt.find("profile-body").is_some());
    }

    #[test]
    fn profile_card_updates_when_server_response_arrives_and_ignores_stale_ones() {
        let mut rt = scene("chat-people");
        press(&mut rt, "person-2");

        // Response for a different user is ignored.
        rt.update(|s, _| {
            s.on_profile(
                "1",
                "3",
                Some("10"),
                Ok(Profile {
                    user: ProfileUser {
                        id: "3".into(),
                        username: "caio".into(),
                        ..ProfileUser::default()
                    },
                    ..Profile::default()
                }),
            );
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("profile-loading").is_some());

        // Response from a previous signed-in account is ignored.
        rt.update(|s, _| {
            s.on_profile(
                "999",
                "2",
                Some("10"),
                Ok(Profile {
                    user: ProfileUser {
                        id: "2".into(),
                        username: "bia".into(),
                        ..ProfileUser::default()
                    },
                    ..Profile::default()
                }),
            );
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("profile-loading").is_some());

        // Matching response populates bio and metadata.
        rt.update(|s, _| {
            s.on_profile(
                "1",
                "2",
                Some("10"),
                Ok(Profile {
                    user: ProfileUser {
                        id: "2".into(),
                        username: "bia".into(),
                        global_name: Some("Bia".into()),
                        ..ProfileUser::default()
                    },
                    user_profile: Some(ProfileDetails {
                        bio: Some("Design e café.".into()),
                        pronouns: Some("ela/dela".into()),
                        accent_color: Some(0x61AFEF),
                        banner: None,
                    }),
                    guild_member: Some(GuildMemberProfile {
                        nick: Some("Bia (Design)".into()),
                        joined_at: Some("2025-03-14T12:00:00Z".into()),
                        ..GuildMemberProfile::default()
                    }),
                    guild_member_profile: None,
                    mutual_guilds: vec![MutualGuild {
                        id: "10".into(),
                        nick: None,
                    }],
                }),
            );
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("profile-loading").is_none());
        assert!(rt.find("profile-bio").is_some());
        assert!(rt.find("profile-meta").is_some());
    }

    #[test]
    fn profile_card_shows_fallback_on_failure_and_clears_on_sign_out() {
        let mut rt = scene("chat-people");
        press(&mut rt, "person-2");
        rt.update(|s, _| {
            s.on_profile(
                "1",
                "2",
                Some("10"),
                Err(NetError::Unreachable(String::new())),
            );
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("profile-failed").is_some());

        rt.update(|s, tx| s.on(Event::SignOut, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.profile.is_none());
    }
}

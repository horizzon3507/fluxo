//! The communities, their channels and the direct messages.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    time::Duration,
};

use fluxer_red_net::{Channel, Community, Directory};
use rune::{Cx, El, ScrollSpec, Tx, col, memo, row, text};
use rune_kit::{
    Button, ButtonVariant, Kit,
    shell::{
        PaneState, RowStatus, Sidebar, SidebarHeader, SidebarPeek, SidebarRow, SidebarToggle,
        SplitView, Toolbar,
    },
};

use crate::{
    alerts::count,
    app::State,
    avatars, chat, login, people,
    profile::ProfileSeed,
    session::{Account, Event},
    settings::{self, loudness, profile::status_dot},
    social,
};

/// A list that opened under a resting pointer would close with the press meant to open it.
const NO_HOVER: Duration = Duration::from_secs(24 * 60 * 60);

/// With less than this, only one of the lists fits beside the page.
const PAGE_MIN: f32 = 260.0;

const CATEGORY: u64 = 4;
const VOICE: u64 = 2;
pub const LINK: u64 = 998;
pub const GROUP: u64 = 3;
const NOTES: u64 = 999;
const RAIL: f32 = 60.0;
const TILE: f32 = 40.0;

/// What is on the screen. It can name places that are gone, which count as nothing.
pub struct Home {
    /// The open community, or `None` for direct messages.
    community: Option<String>,
    /// The channel last open in each community, with direct messages under `None`.
    channels: HashMap<Option<String>, String>,
    pane: PaneState,
}

impl Home {
    pub fn new() -> Self {
        Self {
            community: None,
            channels: HashMap::new(),
            pane: PaneState::new(300.0).range(240.0, 420.0),
        }
    }

    /// Forgets where one account was, for the next one.
    pub fn forget(&mut self) {
        self.community = None;
        self.channels.clear();
    }

    pub fn go_to(&mut self, community: Option<String>) {
        self.community = community;
    }

    /// Opens a channel of the community on the screen, which isn't the chosen one if that is gone.
    pub fn open(&mut self, community: Option<String>, channel: String) {
        self.channels.insert(community.clone(), channel);
        self.community = community;
        // In a narrow window the list floats over the page.
        self.pane.end_peek();
    }

    /// How wide the page is between the list and a pane of `other` on its other side.
    fn page_width(&self, window: f32, other: f32) -> f32 {
        // A closed pane still leaves the frame of the page.
        window - self.pane.shown_width().max(8.0) - other
    }

    pub fn toggle_list(&mut self) {
        self.pane.toggle();
    }

    pub fn community<'a>(&self, directory: &'a Directory) -> Option<&'a Community> {
        let id = self.community.as_ref()?;
        directory.communities.iter().find(|c| c.id == *id)
    }

    pub fn channel<'a>(&self, directory: &'a Directory) -> Option<&'a Channel> {
        let community = self.community(directory);
        let list = community.map_or(&directory.direct, |c| &c.channels);
        let id = self.channels.get(&community.map(|c| c.id.clone()))?;
        list.iter().find(|c| c.id == *id)
    }
}

pub fn view(
    s: &State,
    account: &Account,
    directory: &Directory,
    online: bool,
    k: &Kit,
    cx: &mut Cx<State>,
) -> El {
    let community = s.home.community(directory);
    let channel = s.home.channel(directory);
    let friends_open = community.is_none() && s.social.friends_open;
    let title = if friends_open {
        "Amigos".to_owned()
    } else {
        channel.map_or_else(
            || place_name(community).to_owned(),
            |c| channel_name(c, community.is_some()),
        )
    };
    let side = row()
        .key("places")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(rail(s, directory, community, k))
        .child(
            col()
                .key("list")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(channels(
                    s, account, directory, community, channel, online, k,
                )),
        );
    let narrow = s.home.page_width(cx.window_width(), s.people.pane.width()) < PAGE_MIN;
    let listed = channel.is_some_and(|c| people::has_list(c, community.is_some()));
    let mut toolbar = Toolbar::new().title(title);
    let mut trailing = Vec::new();
    if let (Some(comm), Some(ch)) = (community, channel)
        && comm.available
        && can_open(ch)
    {
        let comm_name = comm.name.clone();
        let ch_id = ch.id.clone();
        trailing.push(
            Button::new("Convidar")
                .variant(ButtonVariant::Ghost)
                .on_press(move |s: &mut State| {
                    s.open_share_invite(comm_name.clone(), ch_id.clone());
                })
                .build(k)
                .key("community-invite"),
        );
    }
    if channel.is_some() && !friends_open {
        trailing.push(crate::pins::button(s, k));
    }
    if s.chat.is_some() && !friends_open {
        trailing.push(crate::search::button(k));
        trailing.push(crate::favorites::button(k));
    }
    if let Some(channel) = channel.filter(|_| s.own.is_some() && !friends_open) {
        let place = community.map_or("", |c| &c.id);
        trailing.push(loudness::button(place, channel, k));
    }
    if listed && !friends_open {
        trailing.push(people::button(s, narrow, k));
    }
    if !trailing.is_empty() {
        toolbar = toolbar.trailing(row().gap(4.0).items_center().children(trailing));
    }
    let page = if s.people_cover() && !friends_open {
        people::view(s, k)
    } else if friends_open {
        social::friends_view(s, directory, k)
    } else {
        main(s, account, community, channel, k)
    };
    let mut split = SplitView::new(page);
    if listed && !s.people_cover() {
        split = split.inspector(
            &s.people.pane,
            |s: &mut State| &mut s.people.pane,
            people::view(s, k),
        );
    }
    split
        .sidebar(&s.home.pane, |s: &mut State| &mut s.home.pane, side)
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .main_min_width(PAGE_MIN)
        .sidebar_toggle(SidebarToggle::new().labels("Mostrar a lista", "Esconder a lista"))
        .sidebar_peek(SidebarPeek::new().toggle_delay(NO_HOVER))
        .reduced_motion(cx.is_reduced_motion())
        .region_labels("Comunidades e canais", "Quem está aqui")
        .grip_labels(
            "Mudar a largura da lista",
            "Mudar a largura da lista de pessoas",
        )
        .build(k)
}

fn rail(s: &State, directory: &Directory, open: Option<&Community>, k: &Kit) -> El {
    let mut h = DefaultHasher::new();
    s.prefs.now.hash(&mut h);
    open.map(|c| c.id.as_str()).hash(&mut h);
    s.unread(&directory.direct).hash(&mut h);
    for c in &directory.communities {
        c.id.hash(&mut h);
        c.name.hash(&mut h);
        c.icon.hash(&mut h);
        c.available.hash(&mut h);
        s.unread(&c.channels).hash(&mut h);
        s.avatars
            .version(avatars::community_asset(c).as_ref())
            .hash(&mut h);
    }
    memo("rail", h.finish(), || {
        let direct = tile(
            "direct",
            "Mensagens diretas",
            open.is_none(),
            true,
            s.unread(&directory.direct),
            None,
            None,
            k,
        );
        let tiles = directory.communities.iter().map(|c| {
            let name = place_name(Some(c));
            let selected = open.is_some_and(|open| open.id == c.id);
            tile(
                &format!("community-{}", c.id),
                name,
                selected,
                c.available,
                s.unread(&c.channels),
                Some(c.id.clone()),
                avatars::tile_icon(s, c, k),
                k,
            )
            .on_secondary_press({
                let id = c.id.clone();
                move |s: &mut State, _, _| s.open_loudness(&id, None)
            })
        });
        let join_invite = col()
            .key("join-invite")
            .w(TILE)
            .h(TILE)
            .shrink_by(0.0)
            .center()
            .radius(k.radius.md)
            .fill(k.c.bg_base)
            .border(1.0, k.c.border_base)
            .role("listitem")
            .label("Usar convite de servidor")
            .help("Usar convite de servidor")
            .focusable(true)
            .focus_ring(2.0, 2.0, k.c.border_focus)
            .on_press(|s: &mut State, tx: &mut Tx| s.open_invite_modal(tx))
            .child(text("+").font(k.ty.body_medium).color(k.c.text_base));
        col()
            .w(RAIL)
            .h_full()
            .shrink_by(0.0)
            .scroll(ScrollSpec::default())
            .role("list")
            .label("Comunidades")
            .focus_group()
            .items_center()
            .gap(8.0)
            .py(8.0)
            .child(direct)
            .children(tiles)
            .child(join_invite)
    })
}

#[allow(clippy::too_many_arguments)]
fn tile(
    key: &str,
    name: &str,
    selected: bool,
    available: bool,
    (unread, mentions): (bool, u64),
    place: Option<String>,
    picture: Option<El>,
    k: &Kit,
) -> El {
    let letters = if place.is_some() {
        initials(name)
    } else {
        "@".into()
    };
    let mut label = name.to_owned();
    if !available {
        label.push_str(", fora do ar");
    }
    match mentions {
        0 if unread => label.push_str(", não lida"),
        0 => {}
        1 => label.push_str(", 1 menção"),
        _ => label.push_str(&format!(", {mentions} menções")),
    }
    let has_picture = picture.is_some();
    let (fill, ink) = if selected && !has_picture {
        (k.c.text_base, k.c.bg_base)
    } else {
        (k.c.bg_base, k.c.text_base)
    };
    let border = if selected && has_picture {
        (2.0, k.c.text_base)
    } else {
        (1.0, k.c.border_base)
    };
    let content = picture.unwrap_or_else(|| text(letters).font(k.ty.ui_medium).color(ink));
    let tile = col()
        .key(key.to_owned())
        .w(TILE)
        .h(TILE)
        .shrink_by(0.0)
        .center()
        .radius(k.radius.md)
        .fill(fill)
        .border(border.0, border.1)
        .opacity(if available { 1.0 } else { 0.5 })
        .role("listitem")
        .a11y_selected(selected)
        .label(label.clone())
        .help(label)
        .focusable(true)
        .focus_ring(2.0, 2.0, k.c.border_focus)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if place.is_some() {
                s.social.friends_open = false;
            }
            s.home.go_to(place.clone());
            s.follow_home(tx);
        })
        .child(content);
    let mark = if mentions > 0 {
        row()
            .h(16.0)
            .min_w(16.0)
            .px(4.0)
            .center()
            .radius(8.0)
            .fill(k.c.bg_accent)
            .child(
                text(count(mentions))
                    .font(k.ty.small_medium)
                    .color(k.c.white),
            )
    } else if unread {
        row().w(10.0).h(10.0).radius(5.0).fill(k.c.bg_accent)
    } else {
        return tile;
    };
    // In the corner, over the edge.
    tile.child(
        mark.key("mark")
            .pin(None, Some(-4.0), Some(-4.0), None)
            .a11y_hidden(),
    )
}

fn channels(
    s: &State,
    account: &Account,
    directory: &Directory,
    community: Option<&Community>,
    open: Option<&Channel>,
    online: bool,
    k: &Kit,
) -> El {
    let list = community.map_or(&directory.direct, |c| &c.channels);
    let friends_open = community.is_none() && s.social.friends_open;
    let incoming = social::pending_incoming(directory);
    let mut h = DefaultHasher::new();
    s.prefs.now.hash(&mut h);
    community.map(|c| (&c.id, &c.name)).hash(&mut h);
    open.map(|c| c.id.as_str()).hash(&mut h);
    friends_open.hash(&mut h);
    incoming.hash(&mut h);
    online.hash(&mut h);
    account.user.display_name().hash(&mut h);
    s.status().hash(&mut h);
    s.avatars
        .version(avatars::account_asset(&account.user).as_ref())
        .hash(&mut h);
    for ch in list {
        ch.id.hash(&mut h);
        ch.kind.hash(&mut h);
        ch.name.hash(&mut h);
        ch.url.hash(&mut h);
        ch.people.hash(&mut h);
        s.unread([ch]).hash(&mut h);
        s.is_muted(community.map_or("", |c| &c.id), ch).hash(&mut h);
        if community.is_none() && ch.kind != NOTES && ch.people.len() == 1 {
            s.avatars
                .version(avatars::person_asset(&ch.people[0]).as_ref())
                .hash(&mut h);
        }
    }
    memo("sidebar", h.finish(), || {
        let mut side = Sidebar::new().label("Canais").header(
            SidebarHeader::new(place_name(community))
                .build(k)
                .key("place"),
        );
        if community.is_none() {
            let mut friends = SidebarRow::new("Amigos")
                .selected(friends_open)
                .on_select(|s: &mut State, tx: &mut Tx| s.open_friends(tx));
            if incoming > 0 {
                friends = friends.badge(count(incoming));
            }
            side = side.child(friends.build(k).key("friends-row"));
        }
        for channel in list {
            let name = channel_name(channel, community.is_some());
            side = side.child(if channel.kind == CATEGORY {
                SidebarHeader::new(name)
                    .build(k)
                    .key(format!("category-{}", channel.id))
            } else {
                let (id, url) = (channel.id.clone(), channel.url.clone());
                let place = community.map(|c| c.id.clone());
                let link = channel.kind == LINK;
                let mut item = SidebarRow::new(name.clone())
                    .selected(!friends_open && open.is_some_and(|open| open.id == channel.id))
                    .on_select(move |s: &mut State, tx: &mut Tx| {
                        if !link {
                            s.social.friends_open = false;
                            s.home.open(place.clone(), id.clone());
                            s.follow_home(tx);
                        } else if url.starts_with("https://") || url.starts_with("http://") {
                            let _ = tx.open_url(&url);
                        }
                    });
                if community.is_none() && channel.kind != NOTES {
                    let asset = (channel.people.len() == 1)
                        .then(|| avatars::person_asset(&channel.people[0]))
                        .flatten();
                    item = item.avatar(avatars::face(s, asset, &name, 16.0, k));
                }
                if channel.kind == VOICE {
                    item = item.detail("voz");
                } else if link {
                    item = item.detail("link");
                }
                let at = community.map_or("", |c| &c.id).to_owned();
                if s.is_muted(&at, channel) {
                    item = item.detail("silenciado");
                }
                let (unread, mentions) = s.unread([channel]);
                if mentions > 0 {
                    item = item.badge(count(mentions));
                } else if unread {
                    item = item.status(RowStatus::Unread);
                }
                if unread {
                    item = item.title_style(k.ty.ui_medium);
                }
                let item = item
                    .build(k)
                    .key(format!("channel-{}", channel.id))
                    .focus_ring(2.0, -2.0, k.c.border_focus);
                let muted = channel.id.clone();
                let item = if link {
                    item
                } else {
                    item.on_secondary_press(move |s: &mut State, _, _| {
                        s.open_loudness(&at, Some(muted.clone()));
                    })
                };
                // The arrow keys open what they land on, which must not start the browser.
                if link { item.no_focus_follows() } else { item }
            });
        }
        if !online {
            side = side.footer(login::busy("Reconectando…", k).key("reconnecting"));
        }
        let own_seed = ProfileSeed {
            user_id: account.user.id.clone(),
            community: community.map(|c| c.id.clone()),
            name: account.user.display_name().to_owned(),
            username: Some(account.user.username.clone()),
            avatar: avatars::account_asset(&account.user),
            status: Some(if online { "online" } else { "offline" }.into()),
            color: s.role_color(&account.user.id),
            focus_return: Some("account-profile".into()),
        };
        side.footer(
            row()
                .key("account")
                .w_full()
                .items_center()
                .gap(8.0)
                .pl(8.0)
                .child(
                    row()
                        .key("account-profile")
                        .grow(1.0)
                        .min_w(0.0)
                        .items_center()
                        .gap(8.0)
                        .radius(k.radius.sm)
                        .focusable(true)
                        .focus_ring(2.0, 0.0, k.c.border_focus)
                        .label(format!("Abrir perfil de {}", account.user.display_name()))
                        .on_press(move |s: &mut State, _: &mut Tx| s.open_profile(own_seed.clone()))
                        .child(avatars::face(
                            s,
                            avatars::account_asset(&account.user),
                            account.user.display_name(),
                            24.0,
                            k,
                        ))
                        .child(
                            text(account.user.display_name().to_owned())
                                .key("name")
                                .font(k.ty.ui)
                                .color(k.c.text_muted)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        ),
                )
                .children(s.status().map(|status| status_dot(status, k)))
                .child(settings::button(k))
                .child(
                    Button::new("Sair")
                        .variant(ButtonVariant::Ghost)
                        .on_press(|s: &mut State, tx: &mut Tx| s.on(Event::SignOut, tx))
                        .build(k)
                        .key("sign-out"),
                ),
        )
        .build(k)
    })
}

/// Whether the app can show what is in this channel.
pub fn can_open(channel: &Channel) -> bool {
    !matches!(channel.kind, CATEGORY | VOICE | LINK)
}

fn main(
    s: &State,
    account: &Account,
    community: Option<&Community>,
    channel: Option<&Channel>,
    k: &Kit,
) -> El {
    if community.is_none_or(|c| c.available)
        && let Some(channel) = channel
        && let Some(chat) = &s.chat
        && chat.channel == channel.id
    {
        let name = channel_name(channel, community.is_some());
        let page = chat::view(s, chat, name, k);
        if account.saved {
            return page;
        }
        return col()
            .key("saved-page")
            .w_full()
            .h_full()
            .child(login::unsaved(k))
            .child(page.grow(1.0).min_h(0.0));
    }
    let message = match (community, channel) {
        (Some(c), _) if !c.available => "Esta comunidade está fora do ar. Ela volta sozinha.",
        (_, Some(_)) => "O fluxer-red ainda não toca canais de voz.",
        (Some(c), None) if c.channels.is_empty() => "Você não vê nenhum canal nesta comunidade.",
        (Some(_), None) => "Escolha um canal.",
        (None, None) => "Escolha uma conversa.",
    };
    let mut page = col()
        .key("page")
        .w_full()
        .h_full()
        .center()
        .padding(24.0)
        .gap(16.0)
        .child(
            text(message)
                .key("message")
                .font(k.ty.body)
                .color(k.c.text_muted)
                .wrap(),
        );
    if !account.saved {
        page = page.child(login::unsaved(k));
    }
    page
}

fn place_name(community: Option<&Community>) -> &str {
    match community {
        None => "Mensagens diretas",
        Some(c) if c.name.is_empty() => "Comunidade sem nome",
        Some(c) => &c.name,
    }
}

pub fn channel_name(channel: &Channel, in_community: bool) -> String {
    if matches!(channel.kind, 10..=12) {
        return format!("    ↳ {}", channel.name);
    }
    if !channel.name.is_empty() {
        let hash = in_community && !matches!(channel.kind, CATEGORY | VOICE | LINK);
        return format!("{}{}", if hash { "# " } else { "" }, channel.name);
    }
    let people: Vec<&str> = channel
        .people
        .iter()
        .map(|p| p.name.as_str())
        .filter(|name| !name.is_empty())
        .collect();
    match channel.kind {
        NOTES => "Notas pessoais".into(),
        _ if !people.is_empty() => people.join(", "),
        GROUP => "Grupo sem nome".into(),
        _ if in_community => "Canal sem nome".into(),
        _ => "Pessoa desconhecida".into(),
    }
}

/// The first letters of up to two words.
pub fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

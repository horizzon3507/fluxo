use fluxer_red_net::{
    Ask, Asset, Channel, Community, Directory, Message, NetError, Own, Page, Person, Relationship,
    RoomNews, Secret, User,
};
use jiff::tz::TimeZone;
use rune::{
    AppSpec, Cx, El, KeyEvent, QuitCleanup, Tx,
    machine::{Attempt, Seq},
};
use rune_kit::{CopyButtonState, Kit, shell::is_sidebar_toggle};

use crate::{
    alerts::Alerts,
    avatars::{self, Avatars},
    chat::{self, Chat, RecentChats, find_channel},
    compose::{self, Desk},
    home::{self, Home},
    login,
    people::{self, People},
    pictures::{self, Pictures},
    prefs::{Density, FontSize, Store},
    profile::{self, ProfileCard},
    service::{Service, Write},
    session::{Account, Answer, Effect, Event, Link, Problem, Session},
    settings::{self, Settings, Tab},
    social::{self, Social},
};

pub struct State {
    pub session: Session,
    pub home: Home,
    /// The open channel, if there is one with messages.
    pub chat: Option<Chat>,
    /// Recently visited channels kept in memory for instant reopening.
    pub recent: RecentChats,
    pub desk: Desk,
    pub people: People,
    pub alerts: Alerts,
    pub pictures: Pictures,
    pub avatars: Avatars,
    pub pins: crate::pins::Pins,
    pub search: crate::search::Search,
    pub favorites: crate::favorites::Favorites,
    pub autocomplete: crate::autocomplete::Autocomplete,
    pub profile: Option<ProfileCard>,
    pub social: Social,
    pub zone: TimeZone,
    pub prefs: Store,
    pub settings: Settings,
    /// The account as every client sees it, once the live connection said it.
    pub own: Option<Own>,
    pub copied: CopyButtonState,
    seq: Seq,
    /// Not there in tests and headless runs, which never use the network.
    pub service: Option<Service>,
}

impl State {
    pub fn new() -> Self {
        Self {
            session: Session::SignedOut { problem: None },
            home: Home::new(),
            chat: None,
            recent: RecentChats::default(),
            desk: Desk::default(),
            people: People::new(),
            alerts: Alerts::default(),
            pictures: Pictures::default(),
            avatars: Avatars::default(),
            pins: crate::pins::Pins::default(),
            search: Default::default(),
            favorites: Default::default(),
            autocomplete: crate::autocomplete::Autocomplete::default(),
            profile: None,
            social: Social::default(),
            zone: TimeZone::system(),
            prefs: Store::loaded(),
            settings: Settings::default(),
            own: None,
            copied: CopyButtonState::new(),
            seq: Seq::new(),
            service: None,
        }
    }

    pub fn connect(&mut self, service: Service, tx: &mut Tx) {
        self.service = Some(service);
        self.on(Event::Launch, tx);
    }

    pub fn quit(&mut self, cleanup: QuitCleanup) {
        if let Some(service) = &mut self.service {
            service.shut_down(move || cleanup.finish());
        }
    }

    pub fn on(&mut self, event: Event, tx: &mut Tx) {
        if let Event::Answer(attempt, Answer::Members(list)) = event {
            if self.is_current(attempt) {
                self.people.on(list);
                self.show_avatars();
            }
            return;
        }
        if let Event::Answer(attempt, Answer::Own(own)) = event {
            if self.is_current(attempt) {
                self.on_own(*own);
            }
            return;
        }
        if let Event::Answer(attempt, Answer::Changed(change, result)) = event {
            if self.is_current(attempt) {
                self.on_changed(&change, result);
            }
            return;
        }
        if let (Event::Answer(_, Answer::Down), Some(chat)) = (&event, &mut self.chat) {
            chat.fresh = false;
            chat.covers = None;
        }
        if let Event::Answer(attempt, Answer::Live(new_dir)) = &event
            && let Session::SignedIn {
                attempt: a,
                link: Link::Live(old_dir) | Link::Lost(old_dir),
                ..
            } = &self.session
            && *a == *attempt
            && let Some(old_community) = self.home.community(old_dir)
            && let Some(new_community) = new_dir
                .communities
                .iter()
                .find(|c| c.id == old_community.id)
        {
            self.people.sync_colors(old_community, new_community);
        }
        let effects = self.session.step(&mut self.seq, event);
        if !matches!(self.session, Session::SignedIn { .. }) {
            self.home.forget();
            self.recent.clear();
            self.desk = Desk::default();
            self.people.forget();
            self.alerts.forget();
            self.avatars.forget();
            self.settings = Settings::default();
            self.own = None;
            self.pins.clear();
            self.search.close();
            self.favorites.close();
            self.autocomplete.reset();
            self.profile = None;
            self.social.forget();
        }
        for effect in effects {
            if let Effect::Open(page) = &effect {
                // The page is also on the screen, to copy, if no browser opens.
                let _ = tx.open_url_redacted(page);
                continue;
            }
            let Some(service) = &mut self.service else {
                continue;
            };
            match effect {
                Effect::Restore(attempt) => service.restore(attempt),
                Effect::SignIn(attempt) => service.sign_in(attempt),
                Effect::Cancel => service.cancel(),
                Effect::Follow(attempt, token) => service.follow(attempt, token),
                Effect::SignOut(token) => service.sign_out(token),
                Effect::Open(_) => {}
            }
        }
        self.apply_pending_social(tx);
        self.follow_home(tx);
        self.note_covered();
        self.mark_read();
        self.drop_read_notices();
    }

    fn is_current(&self, attempt: Attempt) -> bool {
        matches!(&self.session, Session::SignedIn { attempt: a, .. } if *a == attempt)
    }

    pub fn directory(&self) -> Option<&Directory> {
        match &self.session {
            Session::SignedIn {
                link: Link::Live(directory) | Link::Lost(directory),
                ..
            } => Some(directory),
            _ => None,
        }
    }

    /// Opens the messages of the channel on the screen, or closes them if there is none.
    pub fn follow_home(&mut self, tx: &mut Tx) {
        self.follow_people(tx);
        self.show_avatars();
        if let (Some(service), Some(_)) = (&self.service, self.directory()) {
            service.watch(self.focus());
        }
        let open = self
            .directory()
            .and_then(|directory| self.home.channel(directory))
            .filter(|channel| home::can_open(channel))
            .map(|channel| channel.id.clone());
        if self.chat.as_ref().map(|chat| &chat.channel) == open.as_ref() {
            return;
        }
        // The messages of one channel must not fade out under the name of another.
        tx.instant();
        self.pictures.forget();
        self.pins.clear();
        self.search.close();
        self.autocomplete.reset();
        let Session::SignedIn { account, .. } = &self.session else {
            self.chat = None;
            if let Some(service) = &mut self.service {
                service.close_room();
            }
            return;
        };
        let (token, me) = (account.token.clone(), account.user.id.clone());
        let cached = open
            .as_deref()
            .and_then(|channel| self.recent.take(channel));
        if let Some(previous) = self.chat.take() {
            self.recent.save(previous);
        }
        self.chat = open.map(|channel| {
            let attempt = self.seq.next();
            match cached {
                Some(cached) => Chat::from_cached(attempt, channel, cached),
                None => Chat::new(attempt, channel),
            }
        });
        if let Some(chat) = &self.chat {
            self.desk.open(&chat.channel);
            // Coming back to a channel reads it again, even if another session made it unread.
            self.alerts.reopen(&chat.channel);
        }
        self.apply_pending();
        self.show_pictures();
        self.note_covered();
        self.show_avatars();
        match (&mut self.service, &self.chat) {
            (Some(service), Some(chat)) => {
                service.open_room(chat.attempt, chat.channel.clone(), token, me);
            }
            (Some(service), None) => service.close_room(),
            _ => {}
        }
    }

    pub fn on_room(&mut self, attempt: Attempt, news: RoomNews, tx: &mut Tx) {
        let online = self.online();
        if let Some(chat) = &mut self.chat
            && chat.attempt == attempt
        {
            if let RoomNews::Typing(person) = news {
                self.on_typing(person, tx);
                return;
            }
            if let (RoomNews::Page(new), Some(old)) = (&news, chat.page())
                && let Some(last) = new.messages.last()
                && old.messages.last().is_none_or(|m| m.id != last.id)
            {
                self.desk.typing.sent(&last.author.id);
            }
            if online && matches!(news, RoomNews::Page(_)) {
                chat.fresh = true;
            }
            if chat.page().is_none() {
                tx.instant();
            } else if matches!(news, RoomNews::Older(_)) {
                // Rows that grew in would push the ones below out of the screen for a moment.
                tx.instant();
                if let Some(message) = chat.reading_place() {
                    tx.keep_on_screen(message);
                }
            }
            chat.on(news);
            if let Some(target) = self
                .chat
                .as_ref()
                .and_then(|chat| chat.pending_jump.clone())
            {
                let (present, more) = self
                    .chat
                    .as_ref()
                    .and_then(|chat| chat.page())
                    .map_or((false, false), |page| {
                        (page.messages.iter().any(|m| m.id == target), page.more)
                    });
                if present {
                    self.jump_to_message(&target, tx);
                } else if more {
                    self.ask_older(false);
                } else if let Some(chat) = &mut self.chat {
                    chat.pending_jump = None;
                }
            }
            self.confirm_sent();
            self.apply_pending();
            self.show_pictures();
            self.show_avatars();
            self.mark_read();
        }
    }

    pub fn ask(&self, ask: Ask) {
        if let Some(service) = &self.service {
            service.ask_room(ask);
        }
    }

    pub fn write(&mut self, channel: String, write: Write) {
        if let (Some(service), Session::SignedIn { account, .. }) =
            (&mut self.service, &self.session)
        {
            service.write(account.token.clone(), channel, write);
        }
    }

    pub fn tell_typing(&self, channel: String) {
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.tell_typing(account.token.clone(), channel);
        }
    }

    pub fn go_to_channel(&mut self, id: &str, tx: &mut Tx) {
        let found = self
            .directory()
            .and_then(|directory| find_channel(directory, id));
        if let Some((community, _)) = found {
            let community = community.map(str::to_owned);
            self.social.friends_open = false;
            self.home.open(community, id.to_owned());
            self.follow_home(tx);
        }
    }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    cx.press_on_return();
    let prefs = s.prefs.now;
    let k = Kit::neutral(prefs.theme.is_dark(cx.system_dark())).with_text_scale(prefs.font.scale());
    if let Session::SignedIn { account, link, .. } = &s.session
        && let Link::Live(directory) | Link::Lost(directory) = link
    {
        let online = matches!(link, Link::Live(_));
        let page = home::view(s, account, directory, online, &k, cx);
        let mut layer = Vec::new();
        compose::overlays(s, &k, &mut layer);
        pictures::overlay(s, &k, cx, &mut layer);
        crate::pins::overlay(s, &k, &mut layer);
        crate::search::overlay(s, &k, &mut layer);
        crate::favorites::overlay(s, &k, &mut layer);
        settings::overlay(s, &k, &mut layer);
        profile::overlays(s, &k, &mut layer);
        social::overlays(s, &k, &mut layer);
        return rune_kit::root(page, layer);
    }
    login::view(s, &k)
}

fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.is_command('f') && s.chat.is_some() && s.settings.open.is_none() {
        s.favorites.close();
        s.search.open = true;
        return true;
    }
    if settings::is_shortcut(key) && s.directory().is_some() {
        s.close_lightbox();
        s.close_pins();
        s.search.close();
        s.favorites.close();
        s.open_settings();
        return true;
    }
    if key.key == rune::Key::Escape
        && (s.favorites.close() || s.search.close() || s.close_lightbox() || s.close_pins())
    {
        return true;
    }
    let hit = is_sidebar_toggle(key);
    if hit {
        s.home.toggle_list();
    }
    hit
}

pub fn spec() -> AppSpec<State> {
    AppSpec::<State> {
        min_size: Some((360.0, 480.0)),
        on_key: Some(on_key),
        poll: Some(|s, clock, _| {
            let typing = s.poll_typing(clock);
            let people = s.people.poll(clock);
            let highlight = s.poll_highlight(clock);
            s.copied.poll(clock) || typing || people || highlight
        }),
        scenes: &[
            ("signed-out", |_| {}),
            ("restoring", |s| {
                s.session = Session::Restoring {
                    attempt: s.seq.next(),
                }
            }),
            ("unconfirmed", |s| s.session = Session::Unconfirmed),
            ("starting", |s| {
                s.session = Session::Starting {
                    attempt: s.seq.next(),
                }
            }),
            ("waiting", |s| {
                s.session = Session::Waiting {
                    attempt: s.seq.next(),
                    code: "K7P2QX-9M4TRB".into(),
                    page: "https://fluxer.com/login".into(),
                }
            }),
            ("offline", |s| failed(s, Problem::Offline)),
            ("denied", |s| failed(s, Problem::Denied)),
            ("expired", |s| failed(s, Problem::Expired)),
            ("blocked", |s| failed(s, Problem::Blocked)),
            ("revoked", |s| failed(s, Problem::Revoked)),
            ("server-error", |s| failed(s, Problem::Server)),
            ("signed-in", |s| {
                signed_in(s, "Marina", true, Link::Live(directory()))
            }),
            ("community", |s| {
                signed_in(s, "Marina", true, Link::Live(directory()));
                s.home.go_to(Some("10".into()));
                s.home.open(Some("10".into()), "102".into());
            }),
            ("chat", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
            }),
            ("chat-files", |s| {
                in_channel(s);
                let message = pictures::sample(s);
                s.chat = Some(sample_chat(vec![message]));
            }),
            ("chat-lightbox", |s| {
                in_channel(s);
                pictures::sample_lightbox(s);
            }),
            ("chat-thread", |s| {
                in_channel(s);
                s.home.open(Some("10".into()), "106".into());
                s.desk.open("106");
                let mut thread = sample_chat(vec![
                    chat::sample("3", "Já conferiram a nova versão do projeto?"),
                    chat::sample("4", "Vou revisar a busca agora."),
                ]);
                thread.channel = "106".into();
                s.chat = Some(thread);
            }),
            ("chat-favorites", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                crate::favorites::sample_scene(s);
            }),
            ("chat-search", |s| {
                in_channel(s);
                crate::search::sample_scene(s);
            }),
            ("chat-pins", |s| {
                in_channel(s);
                crate::pins::sample_scene(s);
            }),
            ("chat-autocomplete", |s| {
                in_channel(s);
                crate::autocomplete::sample_scene(s);
            }),
            ("chat-mine", |s| {
                in_channel(s);
                let mut messages = chat::samples();
                messages.push(chat::sample_of("1", "Marina", "5", "Minha **mensagem**"));
                s.chat = Some(sample_chat(messages));
            }),
            ("chat-writing", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample(s);
            }),
            ("chat-rich", |s| {
                in_channel(s);
                crate::embeds::sample_scene(s);
            }),
            ("chat-attaching", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_files(s);
            }),
            ("chat-sending", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_sending(s);
            }),
            ("chat-reacting", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_reactions(s);
            }),
            ("chat-typing", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_typing(s);
            }),
            ("chat-people", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                people::sample(s, false);
            }),
            ("people-narrow", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                people::sample(s, true);
            }),
            ("profile", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                people::sample(s, false);
                profile::sample(s);
            }),
            ("friends", |s| {
                signed_in(s, "Marina", true, Link::Live(directory()));
                s.social.friends_open = true;
            }),
            ("invite", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                social::sample_invite(s);
            }),
            ("chat-deleting", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_deletion(s);
            }),
            ("chat-readonly", |s| {
                signed_in(s, "Marina", true, Link::Live(directory()));
                s.home.open(Some("10".into()), "100".into());
                s.desk.open("100");
                let mut chat = Chat::new(Attempt(0), "100".into());
                chat.on(RoomNews::Page(Page {
                    messages: chat::samples(),
                    more: false,
                }));
                s.chat = Some(chat);
            }),
            ("chat-moderator", |s| {
                let mut places = directory();
                places.communities[0].channels[2].can_delete = true;
                signed_in(s, "Marina", true, Link::Live(places));
                s.home.open(Some("10".into()), "102".into());
                s.desk.open("102");
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_menu(s, "3");
            }),
            ("chat-reactors", |s| {
                let mut places = directory();
                places.communities[0].channels[2].can_delete = true;
                signed_in(s, "Marina", true, Link::Live(places));
                s.home.open(Some("10".into()), "102".into());
                s.desk.open("102");
                s.chat = Some(sample_chat(chat::samples()));
                compose::sample_reactors(
                    s,
                    "3",
                    fluxer_red_net::Emoji {
                        name: "🎉".into(),
                        id: String::new(),
                    },
                    vec![
                        Person {
                            id: "1".into(),
                            name: "Marina".into(),
                            avatar: "ava-marina".into(),
                        },
                        Person {
                            id: "2".into(),
                            name: "Bia".into(),
                            avatar: "ava-bia".into(),
                        },
                    ],
                );
            }),
            ("unread", |s| {
                let mut places = directory();
                let channels = &mut places.communities[0].channels;
                channels[0].unread = true;
                (channels[3].unread, channels[3].mentions) = (true, 3);
                places.communities[2].channels = vec![Channel {
                    unread: true,
                    ..channels[2].clone()
                }];
                (places.direct[1].unread, places.direct[1].mentions) = (true, 120);
                signed_in(s, "Marina", true, Link::Live(places));
                s.home.open(Some("10".into()), "102".into());
                s.chat = Some(sample_chat(chat::samples()));
            }),
            ("settings", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                s.settings.open = Some(Tab::Look);
            }),
            ("settings-notices", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                s.settings.open = Some(Tab::Notices);
            }),
            ("settings-profile", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                s.on_own(settings::profile::sample());
                s.settings.open = Some(Tab::Profile);
            }),
            ("settings-community", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                s.on_own(settings::profile::sample());
                s.open_tab(Tab::Community);
            }),
            ("chat-compact", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                s.prefs.change(|p| p.density = Density::Compact);
            }),
            ("chat-large-font", |s| {
                in_channel(s);
                s.chat = Some(sample_chat(chat::samples()));
                s.prefs.change(|p| p.font = FontSize::Huge);
            }),
            ("chat-loading", |s| {
                in_channel(s);
                s.chat = Some(Chat::new(s.seq.next(), "102".into()));
            }),
            ("chat-failed", |s| {
                in_channel(s);
                let mut chat = Chat::new(s.seq.next(), "102".into());
                chat.on(RoomNews::Failed(NetError::Unreachable(String::new())));
                s.chat = Some(chat);
            }),
            ("chat-stale", |s| {
                in_channel(s);
                let mut chat = sample_chat(chat::samples());
                chat.on(RoomNews::Failed(NetError::Unreachable(String::new())));
                s.chat = Some(chat);
            }),
            ("connecting", |s| {
                signed_in(s, "Marina", true, Link::Connecting)
            }),
            ("reconnecting", |s| {
                signed_in(s, "Marina", true, Link::Lost(directory()))
            }),
            ("outdated", |s| signed_in(s, "Marina", true, Link::Outdated)),
            ("signed-in-unsaved", |s| {
                signed_in(
                    s,
                    "Maria Antonieta de Albuquerque Cavalcanti",
                    false,
                    Link::Live(directory()),
                )
            }),
        ],
        ..AppSpec::new("fluxer-red", (1080.0, 720.0), State::new, view)
    }
}

fn in_channel(s: &mut State) {
    signed_in(s, "Marina", true, Link::Live(directory()));
    s.home.open(Some("10".into()), "102".into());
    s.desk.open("102");
}

pub fn sample_chat(messages: Vec<Message>) -> Chat {
    let mut chat = Chat::new(Attempt(0), "102".into());
    chat.on(RoomNews::Page(Page {
        messages,
        more: false,
    }));
    chat
}

fn failed(s: &mut State, problem: Problem) {
    s.session = Session::SignedOut {
        problem: Some(problem),
    };
}

fn signed_in(s: &mut State, name: &str, saved: bool, link: Link) {
    let account = Account {
        user: User {
            id: "1".into(),
            username: "marina".into(),
            global_name: Some(name.into()),
            avatar: Some("ava-marina".into()),
        },
        token: Secret::new("scene"),
        saved,
    };
    s.session = Session::SignedIn {
        attempt: s.seq.next(),
        account,
        link,
    };
    s.avatars.put(
        Asset::Icon {
            community: "10".into(),
            hash: "ico-fluxer".into(),
        },
        avatars::sample_image([0xC8, 0x3E, 0x4D], [0x7A, 0x1F, 0x3D]),
    );
    s.avatars.put(
        Asset::Avatar {
            user: "1".into(),
            hash: "ava-marina".into(),
        },
        avatars::sample_image([0xE0, 0x6C, 0x75], [0xB3, 0x42, 0x5C]),
    );
    s.avatars.put(
        Asset::Avatar {
            user: "2".into(),
            hash: "ava-bia".into(),
        },
        avatars::sample_image([0x61, 0xAF, 0xEF], [0x3B, 0x6F, 0xC4]),
    );
    s.avatars.put(
        Asset::Emoji {
            id: "9".into(),
            animated: false,
        },
        avatars::sample_image([0xE5, 0xC0, 0x7B], [0xD1, 0x9A, 0x66]),
    );
    s.avatars.put(
        Asset::Emoji {
            id: "10".into(),
            animated: false,
        },
        avatars::sample_image([0x98, 0xC3, 0x79], [0x56, 0xB6, 0xC2]),
    );
}

fn directory() -> Directory {
    let channel = |id: &str, kind, name: &str, parent: &str| Channel {
        id: id.into(),
        kind,
        name: name.into(),
        parent: parent.into(),
        url: String::new(),
        people: vec![],
        last: String::new(),
        seen: String::new(),
        unread: false,
        mentions: 0,
        can_write: true,
        can_delete: false,
        can_pin: false,
    };
    let direct = |id: &str, kind, people: &[(&str, &str, &str)]| Channel {
        people: people
            .iter()
            .map(|(uid, name, avatar)| Person {
                id: (*uid).into(),
                name: (*name).into(),
                avatar: (*avatar).into(),
            })
            .collect(),
        ..channel(id, kind, "", "")
    };
    let community =
        |id: &str, name: &str, icon: &str, available, channels, colors, emojis| Community {
            id: id.into(),
            name: name.into(),
            icon: icon.into(),
            available,
            channels,
            colors,
            emojis,
        };
    Directory {
        communities: vec![
            community(
                "10",
                "Fluxer em Português",
                "ico-fluxer",
                true,
                vec![
                    Channel {
                        can_write: false,
                        ..channel("100", 5, "avisos", "")
                    },
                    channel("101", 4, "Conversa", ""),
                    channel("102", 0, "geral", "101"),
                    channel("106", 11, "Revisão do projeto", "102"),
                    channel("103", 0, "ajuda-com-nome-bem-comprido-para-caber", "101"),
                    channel("104", 2, "Sala de voz", "101"),
                    Channel {
                        url: "https://fluxer.com".into(),
                        ..channel("105", 998, "Site do Fluxer", "101")
                    },
                ],
                [
                    ("1".into(), 0xE06C75),
                    ("2".into(), 0x61AFEF),
                    ("5".into(), 0x98C379),
                ]
                .into_iter()
                .collect(),
                vec![
                    fluxer_red_net::ServerEmoji {
                        id: "9".into(),
                        name: "fluxer".into(),
                        animated: false,
                    },
                    fluxer_red_net::ServerEmoji {
                        id: "10".into(),
                        name: "bolo".into(),
                        animated: false,
                    },
                ],
            ),
            community(
                "11",
                "Clube do Livro",
                "",
                false,
                vec![],
                Default::default(),
                vec![],
            ),
            community(
                "12",
                "Rust Brasil",
                "",
                true,
                vec![],
                Default::default(),
                vec![],
            ),
        ],
        direct: vec![
            direct("201", 3, &[("3", "caio", ""), ("4", "Davi", "")]),
            direct("200", 1, &[("2", "Bia", "ava-bia")]),
        ],
        relationships: vec![
            Relationship {
                id: "2".into(),
                kind: Relationship::FRIEND,
                user: Person {
                    id: "2".into(),
                    name: "Bia".into(),
                    avatar: "ava-bia".into(),
                },
            },
            Relationship {
                id: "3".into(),
                kind: Relationship::INCOMING,
                user: Person {
                    id: "3".into(),
                    name: "caio".into(),
                    avatar: String::new(),
                },
            },
            Relationship {
                id: "4".into(),
                kind: Relationship::OUTGOING,
                user: Person {
                    id: "4".into(),
                    name: "Davi".into(),
                    avatar: String::new(),
                },
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, Runtime};

    fn runtime(state: State) -> Runtime<State> {
        let mut rt = Runtime::new(state, view, (360.0, 480.0), Env::new(true, 2.0));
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
    fn a_login_can_start_and_be_cancelled_from_the_screen() {
        let mut rt = runtime(State::new());
        press(&mut rt, "sign-in");
        assert!(matches!(rt.state.session, Session::Starting { .. }));
        press(&mut rt, "cancel");
        assert_eq!(rt.state.session, Session::SignedOut { problem: None });
    }

    #[test]
    fn return_presses_the_focused_button() {
        let mut rt = runtime(State::new());
        for key in [Key::Tab, Key::Enter] {
            rt.key(KeyEvent::from(key));
            rt.frame(1.0 / 60.0);
        }
        assert!(matches!(rt.state.session, Session::Starting { .. }));
    }

    #[test]
    fn every_scene_fits_the_smallest_window() {
        for (name, set) in spec().scenes {
            let mut state = State::new();
            set(&mut state);
            let rt = runtime(state);
            let Some(([x, y, w, h], _)) = rt.presented("card") else {
                let page = rt.presented("page").or_else(|| rt.presented("people"));
                assert!(page.is_some(), "{name}: nothing is drawn");
                continue;
            };
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= 360.0 && y + h <= 480.0,
                "{name}: {x} {y} {w} {h}"
            );
        }
    }

    fn open(rt: &Runtime<State>) -> Option<String> {
        let Session::SignedIn {
            link: Link::Live(directory),
            ..
        } = &rt.state.session
        else {
            return None;
        };
        rt.state.home.channel(directory).map(|c| c.id.clone())
    }

    fn at_home() -> Runtime<State> {
        let mut state = State::new();
        signed_in(&mut state, "Marina", true, Link::Live(directory()));
        let mut rt = Runtime::new(state, view, (1080.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn each_community_remembers_its_channel() {
        let mut rt = at_home();
        press(&mut rt, "channel-200");
        press(&mut rt, "community-10");
        assert_eq!(open(&rt), None);
        press(&mut rt, "channel-102");
        press(&mut rt, "direct");
        assert_eq!(open(&rt).as_deref(), Some("200"));
        press(&mut rt, "community-10");
        assert_eq!(open(&rt).as_deref(), Some("102"));
    }

    #[test]
    fn a_press_opens_the_list_of_a_narrow_window_however_long_the_pointer_rests() {
        for rest in [0, 10, 60] {
            let mut state = State::new();
            signed_in(&mut state, "Marina", true, Link::Live(directory()));
            let mut rt = runtime(state);
            let shown = |rt: &Runtime<State>| {
                rt.presented("rail")
                    .is_some_and(|([x, _, w, _], _)| x + w > 1.0)
            };
            let (x, y) = rt.find("sidebar-toggle").unwrap();
            rt.pointer_move(x, y);
            for _ in 0..rest {
                rt.frame(1.0 / 60.0);
            }
            assert!(!shown(&rt), "{rest}");
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(shown(&rt), "{rest}");
        }
    }

    #[test]
    fn a_channel_that_goes_away_closes() {
        let mut rt = at_home();
        press(&mut rt, "community-10");
        press(&mut rt, "channel-102");
        let mut left = directory();
        left.communities.remove(0);
        if let Session::SignedIn { link, .. } = &mut rt.state.session {
            *link = Link::Live(left);
        }
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("channel-200").is_some());
        assert_eq!(open(&rt), None);
        press(&mut rt, "channel-200");
        assert_eq!(open(&rt).as_deref(), Some("200"));
    }

    #[test]
    fn the_arrow_keys_pass_over_a_link_without_opening_it() {
        let mut rt = at_home();
        press(&mut rt, "community-10");
        press(&mut rt, "channel-104");
        rt.key(KeyEvent::from(Key::Down));
        rt.frame(1.0 / 60.0);
        assert!(rt.take_url_requests().is_empty());
        rt.key(KeyEvent::from(Key::Enter));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.take_url_requests(), ["https://fluxer.com"]);
        assert_eq!(open(&rt).as_deref(), Some("104"));
    }

    #[test]
    fn signing_out_forgets_the_open_places() {
        let mut rt = at_home();
        press(&mut rt, "community-10");
        press(&mut rt, "sign-out");
        assert_eq!(rt.state.session, Session::SignedOut { problem: None });
        signed_in(&mut rt.state, "Bia", true, Link::Live(directory()));
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("channel-200").is_some());
        assert_eq!(open(&rt), None);
    }

    #[test]
    fn a_community_opens_from_the_keyboard() {
        let mut rt = at_home();
        for _ in 0..8 {
            if rt.find("channel-102").is_some() {
                return;
            }
            rt.key(KeyEvent::from(Key::Tab));
            rt.frame(1.0 / 60.0);
            rt.key(KeyEvent::from(Key::Down));
            rt.frame(1.0 / 60.0);
            rt.key(KeyEvent::from(Key::Enter));
            rt.frame(1.0 / 60.0);
        }
        panic!("no community opened");
    }

    /// A channel with messages from `first` to 60 on the screen.
    fn reading(first: usize) -> Runtime<State> {
        let mut state = State::new();
        in_channel(&mut state);
        state.chat = Some(sample_chat(vec![]));
        let mut rt = Runtime::new(state, view, (1080.0, 720.0), Env::new(true, 2.0));
        rt.update(move |s, tx| tell(s, tx, RoomNews::Page(numbered(first))));
        settle(&mut rt);
        rt
    }

    fn tell(s: &mut State, tx: &mut Tx, news: RoomNews) {
        let attempt = s.chat.as_ref().unwrap().attempt;
        s.on_room(attempt, news, tx);
    }

    fn numbered(first: usize) -> Page {
        let messages = (first..=60)
            .map(|i| chat::sample(&i.to_string(), &format!("Mensagem {i}")))
            .collect();
        Page {
            messages,
            more: first > 1,
        }
    }

    fn settle(rt: &mut Runtime<State>) {
        for _ in 0..90 {
            rt.frame(1.0 / 60.0);
        }
    }

    fn at(rt: &Runtime<State>, key: &str) -> f32 {
        rt.find(key).unwrap_or_else(|| panic!("{key} is drawn")).1
    }

    #[test]
    fn a_channel_opens_at_its_end_and_follows_it() {
        let mut rt = reading(1);
        assert!(at(&rt, "60") < 720.0);
        assert!(rt.find("1").is_none());
        rt.update(|s, tx| {
            let mut page = numbered(1);
            page.messages.push(chat::sample("61", "Nova"));
            tell(s, tx, RoomNews::Page(page));
        });
        settle(&mut rt);
        assert!(at(&rt, "61") < 720.0);
        assert!(rt.find("jump").is_none());
    }

    #[test]
    fn older_messages_load_near_the_top_without_moving_the_page() {
        let mut rt = reading(30);
        for _ in 0..40 {
            rt.wheel(700.0, 300.0, 120.0);
            rt.frame(1.0 / 60.0);
        }
        settle(&mut rt);
        assert!(rt.find("jump").is_some());
        let before = at(&rt, "36");
        rt.update(|s, tx| tell(s, tx, RoomNews::Older(numbered(1))));
        rt.frame(1.0 / 60.0);
        assert!((at(&rt, "36") - before).abs() < 1.0);
        settle(&mut rt);
        assert!((at(&rt, "36") - before).abs() < 1.0);
        press(&mut rt, "jump");
        settle(&mut rt);
        assert!(at(&rt, "60") < 720.0);
    }

    #[test]
    fn the_page_stays_still_from_wherever_older_messages_were_asked() {
        for notches in [1, 4, 8, 14, 30] {
            let mut rt = reading(30);
            for _ in 0..notches {
                rt.wheel(700.0, 300.0, 30.0);
                rt.frame(1.0 / 60.0);
            }
            settle(&mut rt);
            let seen: Vec<_> = (31..=60)
                .filter_map(|i| Some((i, rt.find(&i.to_string())?.1)))
                .filter(|(_, y)| (60.0..640.0).contains(y))
                .collect();
            assert!(!seen.is_empty());
            rt.update(|s, tx| tell(s, tx, RoomNews::Older(numbered(1))));
            // The first frame can still miss a row at the bottom.
            rt.frame(1.0 / 60.0);
            for _ in 0..20 {
                rt.frame(1.0 / 60.0);
                for (i, y) in &seen {
                    let now = at(&rt, &i.to_string());
                    let moved = (now - y).abs();
                    assert!(moved < 1.0, "{notches}: {i} went from {y} to {now}");
                }
            }
        }
    }

    #[test]
    fn favorite_opens_thread_and_waits_for_history() {
        let mut rt = reading(1);
        rt.update(|s, _| crate::favorites::sample_scene(s));
        settle(&mut rt);
        press(&mut rt, "search-jump-903");
        let chat = rt.state.chat.as_ref().unwrap();
        assert_eq!(chat.channel, "106");
        assert_eq!(chat.pending_jump.as_deref(), Some("903"));
        rt.update(|s, tx| {
            tell(
                s,
                tx,
                RoomNews::Page(Page {
                    messages: vec![chat::sample("903", "Projeto")],
                    more: false,
                }),
            )
        });
        settle(&mut rt);
        assert!(rt.presented("903").is_some());
        assert!(!rt.state.favorites.open);
    }

    #[test]
    fn search_result_jumps_to_older_page() {
        let mut rt = reading(30);
        rt.update(|s, tx| s.toggle_people(true, tx));
        settle(&mut rt);
        assert!(rt.state.people_cover());
        press(&mut rt, "search-button");
        assert!(rt.state.search.open);
        rt.update(|s, _| {
            s.search
                .receive(s.search.request, Some(crate::search::sample_results()))
        });
        settle(&mut rt);
        press(&mut rt, "search-jump-12");
        assert!(!rt.state.search.open);
        assert!(!rt.state.people_cover());
        assert_eq!(
            rt.state.chat.as_ref().unwrap().pending_jump.as_deref(),
            Some("12")
        );
        rt.update(|s, tx| tell(s, tx, RoomNews::Page(numbered(1))));
        settle(&mut rt);
        assert_eq!(
            rt.state
                .chat
                .as_ref()
                .unwrap()
                .highlighted
                .as_ref()
                .unwrap()
                .0,
            "12"
        );
        assert!(rt.presented("12").is_some());
    }

    #[test]
    fn a_channel_leaves_nothing_behind_when_another_opens() {
        let mut rt = reading(1);
        let (x, y) = rt.find("direct").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.presented("60").is_none());
        press(&mut rt, "channel-200");
        rt.update(|s, tx| {
            let messages = vec![chat::sample("900", "Oi")];
            let page = Page {
                messages,
                more: false,
            };
            tell(s, tx, RoomNews::Page(page));
        });
        settle(&mut rt);
        assert!(rt.presented("900").is_some());
        rt.update(|s, tx| s.go_to_channel("201", tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.presented("900").is_none());
    }

    #[test]
    fn the_page_follows_the_channel_on_the_screen() {
        let mut rt = at_home();
        let channel = |rt: &Runtime<State>| rt.state.chat.as_ref().map(|c| c.channel.clone());
        press(&mut rt, "channel-200");
        assert_eq!(channel(&rt).as_deref(), Some("200"));
        let old = rt.state.chat.as_ref().unwrap().attempt;
        press(&mut rt, "community-10");
        assert_eq!(channel(&rt), None);
        press(&mut rt, "channel-102");
        rt.update(move |s, tx| s.on_room(old, RoomNews::Page(numbered(1)), tx));
        assert!(rt.state.chat.as_ref().unwrap().page().is_none());
        press(&mut rt, "channel-104");
        assert_eq!(channel(&rt), None);
        rt.update(|s, tx| s.go_to_channel("200", tx));
        assert_eq!(channel(&rt).as_deref(), Some("200"));
        press(&mut rt, "sign-out");
        assert_eq!(channel(&rt), None);
    }

    #[test]
    fn a_recent_channel_reopens_without_waiting() {
        let mut rt = reading(1);
        let original_len = rt
            .state
            .chat
            .as_ref()
            .unwrap()
            .page()
            .unwrap()
            .messages
            .len();
        assert!(rt.presented("60").is_some());

        // Switching to another channel caches the previous one.
        rt.update(|s, tx| s.go_to_channel("200", tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.recent.contains("102"));
        assert!(rt.state.chat.as_ref().unwrap().page().is_none());

        // Returning shows the cached messages immediately without waiting for RoomNews::Page.
        rt.update(|s, tx| s.go_to_channel("102", tx));
        rt.frame(1.0 / 60.0);
        let chat = rt.state.chat.as_ref().unwrap();
        assert_eq!(chat.channel, "102");
        assert_eq!(chat.page().unwrap().messages.len(), original_len);
        assert!(!chat.fresh);
        assert!(rt.presented("60").is_some());

        // A later refresh still updates the page and marks it fresh.
        let mut refreshed = numbered(1);
        refreshed.messages.push(chat::sample("61", "Chegou agora"));
        rt.update(move |s, tx| tell(s, tx, RoomNews::Page(refreshed)));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.chat.as_ref().unwrap().fresh);
        assert_eq!(
            rt.state
                .chat
                .as_ref()
                .unwrap()
                .page()
                .unwrap()
                .messages
                .len(),
            original_len + 1
        );
    }

    #[test]
    fn recent_channel_cache_is_bounded_and_cleared_on_sign_out() {
        let mut cache = RecentChats::default();
        let mut seq = Seq::new();
        for i in 0..(chat::RECENT_LIMIT + 3) {
            let mut c = Chat::new(seq.next(), format!("ch-{i}"));
            c.on(RoomNews::Page(Page {
                messages: vec![chat::sample(&i.to_string(), "Oi")],
                more: false,
            }));
            cache.save(c);
        }
        assert_eq!(cache.len(), chat::RECENT_LIMIT);
        assert!(!cache.contains("ch-0"));
        assert!(!cache.contains("ch-2"));
        assert!(cache.contains("ch-3"));
        assert!(cache.contains(&format!("ch-{}", chat::RECENT_LIMIT + 2)));

        let mut rt = reading(1);
        rt.update(|s, tx| s.go_to_channel("200", tx));
        assert!(rt.state.recent.contains("102"));
        press(&mut rt, "sign-out");
        assert_eq!(rt.state.recent.len(), 0);
    }

    #[test]
    fn reopening_oldest_cached_channel_when_full_does_not_evict_it() {
        let mut rt = reading(1);
        // Fill the cache to RECENT_LIMIT with "200" as the oldest entry.
        let mut seq = Seq::new();
        let mut oldest = Chat::new(seq.next(), "200".into());
        oldest.on(RoomNews::Page(Page {
            messages: vec![chat::sample("900", "Antigo")],
            more: false,
        }));
        rt.state.recent.save(oldest);
        for i in 1..chat::RECENT_LIMIT {
            let mut c = Chat::new(seq.next(), format!("fill-{i}"));
            c.on(RoomNews::Page(Page {
                messages: vec![chat::sample(&i.to_string(), "Oi")],
                more: false,
            }));
            rt.state.recent.save(c);
        }
        assert_eq!(rt.state.recent.len(), chat::RECENT_LIMIT);

        // Switching from loaded "102" to the oldest cached channel "200" must restore "200"
        // instead of evicting it when saving "102".
        rt.update(|s, tx| s.go_to_channel("200", tx));
        let chat = rt.state.chat.as_ref().unwrap();
        assert_eq!(chat.channel, "200");
        assert_eq!(chat.page().unwrap().messages[0].id, "900");
        assert!(rt.state.recent.contains("102"));
    }

    #[test]
    fn cached_channel_clears_messages_on_access_denial_and_waits_to_paginate() {
        let mut rt = reading(2);
        rt.update(|s, tx| s.go_to_channel("200", tx));
        rt.update(|s, tx| s.go_to_channel("102", tx));
        assert!(!rt.state.chat.as_ref().unwrap().fresh);

        // Pagination must wait until the fresh room reader has loaded its first page.
        assert!(!rt.state.ask_older_for_test());

        // An access-denial error replaces cached messages with the error state.
        rt.update(|s, tx| {
            tell(
                s,
                tx,
                RoomNews::Failed(fluxer_red_net::NetError::Api {
                    status: 403,
                    code: String::new(),
                    retry_after: None,
                }),
            )
        });
        assert!(rt.state.chat.as_ref().unwrap().page().is_none());
    }
}

//! The messages of the open channel.

use std::ops::Range;

use fluxer_red_net::{
    Ask, Block, BlockKind, Channel, Directory, Message, NetError, Page, Person, Reaction, Reply,
    RoomNews, Run, RunKind,
};
use jiff::Timestamp;
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, machine::Attempt, memo, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::{alerts::compare, app::State, compose, login, message, prefs::Density};

/// How close to the first message the next page starts to load.
const NEAR: usize = 8;
/// How many recently visited channels keep their messages in memory for instant reopen.
pub const RECENT_LIMIT: usize = 16;

/// What is kept of a recently visited channel so returning to it shows messages immediately.
pub struct CachedChat {
    pub page: Page,
    pub revealed: Vec<String>,
}

/// Bounded LRU cache of recently visited channels (most recent at the back).
#[derive(Default)]
pub struct RecentChats {
    entries: Vec<(String, CachedChat)>,
}

impl RecentChats {
    pub fn save(&mut self, chat: Chat) {
        let Loaded::Ready { page, .. } = chat.page else {
            return;
        };
        self.entries.retain(|(id, _)| *id != chat.channel);
        self.entries.push((
            chat.channel,
            CachedChat {
                page,
                revealed: chat.revealed,
            },
        ));
        if self.entries.len() > RECENT_LIMIT {
            let extra = self.entries.len() - RECENT_LIMIT;
            self.entries.drain(..extra);
        }
    }

    pub fn take(&mut self, channel: &str) -> Option<CachedChat> {
        let pos = self.entries.iter().position(|(id, _)| id == channel)?;
        Some(self.entries.remove(pos).1)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn contains(&self, channel: &str) -> bool {
        self.entries.iter().any(|(id, _)| id == channel)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// What the app has of one channel.
pub struct Chat {
    pub attempt: Attempt,
    pub channel: String,
    pub page: Loaded,
    older: Older,
    /// The rows on the screen.
    pub rows: Range<usize>,
    /// The end of the list is on the screen.
    pub at_end: bool,
    /// The page has everything up to now, as far as the app knows.
    pub fresh: bool,
    /// The newest message a fresh page has or had, as it can be deleted. None until a page is asked
    /// for with the connection up.
    pub covers: Option<String>,
    /// Messages with their spoilers open.
    pub revealed: Vec<String>,
    /// Message briefly highlighted after jumping to it from a reply or pin.
    pub highlighted: Option<(String, Option<f64>)>,
    /// Target message ID waiting for older pages to load before jumping.
    pub pending_jump: Option<String>,
}

pub enum Loaded {
    Waiting,
    Ready {
        page: Page,
        /// The last refresh didn't work, so messages can be missing.
        stale: bool,
    },
    Failed(Trouble),
}

/// The messages before the first one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Older {
    Idle,
    Asked,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    /// The account can't read this channel.
    Refused,
    /// The account has to confirm its age first.
    Restricted,
    Server,
}

impl Chat {
    pub fn new(attempt: Attempt, channel: String) -> Self {
        Self {
            attempt,
            channel,
            page: Loaded::Waiting,
            older: Older::Idle,
            rows: 0..0,
            at_end: true,
            fresh: false,
            covers: None,
            revealed: Vec::new(),
            highlighted: None,
            pending_jump: None,
        }
    }

    pub fn from_cached(attempt: Attempt, channel: String, cached: CachedChat) -> Self {
        Self {
            attempt,
            channel,
            page: Loaded::Ready {
                page: cached.page,
                stale: false,
            },
            older: Older::Idle,
            rows: 0..0,
            at_end: true,
            fresh: false,
            covers: None,
            revealed: cached.revealed,
            highlighted: None,
            pending_jump: None,
        }
    }

    pub fn on(&mut self, news: RoomNews) {
        match news {
            RoomNews::Page(page) => {
                if let (Some(covers), Some(last)) = (&mut self.covers, page.messages.last())
                    && compare(&last.id, covers).is_gt()
                {
                    covers.clone_from(&last.id);
                }
                self.page = Loaded::Ready { page, stale: false };
            }
            RoomNews::Older(page) => {
                self.older = Older::Idle;
                let stale = matches!(self.page, Loaded::Ready { stale: true, .. });
                self.page = Loaded::Ready { page, stale };
            }
            // It isn't about the messages.
            RoomNews::Typing(_) => {}
            RoomNews::Failed(error) => {
                eprintln!("fluxer-red: can't read the channel: {error}");
                let t = trouble(&error);
                match &mut self.page {
                    Loaded::Ready { stale, .. }
                        if !matches!(t, Trouble::Refused | Trouble::Restricted) =>
                    {
                        *stale = true;
                    }
                    page => *page = Loaded::Failed(t),
                }
            }
            RoomNews::OlderFailed(error) => {
                eprintln!("fluxer-red: can't read older messages: {error}");
                self.older = Older::Failed;
            }
        }
    }

    /// The message to hold still while older ones come in above. The first one can't be it: it loses
    /// its header when the message before it is from the same person or day.
    pub fn reading_place(&self) -> Option<String> {
        let message = self.page()?.messages.get(self.rows.start.max(1))?;
        Some(message.id.clone())
    }

    pub fn page(&self) -> Option<&Page> {
        match &self.page {
            Loaded::Ready { page, .. } => Some(page),
            _ => None,
        }
    }
}

impl State {
    pub fn ask_older(&mut self, again: bool) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        let ready = chat.older == Older::Idle || (again && chat.older == Older::Failed);
        if !chat.fresh || !ready || !chat.page().is_some_and(|page| page.more) {
            return false;
        }
        chat.older = Older::Asked;
        self.ask(Ask::Older);
        true
    }

    #[cfg(test)]
    pub fn ask_older_for_test(&mut self) -> bool {
        self.ask_older(false)
    }

    fn refresh_chat(&mut self) {
        if let Some(chat) = &mut self.chat
            && let Loaded::Failed(_) = chat.page
        {
            chat.page = Loaded::Waiting;
        }
        self.ask(Ask::Refresh);
    }

    /// Scrolls to `id` in the open channel and briefly highlights it.
    pub fn jump_to_message(&mut self, id: &str, tx: &mut Tx) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let channel = chat.channel.clone();
        let present = chat
            .page()
            .is_some_and(|page| page.messages.iter().any(|m| m.id == id));
        if present {
            let until = tx.clock() + 1.6;
            chat.highlighted = Some((id.to_owned(), Some(until)));
            chat.pending_jump = None;
            tx.wake_at(until);
            tx.scroll_center_in(format!("chat-{channel}"), id.to_owned());
        } else if matches!(chat.page, Loaded::Waiting) {
            chat.pending_jump = Some(id.to_owned());
        } else if chat.page().is_some_and(|page| page.more) {
            chat.pending_jump = Some(id.to_owned());
            self.ask_older(false);
        }
    }

    pub fn poll_highlight(&mut self, clock: f64) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        if let Some((_, Some(until))) = &chat.highlighted
            && clock >= *until
        {
            chat.highlighted = None;
            return true;
        }
        false
    }
}

/// Whether `id` is currently highlighted from a jump.
pub fn is_highlighted(s: &State, id: &str) -> bool {
    s.chat
        .as_ref()
        .and_then(|chat| chat.highlighted.as_ref())
        .is_some_and(|(target, _)| target == id)
}

fn trouble(error: &NetError) -> Trouble {
    match error {
        NetError::Unreachable(_) => Trouble::Offline,
        NetError::Api { code, .. } if code == "NSFW_CONTENT_AGE_RESTRICTED" => Trouble::Restricted,
        NetError::Api {
            status: 403 | 404, ..
        } => Trouble::Refused,
        _ => Trouble::Server,
    }
}

pub fn view(s: &State, chat: &Chat, name: String, k: &Kit) -> El {
    let page = match &chat.page {
        Loaded::Waiting => {
            return login::busy("Carregando as mensagens…", k)
                .key("page")
                .h_full();
        }
        Loaded::Failed(trouble) => return failed(*trouble, k),
        Loaded::Ready { page, .. } => page,
    };
    let stale = matches!(chat.page, Loaded::Ready { stale: true, .. });
    let today = Timestamp::now().to_zoned_datetime(s.zone.clone()).date();
    let kit = k.clone();
    let field = compose::view(s, chat, &name, k);
    let (id, channel) = (chat.channel.clone(), chat.channel.clone());
    let count = page.messages.len();
    let shortest = match s.prefs.now.density {
        Density::Cozy => 24.0,
        Density::Compact => 20.0,
    } * k.text_scale().min(1.0);
    // The first row says what comes before the first message. The ones on their way are at the end.
    let list = col()
        .key("messages")
        .w_full()
        .role("list")
        .label("Mensagens")
        .py(12.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count + 1 + s.desk.waiting(&chat.channel),
            // The shortest a row gets. A higher guess would build too few of them.
            shortest,
            move |s: &State, i| match messages(s).get(i.wrapping_sub(1)) {
                Some(message) => message.id.as_str().into(),
                None if i > count => match s.desk.waiting_id(&id, i - count - 1) {
                    Some(nonce) => format!("out-{nonce}").into(),
                    None => "out".into(),
                },
                None => "top".into(),
            },
            move |s: &State, i| {
                if i > count {
                    return compose::outgoing(s, &channel, i - count - 1, &kit);
                }
                let list = messages(s);
                let Some(message) = i.checked_sub(1).and_then(|i| list.get(i)) else {
                    return top(s, &name, &kit);
                };
                let before = i.checked_sub(2).and_then(|i| list.get(i));
                message::view(s, message, before, today, &kit)
            },
        )
        .on_visible_rows(|s: &mut State, rows| {
            if let Some(chat) = &mut s.chat {
                chat.rows = rows.clone();
            }
            s.show_pictures();
            s.show_avatars();
            rows.start < NEAR && s.ask_older(false)
        });
    let mut view = col()
        .key("page")
        .w_full()
        .h_full()
        .on_drop_files(|s: &mut State, paths, _| {
            s.desk.over = false;
            s.attach(paths);
        })
        .on_drop_hover(|s: &mut State, over, _| s.desk.over = over && s.can_write())
        .child(
            // Another channel is another list, which opens at its end.
            col()
                .key(format!("chat-{}", chat.channel))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::stick_bottom())
                .on_at_bottom(|s: &mut State, at_end| {
                    if let Some(chat) = &mut s.chat {
                        chat.at_end = at_end;
                    }
                    s.mark_read();
                })
                .child(list),
        );
    if !chat.at_end {
        let id = format!("chat-{}", chat.channel);
        let jump = Button::new("Ir para as mais novas")
            .on_press(move |_: &mut State, tx: &mut Tx| tx.scroll_to_bottom(id.clone()))
            .build(k)
            .key("jump");
        // Below the list, where it covers no message.
        view = view.child(
            row()
                .key("jump-place")
                .w_full()
                .justify_center()
                .py(6.0)
                .child(jump),
        );
    }
    if stale {
        view = view.child(
            row()
                .key("stale")
                .w_full()
                .items_center()
                .gap(12.0)
                .px(16.0)
                .py(6.0)
                .child(
                    text("Não deu para buscar as mensagens mais novas.")
                        .font(k.ty.ui)
                        .color(k.c.text_muted)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(again("refresh", |s| s.refresh_chat(), k)),
        );
    }
    view.children(field)
}

fn messages(s: &State) -> &[Message] {
    let page = s.chat.as_ref().and_then(Chat::page);
    page.map_or(&[], |page| &page.messages)
}

/// What is above the first message.
fn top(s: &State, name: &str, k: &Kit) -> El {
    let more = s.chat.as_ref().and_then(Chat::page).is_some_and(|p| p.more);
    let failed = s.chat.as_ref().is_some_and(|c| c.older == Older::Failed);
    memo("top", (name, more, failed, s.prefs.now), || {
        let place = col()
            .w_full()
            .items_center()
            .px(16.0)
            .py(16.0)
            .no_scroll_anchor();
        if failed {
            return place
                .gap(8.0)
                .child(note("Não deu para buscar as mensagens anteriores.", k))
                .child(again("older", |s| _ = s.ask_older(true), k));
        }
        if more {
            return place.child(login::busy("Carregando mensagens anteriores…", k));
        }
        place.child(note(&format!("Este é o começo de {name}."), k))
    })
}

fn note(words: &str, k: &Kit) -> El {
    text(words.to_owned())
        .key("note")
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .wrap()
}

fn again(key: &str, act: fn(&mut State), k: &Kit) -> El {
    Button::new("Tentar de novo")
        .variant(ButtonVariant::Ghost)
        .on_press(move |s: &mut State, _: &mut Tx| act(s))
        .build(k)
        .key(key.to_owned())
}

fn failed(trouble: Trouble, k: &Kit) -> El {
    let words = match trouble {
        Trouble::Offline => "Não deu para falar com o Fluxer. Confira sua conexão.",
        Trouble::Refused => "Você não pode ler as mensagens deste canal.",
        Trouble::Restricted => {
            "Este canal é para maiores de 18 anos. Confirme sua idade no Fluxer."
        }
        Trouble::Server => "O Fluxer respondeu com um erro.",
    };
    col()
        .key("page")
        .w_full()
        .h_full()
        .center()
        .padding(24.0)
        .gap(12.0)
        .child(note(words, k))
        .child(again("refresh", |s| s.refresh_chat(), k))
}

/// The channel an ID names, with its community, or `None` for one the account can't see.
pub fn find_channel<'a>(
    directory: &'a Directory,
    id: &str,
) -> Option<(Option<&'a str>, &'a Channel)> {
    let mut places = directory
        .communities
        .iter()
        .flat_map(|c| c.channels.iter().map(|channel| (Some(&*c.id), channel)))
        .chain(directory.direct.iter().map(|channel| (None, channel)));
    places.find(|(_, channel)| channel.id == id)
}

/// A plain message, for scenes and tests.
pub fn sample(id: &str, words: &str) -> Message {
    Message {
        id: id.into(),
        nonce: String::new(),
        kind: 0,
        author: person("2", "Bia"),
        time: "2026-12-20T12:00:00.000Z".into(),
        edited: false,
        pinned: false,
        blocks: vec![block(BlockKind::Text, vec![run(words, 0)])],
        source: words.into(),
        reply: None,
        files: vec![],
        people: vec![],
        reactions: vec![],
        embeds: vec![],
        stickers: vec![],
    }
}

pub fn sample_of(author: &str, name: &str, id: &str, words: &str) -> Message {
    Message {
        author: person(author, name),
        time: "2026-12-21T16:00:00.000Z".into(),
        ..sample(id, words)
    }
}

/// One of everything a message can have.
pub fn samples() -> Vec<Message> {
    let mention = |kind, target: &str| Run {
        kind,
        target: target.into(),
        ..run("", 0)
    };
    let site = Run {
        kind: RunKind::Link,
        target: "https://fluxer.com".into(),
        ..run("o site do Fluxer", 0)
    };
    let mut first = sample("1", "");
    first.blocks = vec![
        block(BlockKind::Heading, vec![run("Novidades da semana", 0)]),
        block(
            BlockKind::Text,
            vec![
                run("Negrito", Run::STRONG),
                run(", ", 0),
                run("itálico", Run::EMPHASIS),
                run(", ", 0),
                run("sublinhado", Run::UNDERLINE),
                run(", ", 0),
                run("riscado", Run::STRIKE),
                run(" e ", 0),
                run("código", Run::CODE),
                run(". Um ", 0),
                run("segredo", Run::SPOILER),
                run(", ", 0),
                mention(RunKind::Channel, "102"),
                run(", ", 0),
                mention(RunKind::User, "3"),
                run(" e ", 0),
                site,
                run(" 🎉", 0),
            ],
        ),
        block(
            BlockKind::Quote,
            vec![run("Uma citação\nde duas linhas", 0)],
        ),
        block(BlockKind::Item, vec![run("Primeiro item", 0)]),
        Block {
            level: 1,
            ..block(BlockKind::Item, vec![run("Item de dentro", 0)])
        },
        block(
            BlockKind::Code,
            vec![run("fn main() {\n    println!(\"oi\");\n}", Run::CODE)],
        ),
        block(BlockKind::Small, vec![run("Uma nota pequena", 0)]),
    ];
    first.people = vec![person("3", "Caio")];
    let mut second = sample("2", "Mais uma, logo depois");
    second.edited = true;
    let mut third = sample("3", "Ficou ótimo");
    third.author = person("3", "Caio");
    third.time = "2026-12-21T15:30:00.000Z".into();
    third.blocks = vec![block(
        BlockKind::Text,
        vec![
            run("Ficou ótimo ", 0),
            Run {
                kind: RunKind::Emoji,
                target: "9".into(),
                ..run(":fluxer:", 0)
            },
        ],
    )];
    third.files = vec![fluxer_red_net::File {
        name: "tela.png".into(),
        ..Default::default()
    }];
    let reaction = |name: &str, id: &str, count, mine| Reaction {
        name: name.into(),
        id: id.into(),
        count,
        mine,
    };
    third.reactions = vec![
        reaction("🎉", "", 12, true),
        reaction("❤️", "", 1, false),
        reaction("fluxer", "9", 3, false),
    ];
    third.reply = Some(Reply {
        id: "2".into(),
        author: person("2", "Bia"),
        text: "Mais uma, logo depois".into(),
    });
    let mut fourth = sample("4", "");
    fourth.kind = 7;
    fourth.time = third.time.clone();
    fourth.blocks.clear();
    vec![first, second, third, fourth]
}

fn person(id: &str, name: &str) -> Person {
    let avatar = match id {
        "1" => "ava-marina",
        "2" => "ava-bia",
        _ => "",
    };
    Person {
        id: id.into(),
        name: name.into(),
        avatar: avatar.into(),
    }
}

fn block(kind: BlockKind, runs: Vec<Run>) -> Block {
    Block {
        kind,
        level: 0,
        marker: String::new(),
        runs,
    }
}

fn run(words: &str, style: u64) -> Run {
    Run {
        text: words.into(),
        style,
        kind: RunKind::Plain,
        target: String::new(),
    }
}

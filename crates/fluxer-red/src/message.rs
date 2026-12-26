//! One message in the list.

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    ops::Range,
};

use fluxer_red_net::{Block, BlockKind, Message, Person, Reply, Run, RunKind};
use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};
use rune::{El, Link, Span, Tx, col, el, memo, rich, row, text};
use rune_kit::Kit;

use crate::{
    app::State, avatars, chat::find_channel, compose, embeds, home, pictures, prefs::Density,
    profile::ProfileSeed,
};

#[cfg(test)]
std::thread_local! {
    static ROW_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub fn reset_builds() {
    ROW_BUILDS.set(0);
}

#[cfg(test)]
pub fn builds() -> usize {
    ROW_BUILDS.get()
}

pub const FACE: f32 = 36.0;
/// Messages of the same person closer than this share a header.
const TOGETHER: i64 = 7 * 60;
const DEFAULT: u64 = 0;
const REPLY: u64 = 19;

pub fn view(s: &State, message: &Message, before: Option<&Message>, today: Date, k: &Kit) -> El {
    let time = local(message, &s.zone);
    let earlier = before.and_then(|m| local(m, &s.zone));
    let new_day = match (&time, &earlier) {
        (Some(time), Some(earlier)) => time.date() != earlier.date(),
        _ => before.is_none(),
    };
    let goes_on = !new_day
        && message.reply.is_none()
        && is_normal(message)
        && before.is_some_and(|m| is_normal(m) && m.author.id == message.author.id)
        && matches!((&time, &earlier), (Some(time), Some(earlier))
            if time.timestamp().as_second() - earlier.timestamp().as_second() < TOGETHER);
    let day_label = (new_day)
        .then(|| time.as_ref().map(|t| day_name(t.date(), today)))
        .flatten();
    let clock = time.as_ref().map(clock).unwrap_or_default();
    let version = row_version(s, message, goes_on, day_label.as_deref(), &clock);
    memo(message.id.as_str(), version, || {
        #[cfg(test)]
        ROW_BUILDS.set(ROW_BUILDS.get() + 1);
        build(s, message, goes_on, day_label.as_deref(), &clock, k)
    })
}

fn row_version(
    s: &State,
    message: &Message,
    goes_on: bool,
    day_label: Option<&str>,
    clock: &str,
) -> u64 {
    let mut h = DefaultHasher::new();
    s.prefs.now.hash(&mut h);
    message.hash(&mut h);
    goes_on.hash(&mut h);
    day_label.hash(&mut h);
    clock.hash(&mut h);
    is_revealed(s, message).hash(&mut h);
    for b in &message.blocks {
        for run in &b.runs {
            if run.kind == RunKind::Channel {
                let target = s
                    .directory()
                    .and_then(|directory| find_channel(directory, &run.target))
                    .map(|(community, ch)| {
                        (
                            home::channel_name(ch, community.is_some()),
                            home::can_open(ch),
                        )
                    });
                target.hash(&mut h);
            } else if run.kind == RunKind::Time && run.text == "R" {
                let formatted =
                    embeds::format_timestamp(&run.target, &run.text, Timestamp::now(), &s.zone);
                formatted.hash(&mut h);
            }
            if run.kind == RunKind::Emoji && !run.target.is_empty() {
                s.avatars
                    .version(avatars::emoji_asset_for(s, &run.target).as_ref())
                    .hash(&mut h);
            }
        }
    }
    for reaction in &message.reactions {
        if !reaction.id.is_empty() {
            s.avatars
                .version(avatars::emoji_asset_for(s, &reaction.id).as_ref())
                .hash(&mut h);
        }
    }
    for file in &message.files {
        s.pictures.version(&file.id).hash(&mut h);
    }
    for embed in &message.embeds {
        if let Some(media) = &embed.image {
            s.pictures
                .version(&embeds::media_key(&media.url))
                .hash(&mut h);
        }
        if let Some(thumb) = &embed.thumbnail {
            s.pictures
                .version(&embeds::media_key(&thumb.url))
                .hash(&mut h);
        }
    }
    for sticker in &message.stickers {
        s.avatars
            .version(embeds::sticker_asset(sticker).as_ref())
            .hash(&mut h);
    }
    s.avatars
        .version(avatars::person_asset(&message.author).as_ref())
        .hash(&mut h);
    s.role_color(&message.author.id).hash(&mut h);
    crate::chat::is_highlighted(s, &message.id).hash(&mut h);
    s.desk.hash_message_state(&message.id, &mut h);
    h.finish()
}

fn build(
    s: &State,
    message: &Message,
    goes_on: bool,
    day_label: Option<&str>,
    clock: &str,
    k: &Kit,
) -> El {
    let mut out = col().w_full().role("listitem");
    if let Some(label) = day_label {
        out = out.child(day(label, k));
    }
    if !is_normal(message) {
        return out.child(
            row()
                .w_full()
                .gap(12.0)
                .px(16.0)
                .pt(12.0)
                .pl(16.0 + FACE + 12.0)
                .child(
                    text(format!("{} · {clock}", system(message)))
                        .key("system")
                        .font(k.ty.ui)
                        .color(k.c.text_muted)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }

    // The room between messages, and between the parts of one.
    let (above, inside) = match (s.prefs.now.density, goes_on) {
        (Density::Cozy, false) => (14.0, 4.0),
        (Density::Cozy, true) => (4.0, 4.0),
        (Density::Compact, false) => (6.0, 1.0),
        (Density::Compact, true) => (0.0, 1.0),
    };
    let mut words = col().grow(1.0).min_w(0.0).gap(inside);
    if let Some(reply) = &message.reply {
        words = words.child(answered(reply, k));
    }
    let author = display_name(&message.author);
    let author_color_rgb = s.role_color(&message.author.id);
    let author_color = avatars::role_color(author_color_rgb, k);
    let author_asset = avatars::person_asset(&message.author);
    let author_seed = ProfileSeed {
        user_id: message.author.id.clone(),
        community: s
            .directory()
            .and_then(|d| s.home.community(d))
            .map(|c| c.id.clone()),
        name: author.to_owned(),
        username: None,
        avatar: author_asset.clone(),
        status: None,
        color: author_color_rgb,
        focus_return: None,
    };
    if !goes_on {
        let name_seed = author_seed.clone();
        words = words.child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    text(author.to_owned())
                        .key("author")
                        .font(k.ty.body_medium)
                        .color(author_color)
                        .truncate()
                        .focusable(true)
                        .focus_ring(2.0, 2.0, k.c.border_focus)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.open_profile(name_seed.clone())
                        }),
                )
                .child(
                    text(clock.to_owned())
                        .key("time")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .shrink_by(0.0),
                ),
        );
    }
    let blocks = message.blocks.iter().enumerate();
    words = words.children(blocks.map(|(i, b)| block(s, message, b, k).key(format!("block-{i}"))));
    for file in &message.files {
        words = words.child(pictures::view(s, message, file, k));
    }
    for (i, embed) in message.embeds.iter().enumerate() {
        words = words.child(embeds::embed_view(s, embed, i, k));
    }
    if !message.stickers.is_empty() {
        let mut shelf = row().gap(8.0).items_end();
        for (i, sticker) in message.stickers.iter().enumerate() {
            shelf = shelf.child(embeds::sticker_view(s, sticker, i, k));
        }
        words = words.child(shelf);
    }
    if message.blocks.is_empty()
        && message.files.is_empty()
        && message.embeds.is_empty()
        && message.stickers.is_empty()
    {
        words = words.child(faint(
            "O fluxer-red ainda não mostra o que há nesta mensagem.",
            k,
        ));
    }
    words = words.children(compose::reactions(s, message, k));
    if message.edited {
        words = words.child(
            text("editada")
                .key("edited")
                .font(k.ty.small)
                .color(k.c.text_muted),
        );
    }
    let side = if goes_on {
        el().w(FACE).shrink_by(0.0)
    } else {
        let face_seed = author_seed;
        avatars::face(s, author_asset, author, FACE, k)
            .key("author-avatar")
            .on_press(move |s: &mut State, _: &mut Tx| s.open_profile(face_seed.clone()))
    };
    let mut line = row()
        .w_full()
        .gap(12.0)
        .px(16.0)
        .pt(above)
        .pb(if crate::chat::is_highlighted(s, &message.id) {
            6.0
        } else {
            0.0
        })
        .hover_group()
        .child(side)
        .child(words)
        .child(compose::actions(s, message, k));
    if crate::chat::is_highlighted(s, &message.id) {
        line = line.fill(k.c.bg_accent.alpha(0.18));
    }
    out.child(line)
}

/// Whether a person wrote it, and not the server.
pub fn is_normal(message: &Message) -> bool {
    matches!(message.kind, DEFAULT | REPLY)
}

fn day(name: &str, k: &Kit) -> El {
    let line = || el().grow(1.0).h(1.0).fill(k.c.border_muted);
    row()
        .key("day")
        .w_full()
        .items_center()
        .gap(12.0)
        .px(16.0)
        .pt(18.0)
        .child(line())
        .child(text(name.to_owned()).font(k.ty.small).color(k.c.text_muted))
        .child(line())
}

fn answered(reply: &Reply, k: &Kit) -> El {
    let words = if reply.id.is_empty() {
        "Respondeu a uma mensagem apagada".to_owned()
    } else if reply.text.is_empty() {
        format!("Respondeu a {}", display_name(&reply.author))
    } else {
        format!(
            "Respondeu a {}: {}",
            display_name(&reply.author),
            reply.text
        )
    };
    let label = text(words.clone())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .w_full()
        .truncate();
    if reply.id.is_empty() {
        return label.key("reply");
    }
    let target = reply.id.clone();
    row()
        .key("reply")
        .role("button")
        .label(format!("Ir para a mensagem respondida: {words}"))
        .focusable(true)
        .focus_ring(2.0, 2.0, k.c.border_focus)
        .w_full()
        .radius(k.radius.sm)
        .hover(k.c.bg_deep)
        .child(label)
        .on_press(move |s: &mut State, tx: &mut Tx| s.jump_to_message(&target, tx))
}

fn faint(words: &str, k: &Kit) -> El {
    text(words.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .wrap()
}

fn block(s: &State, message: &Message, block: &Block, k: &Kit) -> El {
    let words = runs(s, message, &block.runs, k);
    let covered = block.runs.iter().any(|run| run.is(Run::SPOILER)) && !is_revealed(s, message);
    let indent = 18.0 * block.level as f32;
    match block.kind {
        BlockKind::Text => words.font(k.ty.body),
        BlockKind::Heading => {
            let size = [22.0, 18.0, 16.0][(block.level.clamp(1, 3) - 1) as usize];
            let mut font = k.ty.body_medium;
            font.size = size * k.text_scale();
            words.font(font.lh(font.size * 1.35)).role("heading")
        }
        BlockKind::Small => words.font(k.ty.small).color(k.c.text_muted),
        BlockKind::Quote => row()
            .w_full()
            .gap(10.0)
            .child(
                el().w(3.0)
                    .radius(1.5)
                    .fill(k.c.border_strong)
                    .self_stretch(),
            )
            .child(words.font(k.ty.body).grow(1.0).min_w(0.0)),
        BlockKind::Item => {
            let marker = if block.marker.is_empty() || covered {
                "•"
            } else {
                &block.marker
            };
            row()
                .w_full()
                .gap(8.0)
                .pl(4.0 + indent)
                .child(
                    text(marker.to_owned())
                        .font(k.ty.body)
                        .color(k.c.text_muted)
                        .shrink_by(0.0),
                )
                .child(words.font(k.ty.body).grow(1.0).min_w(0.0))
        }
        BlockKind::Code if covered => words.font(k.ty.body),
        BlockKind::Code => {
            let code: String = block.runs.iter().map(|run| run.text.as_str()).collect();
            let copy_text = code.clone();
            col()
                .w_full()
                .padding(10.0)
                .gap(6.0)
                .radius(k.radius.md)
                .fill(k.c.bg_deep)
                .border(1.0, k.c.border_muted)
                .child(
                    row()
                        .w_full()
                        .items_start()
                        .gap(8.0)
                        .child(
                            text(code)
                                .font(k.ty.mono)
                                .color(k.c.text_base)
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap()
                                .selectable(true),
                        )
                        .child(
                            rune_kit::Button::new("Copiar")
                                .variant(rune_kit::ButtonVariant::Ghost)
                                .on_press(move |_: &mut State, tx: &mut Tx| {
                                    tx.copy(copy_text.clone());
                                })
                                .build(k)
                                .key("copy-code"),
                        ),
                )
        }
    }
}

impl State {
    /// Opens the spoilers of a message, in its text and its images.
    pub fn reveal(&mut self, message: &str) {
        if let Some(chat) = &mut self.chat {
            chat.revealed.push(message.to_owned());
        }
        self.show_pictures();
    }
}

/// Whether the spoilers of the message are open.
pub fn is_revealed(s: &State, message: &Message) -> bool {
    let chat = s.chat.as_ref();
    chat.is_some_and(|chat| chat.revealed.contains(&message.id))
}

/// What a press on part of a message does. It goes through the text as a string.
enum Press<'a> {
    Open(&'a str),
    Reveal(&'a str),
    GoTo(&'a str),
}

impl<'a> Press<'a> {
    fn write(&self) -> String {
        match self {
            Self::Open(url) => format!("open {url}"),
            Self::Reveal(message) => format!("reveal {message}"),
            Self::GoTo(channel) => format!("go {channel}"),
        }
    }

    fn read(id: &'a str) -> Option<Self> {
        let (kind, target) = id.split_once(' ')?;
        match kind {
            "open" => Some(Self::Open(target)),
            "reveal" => Some(Self::Reveal(target)),
            "go" => Some(Self::GoTo(target)),
            _ => None,
        }
    }
}

fn runs(s: &State, message: &Message, runs: &[Run], k: &Kit) -> El {
    let revealed = is_revealed(s, message);
    let has_emoji = runs.iter().any(|run| {
        run.kind == RunKind::Emoji
            && (!run.is(Run::SPOILER) || revealed)
            && avatars::emoji(s, &run.target, 20.0).is_some()
    });
    if !has_emoji {
        return text_runs(s, message, runs, true, k);
    }
    let only_emojis = runs.iter().all(|run| {
        run.kind == RunKind::Emoji || (run.kind == RunKind::Plain && run.text.trim().is_empty())
    });
    let size = if only_emojis { 28.0 } else { 20.0 };
    let lines = split_run_lines(runs);
    if lines.len() == 1 {
        return emoji_line(s, message, &lines[0], size, revealed, 0, k);
    }
    let mut rendered = Vec::with_capacity(lines.len());
    let mut offset = 0;
    for line in &lines {
        rendered.push(emoji_line(s, message, line, size, revealed, offset, k));
        offset += line.len();
    }
    col().w_full().gap(2.0).children(rendered)
}

fn split_run_lines(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut lines = vec![Vec::new()];
    for run in runs {
        if run.kind == RunKind::Plain && run.text.contains('\n') {
            for (i, part) in run.text.split('\n').enumerate() {
                if i > 0 {
                    lines.push(Vec::new());
                }
                if !part.is_empty() {
                    lines.last_mut().unwrap().push(Run {
                        text: part.to_owned(),
                        ..run.clone()
                    });
                }
            }
        } else {
            lines.last_mut().unwrap().push(run.clone());
        }
    }
    lines
}

fn emoji_line(
    s: &State,
    message: &Message,
    runs: &[Run],
    size: f32,
    revealed: bool,
    offset: usize,
    k: &Kit,
) -> El {
    let mut parts = Vec::new();
    let mut start = 0;
    for (idx, run) in runs.iter().enumerate() {
        let is_image = run.kind == RunKind::Emoji
            && (!run.is(Run::SPOILER) || revealed)
            && avatars::emoji(s, &run.target, size).is_some();
        if is_image {
            if start < idx {
                let seg = &runs[start..idx];
                if !seg
                    .iter()
                    .all(|r| r.kind == RunKind::Plain && r.text.trim().is_empty())
                {
                    parts.push(text_runs(s, message, seg, false, k));
                }
            }
            if let Some(image) = avatars::emoji(s, &run.target, size) {
                parts.push(
                    row()
                        .key(format!(
                            "emoji-{}-{}-{}",
                            message.id,
                            run.target,
                            offset + idx
                        ))
                        .role("img")
                        .label(run.text.clone())
                        .items_center()
                        .child(image),
                );
            }
            start = idx + 1;
        }
    }
    if start < runs.len() {
        let seg = &runs[start..];
        if !seg
            .iter()
            .all(|r| r.kind == RunKind::Plain && r.text.trim().is_empty())
        {
            parts.push(text_runs(s, message, seg, false, k));
        }
    }
    row()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(4.0)
        .children(parts)
}

fn text_runs(s: &State, message: &Message, runs: &[Run], full: bool, k: &Kit) -> El {
    if runs
        .iter()
        .all(|run| run.kind == RunKind::Plain && run.style == 0)
    {
        let words: String = runs.iter().map(|run| run.text.as_str()).collect();
        let el = text(words).color(k.c.text_base).wrap().selectable(true);
        return if full { el.w_full() } else { el };
    }
    let revealed = is_revealed(s, message);
    let mut words = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut strikes = Vec::new();
    let mut hiding = false;
    for run in runs {
        let start = words.len();
        if run.is(Run::SPOILER) && !revealed {
            // Styles inside a spoiler split it, but it is still one.
            if !hiding {
                words.push_str("mostrar spoiler");
                let range = start..words.len();
                spans.push(span(&range).color(k.c.text_muted).bg(k.c.bg_deep, 3.0));
                let press = Press::Reveal(&message.id).write();
                links.push(Link::new(range, press).role("button"));
            }
            hiding = true;
            continue;
        }
        hiding = false;
        let place = match run.kind {
            RunKind::Channel => s
                .directory()
                .and_then(|directory| find_channel(directory, &run.target)),
            _ => None,
        };
        match run.kind {
            RunKind::User => words.push_str(&format!("@{}", person(message, &run.target))),
            RunKind::Role => words.push_str("@cargo"),
            RunKind::Channel => match place {
                Some((community, channel)) => {
                    words.push_str(&home::channel_name(channel, community.is_some()));
                }
                None => words.push_str("#canal desconhecido"),
            },
            RunKind::Time => {
                words.push_str(&embeds::format_timestamp(
                    &run.target,
                    &run.text,
                    Timestamp::now(),
                    &s.zone,
                ));
            }
            _ => words.push_str(&run.text),
        }
        let range = start..words.len();
        let mut style = span(&range);
        if run.is(Run::STRONG) {
            style = style.bold();
        }
        if run.is(Run::EMPHASIS) {
            style = style.italic();
        }
        if run.is(Run::UNDERLINE) {
            style.underline = Some(k.c.text_base);
        }
        if run.is(Run::CODE) {
            style = style.mono().bg(k.c.bg_deep, 3.0);
        }
        if run.is(Run::STRIKE) {
            strikes.push((range.start, range.end, None));
        }
        match run.kind {
            RunKind::Plain | RunKind::Emoji => {}
            RunKind::Time => {
                style = style.bg(k.c.bg_deep, 3.0);
                if let Some(tip) = embeds::format_tooltip(&run.target, &s.zone) {
                    links.push(Link::new(range, String::new()).help(tip));
                }
            }
            RunKind::Link => {
                style = style.color(k.c.text_accent);
                style.underline = Some(k.c.text_accent);
                let press = Press::Open(&run.target).write();
                let link = Link::new(range, press).href(run.target.as_str());
                // A name can say one address and go to another.
                links.push(if run.text == run.target {
                    link
                } else {
                    link.help(run.target.as_str())
                });
            }
            RunKind::User | RunKind::Role | RunKind::Everyone | RunKind::Channel => {
                style = style.color(k.c.text_accent).weight(500.0);
                if place.is_some_and(|(_, channel)| home::can_open(channel)) {
                    links.push(Link::new(range, Press::GoTo(&run.target).write()));
                }
            }
        }
        spans.push(style);
    }
    let mut out = rich(words, spans)
        .color(k.c.text_base)
        .selectable(true)
        .strikes(strikes);
    if full {
        out = out.w_full();
    }
    for link in links {
        out = out.link(link);
    }
    out.on_link(|s: &mut State, id, tx: &mut Tx| match Press::read(id) {
        Some(Press::Open(url)) => {
            let _ = tx.open_url(url);
        }
        Some(Press::Reveal(message)) => {
            s.reveal(message);
        }
        Some(Press::GoTo(channel)) => s.go_to_channel(channel, tx),
        None => {}
    })
}

fn span(range: &Range<usize>) -> Span {
    Span::new(range.start, range.end)
}

fn person<'a>(message: &'a Message, id: &str) -> &'a str {
    let known = message.people.iter().find(|p| p.id == id);
    known.map_or("pessoa desconhecida", display_name)
}

pub fn display_name(person: &Person) -> &str {
    if person.name.is_empty() {
        "pessoa desconhecida"
    } else {
        &person.name
    }
}

/// What a system message says.
fn system(message: &Message) -> String {
    let author = display_name(&message.author);
    let other = message
        .people
        .first()
        .filter(|person| person.id != message.author.id)
        .map(display_name);
    match (message.kind, other) {
        (1, Some(other)) => format!("{author} adicionou {other}"),
        (1, None) => format!("{author} entrou na conversa"),
        (2, Some(other)) => format!("{author} removeu {other}"),
        (2, None) => format!("{author} saiu da conversa"),
        (3, _) => format!("{author} começou uma chamada"),
        (4, _) => format!("{author} mudou o nome da conversa"),
        (5, _) => format!("{author} mudou o ícone da conversa"),
        (6, _) => format!("{author} fixou uma mensagem"),
        (7, _) => format!("{author} entrou na comunidade"),
        (12, _) => format!("{author} fez o canal seguir um canal de anúncios"),
        (18, _) => format!("{author} criou um tópico"),
        _ => "O fluxer-red ainda não mostra este tipo de mensagem".into(),
    }
}

fn local(message: &Message, zone: &TimeZone) -> Option<ZonedDateTime> {
    let time: Timestamp = message.time.parse().ok()?;
    Some(time.to_zoned_datetime(zone.clone()))
}

fn clock(time: &ZonedDateTime) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

fn day_name(day: Date, today: Date) -> String {
    const MONTHS: [&str; 12] = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    if day == today {
        return "Hoje".into();
    }
    if day.tomorrow().is_ok_and(|next| next == today) {
        return "Ontem".into();
    }
    let month = MONTHS[(day.month() - 1) as usize];
    format!("{} de {month} de {}", day.day(), day.year())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Loaded;
    use jiff::civil::date;

    fn chat_runtime() -> rune::Runtime<State> {
        let spec = crate::app::spec();
        let (_, set) = spec
            .scenes
            .iter()
            .find(|(name, _)| *name == "chat")
            .unwrap();
        let mut state = State::new();
        set(&mut state);
        let mut rt =
            rune::Runtime::new(state, spec.view, (1000.0, 700.0), rune::Env::new(true, 1.0));
        reset_builds();
        rt.frame(1.0 / 60.0);
        assert!(builds() > 1);
        rt
    }

    #[test]
    fn days_have_names() {
        let today = date(2027, 1, 1);
        assert_eq!(day_name(today, today), "Hoje");
        assert_eq!(day_name(date(2026, 12, 31), today), "Ontem");
        assert_eq!(day_name(date(2026, 3, 2), today), "2 de março de 2026");
    }

    #[test]
    fn typing_does_not_rebuild_messages() {
        let mut rt = chat_runtime();
        let (x, y) = rt.find("compose").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);

        reset_builds();
        for ch in ["o", "l", "á", " ", "m", "u", "n", "d", "o"] {
            rt.paste(ch);
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(builds(), 0);
    }

    #[test]
    fn editing_one_message_rebuilds_only_that_row() {
        let mut rt = chat_runtime();
        reset_builds();
        rt.update(|s, _| {
            let Loaded::Ready { page, .. } = &mut s.chat.as_mut().unwrap().page else {
                panic!("chat scene should be ready");
            };
            let last = page.messages.last_mut().unwrap();
            last.edited = true;
            last.source.push_str(" (editada)");
            if let Some(block) = last.blocks.first_mut()
                && let Some(run) = block.runs.first_mut()
            {
                run.text.push_str(" (editada)");
            }
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(builds(), 1);
    }

    #[test]
    fn opening_menu_rebuilds_only_its_message() {
        let mut rt = chat_runtime();
        let target = {
            let Loaded::Ready { page, .. } = &rt.state.chat.as_ref().unwrap().page else {
                panic!("chat scene should be ready");
            };
            page.messages
                .iter()
                .rev()
                .find(|m| rt.find(&format!("more-{}", m.id)).is_some())
                .map(|m| m.id.clone())
                .unwrap()
        };
        let (x, y) = rt.find(&format!("more-{target}")).unwrap();
        reset_builds();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(builds(), 1);
    }

    #[test]
    fn removing_previous_message_rebuilds_grouped_successor() {
        let mut rt = chat_runtime();
        let (removed_idx, successor_id) = {
            let Loaded::Ready { page, .. } = &rt.state.chat.as_ref().unwrap().page else {
                panic!("chat scene should be ready");
            };
            let idx = page
                .messages
                .windows(2)
                .position(|w| w[0].author.id == w[1].author.id && w[1].reply.is_none())
                .expect("chat scene should have a grouped continuation message");
            (idx, page.messages[idx + 1].id.clone())
        };
        reset_builds();
        rt.update(|s, _| {
            let Loaded::Ready { page, .. } = &mut s.chat.as_mut().unwrap().page else {
                panic!("chat scene should be ready");
            };
            page.messages.remove(removed_idx);
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            builds(),
            1,
            "only grouped successor {successor_id} should rebuild"
        );
    }
}

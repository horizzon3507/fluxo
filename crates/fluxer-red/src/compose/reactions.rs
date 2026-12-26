//! Reactions to messages: the ones below each message, and the emoji to choose from.

use fluxer_red_net::{Emoji, Message, NetError, Page, Reaction};
use rune::{El, Tx, col, row, text};
use rune_kit::{Kit, Popover};

use super::{Refusal, menu_key, problem, refusal, why};
use crate::{app::State, avatars, chat::Loaded, service::Write};

/// The emoji to choose from, with the name a screen reader says.
const CHOICES: [(&str, &str); 40] = [
    ("👍", "joinha"),
    ("❤️", "coração"),
    ("😂", "chorando de rir"),
    ("😮", "surpresa"),
    ("😢", "triste"),
    ("😡", "com raiva"),
    ("🎉", "festa"),
    ("🔥", "fogo"),
    ("👎", "não gostei"),
    ("👏", "palmas"),
    ("🙏", "obrigado"),
    ("🙌", "mãos para cima"),
    ("👀", "olhos"),
    ("💯", "cem"),
    ("✅", "feito"),
    ("❌", "xis"),
    ("😀", "sorriso"),
    ("😅", "suando de rir"),
    ("😉", "piscadela"),
    ("😍", "apaixonado"),
    ("🥰", "com corações"),
    ("😎", "de óculos escuros"),
    ("🤔", "pensando"),
    ("🙄", "revirando os olhos"),
    ("😴", "dormindo"),
    ("😭", "chorando"),
    ("😱", "com medo"),
    ("🤯", "mente explodindo"),
    ("🤝", "aperto de mãos"),
    ("💪", "força"),
    ("👋", "tchau"),
    ("👌", "ok"),
    ("🚀", "foguete"),
    ("⭐", "estrela"),
    ("💡", "ideia"),
    ("🎂", "bolo"),
    ("☕", "café"),
    ("🐛", "inseto"),
    ("💜", "coração roxo"),
    ("🌱", "broto"),
];
const COLUMNS: usize = 8;
const SIZE: f32 = 32.0;
const PICKER: &str = "reactions";

#[derive(Default)]
pub struct Reactions {
    /// The message getting a reaction.
    picker: Option<String>,
    /// The ones the server hasn't answered, each with its channel, message and desired state.
    busy: Vec<Pending>,
    /// The message whose last reaction didn't work.
    refused: Option<(String, Refusal)>,
}

struct Pending {
    channel: String,
    message: String,
    emoji: Emoji,
    on: bool,
}

impl Reactions {
    pub fn choosing(&self, message: &str) -> bool {
        self.picker.as_deref() == Some(message)
    }

    pub(super) fn refused_for(&self, message: &str) -> Option<Refusal> {
        self.refused
            .as_ref()
            .filter(|(id, _)| id == message)
            .map(|(_, refusal)| *refusal)
    }

    pub(super) fn reapply(&self, channel: &str, page: &mut Page) {
        for pending in &self.busy {
            if pending.channel == channel {
                apply(page, &pending.message, &pending.emoji, pending.on);
            }
        }
    }

    #[cfg(test)]
    pub fn is_busy(&self, message: &str, name: &str) -> bool {
        self.busy
            .iter()
            .any(|p| p.message == message && p.emoji.name == name)
    }

    pub fn close(&mut self) {
        self.picker = None;
        self.refused = None;
    }
}

impl State {
    pub(super) fn choose_reaction(&mut self, id: &str, tx: &mut Tx) {
        self.desk.menu = None;
        self.desk.reactions.picker = Some(id.to_owned());
        tx.focus_when_shown(choice_key(0), true);
    }

    /// Adds the account's reaction to a message, or takes it away if it is there.
    fn react(&mut self, id: &str, emoji: Emoji) {
        self.desk.reactions.picker = None;
        let (Some(me), Some(channel)) = (self.me(), self.chat.as_ref().map(|c| &c.channel)) else {
            return;
        };
        let Some(message) = self.message(id) else {
            return;
        };
        let (me, channel) = (me.to_owned(), channel.clone());
        let on = !message.reactions.iter().any(|r| r.mine && is(r, &emoji));
        let reactions = &mut self.desk.reactions;
        if reactions
            .busy
            .iter()
            .any(|p| p.channel == channel && p.message == id && p.emoji == emoji)
        {
            return;
        }
        reactions.busy.push(Pending {
            channel: channel.clone(),
            message: id.to_owned(),
            emoji: emoji.clone(),
            on,
        });
        reactions.refused = None;
        if let Some(chat) = &mut self.chat
            && chat.channel == channel
            && let Loaded::Ready { page, .. } = &mut chat.page
        {
            apply(page, id, &emoji, on);
        }
        let id = id.to_owned();
        self.write(channel, Write::React { me, id, emoji, on });
    }

    pub(super) fn on_reacted(
        &mut self,
        channel: &str,
        id: &str,
        emoji: &Emoji,
        result: &Result<(), NetError>,
    ) {
        let reactions = &mut self.desk.reactions;
        let pos = reactions
            .busy
            .iter()
            .position(|p| p.channel == channel && p.message == id && p.emoji == *emoji);
        let pending = pos.map(|i| reactions.busy.remove(i));
        if let Err(error) = result {
            reactions.refused = Some((id.to_owned(), refusal(error)));
            if let Some(pending) = pending
                && let Some(chat) = &mut self.chat
                && chat.channel == channel
                && let Loaded::Ready { page, .. } = &mut chat.page
            {
                apply(page, id, emoji, !pending.on);
            }
        }
    }
}

/// Applies or reverts one reaction on `page`, idempotently.
fn apply(page: &mut Page, id: &str, emoji: &Emoji, on: bool) {
    let Some(message) = page.messages.iter_mut().find(|m| m.id == id) else {
        return;
    };
    if let Some(pos) = message.reactions.iter().position(|r| is(r, emoji)) {
        let r = &mut message.reactions[pos];
        if on && !r.mine {
            r.mine = true;
            r.count += 1;
        } else if !on && r.mine {
            if r.count <= 1 {
                message.reactions.remove(pos);
            } else {
                r.mine = false;
                r.count -= 1;
            }
        }
    } else if on {
        message.reactions.push(Reaction {
            name: emoji.name.clone(),
            id: emoji.id.clone(),
            count: 1,
            mine: true,
        });
    }
}

/// A custom emoji can be renamed, so its ID is what counts.
fn is(reaction: &Reaction, emoji: &Emoji) -> bool {
    reaction.id == emoji.id && (!emoji.id.is_empty() || reaction.name == emoji.name)
}

fn choice_key(i: usize) -> String {
    format!("react-{i}")
}

/// The reactions a message has, and why the last one didn't work.
pub fn view(s: &State, message: &Message, k: &Kit) -> Vec<El> {
    let mut out = vec![];
    if !message.reactions.is_empty() {
        let chips = message.reactions.iter().map(|r| chip(s, message, r, k));
        out.push(
            row()
                .key("reactions")
                .role("group")
                .label("Reações")
                .w_full()
                .flex_wrap()
                .gap(4.0)
                .pt(2.0)
                .children(chips),
        );
    }
    if let Some((id, refusal)) = &s.desk.reactions.refused
        && *id == message.id
    {
        out.push(problem(&why(*refusal), k));
    }
    out
}

fn chip(s: &State, message: &Message, reaction: &Reaction, k: &Kit) -> El {
    let (name, count) = match reaction.id.as_str() {
        "" => (reaction.name.clone(), reaction.count),
        _ => (format!(":{}:", reaction.name), reaction.count),
    };
    let label = match (count, reaction.mine) {
        (1, true) => format!("{name}, só você reagiu"),
        (1, false) => format!("{name}, 1 pessoa reagiu"),
        (_, true) => format!("{name}, {count} pessoas reagiram, com você"),
        (_, false) => format!("{name}, {count} pessoas reagiram"),
    };
    let emoji = Emoji {
        name: reaction.name.clone(),
        id: reaction.id.clone(),
    };
    let key = format!("reaction-{}-{}{}", message.id, reaction.name, reaction.id);
    let id = message.id.clone();
    let (fill, border, color) = if reaction.mine {
        (k.c.surface_hover, k.c.text_accent, k.c.text_base)
    } else {
        (k.c.surface_base, k.c.border_muted, k.c.text_muted)
    };
    let custom = (!reaction.id.is_empty())
        .then(|| avatars::emoji(s, &reaction.id, 16.0))
        .flatten();
    let mut chip = row()
        .key(key)
        .role("button")
        .label(label)
        .checked(reaction.mine)
        .focusable(true)
        .focus_ring(2.0, 1.0, k.c.border_focus)
        .h(24.0)
        .max_w(200.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(12.0)
        .fill(fill)
        .hover_fill(k.c.surface_hover)
        .border(1.0, border);
    if let Some(image) = custom {
        chip = chip
            .child(image.key(format!("reaction-emoji-{}-{}", message.id, reaction.id)))
            .child(
                text(count.to_string())
                    .font(k.ty.small)
                    .color(color)
                    .truncate(),
            );
    } else {
        chip = chip.child(
            text(format!("{name} {count}"))
                .font(k.ty.small)
                .color(color)
                .truncate(),
        );
    }
    chip.on_press(move |s: &mut State, _: &mut Tx| s.react(&id, emoji.clone()))
}

pub fn overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let picker = s.desk.reactions.picker.as_ref();
    let Some(message) = picker.and_then(|id| s.message(id)) else {
        return;
    };
    let choice = |i: usize| {
        let (emoji, name) = CHOICES[i];
        let id = message.id.clone();
        let emoji = Emoji {
            name: emoji.into(),
            id: String::new(),
        };
        col()
            .key(choice_key(i))
            .role("button")
            .label(name)
            .focusable(true)
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .w(SIZE)
            .h(SIZE)
            .center()
            .radius(k.radius.md)
            .hover_fill(k.c.surface_hover)
            .child(text(emoji.name.clone()).font(k.ty.body))
            .on_press(move |s: &mut State, _: &mut Tx| s.react(&id, emoji.clone()))
    };
    let grid = row()
        .role("toolbar")
        .label("Emoji")
        .focus_group()
        .w(SIZE * COLUMNS as f32)
        .flex_wrap()
        .children((0..CHOICES.len()).map(choice));
    Popover::new(PICKER)
        .anchor_key(format!("{}-trigger", menu_key(&message.id)))
        .label("Reagir")
        .padding(8.0)
        .close_on_escape(true)
        .open(true)
        .focus_return_key(format!("more-{}", message.id))
        .on_close(|s: &mut State| s.desk.reactions.picker = None)
        .child(grid)
        .build_overlay(k, layer);
}

pub fn sample(s: &mut State) {
    s.desk.reactions.picker = Some("3".into());
    s.desk.reactions.refused = Some(("3".into(), Refusal::TooMany));
}

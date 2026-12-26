//! Compose-box autocomplete for `@member`, `#channel`, and `:emoji` triggers.

use std::collections::HashSet;

use rune::{El, Key, KeyEvent, Tx, col, row, text};
use rune_kit::Kit;

use crate::{app::State, message::display_name};

const MAX_ITEMS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    Member,
    Channel,
    Emoji,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    /// Byte offset where the trigger character (`@`, `#`, `:`) starts.
    pub start: usize,
    /// Byte offset where the query ends (usually the cursor).
    pub end: usize,
    /// Query text after the trigger character.
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    pub detail: String,
    pub insert: String,
}

#[derive(Default)]
pub struct Autocomplete {
    pub selected: usize,
    /// Byte offset of a trigger the user explicitly dismissed with Escape.
    dismissed: Option<usize>,
}

impl Autocomplete {
    pub fn reset(&mut self) {
        self.selected = 0;
        self.dismissed = None;
    }
}

/// Curated Portuguese + English emoji names for `:emoji` autocomplete.
const EMOJIS: &[(&str, &str)] = &[
    ("alegria", "😂"),
    ("joy", "😂"),
    ("risos", "🤣"),
    ("sorriso", "😊"),
    ("smile", "😊"),
    ("coracao", "❤️"),
    ("heart", "❤️"),
    ("festa", "🎉"),
    ("tada", "🎉"),
    ("fogo", "🔥"),
    ("fire", "🔥"),
    ("ok", "👍"),
    ("thumbsup", "👍"),
    ("aplausos", "👏"),
    ("clap", "👏"),
    ("olhos", "👀"),
    ("eyes", "👀"),
    ("foguete", "🚀"),
    ("rocket", "🚀"),
    ("estrela", "⭐"),
    ("star", "⭐"),
    ("check", "✅"),
    ("pensando", "🤔"),
    ("thinking", "🤔"),
    ("triste", "😢"),
    ("cry", "😢"),
    ("100", "💯"),
    ("forca", "💪"),
    ("aceno", "👋"),
    ("wave", "👋"),
    ("cafe", "☕"),
    ("coffee", "☕"),
];

/// Finds an active `@`, `#`, or `:` trigger right before `cursor` (byte offset).
pub fn active_trigger(input: &str, cursor: usize) -> Option<Trigger> {
    let end = cursor.min(input.len());
    if !input.is_char_boundary(end) {
        return None;
    }
    let before = &input[..end];
    let token_start = before.rfind(|c: char| c.is_whitespace()).map_or(0, |i| {
        i + before[i..].chars().next().map_or(1, char::len_utf8)
    });
    let token = &before[token_start..];
    let mut chars = token.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    let kind = match first {
        '@' => TriggerKind::Member,
        '#' => TriggerKind::Channel,
        ':' if !rest.is_empty() && !rest.contains(':') => TriggerKind::Emoji,
        _ => return None,
    };
    Some(Trigger {
        kind,
        start: token_start,
        end,
        query: rest.to_owned(),
    })
}

/// Computes matching candidates for the active trigger in the open channel.
pub fn candidates(s: &State) -> Option<(Trigger, Vec<Candidate>)> {
    let compose = s.compose_ref()?;
    let cursor = compose.text.cursor.min(compose.text.text.len());
    let trigger = active_trigger(&compose.text.text, cursor)?;
    if s.autocomplete.dismissed == Some(trigger.start) {
        return None;
    }
    let q = trigger.query.to_lowercase();
    let mut out = Vec::new();
    match trigger.kind {
        TriggerKind::Member => {
            let mut seen = HashSet::new();
            let mut add = |id: &str, name: &str| {
                if id.is_empty() || name.is_empty() || !seen.insert(id.to_owned()) {
                    return;
                }
                if q.is_empty() || name.to_lowercase().contains(&q) {
                    out.push(Candidate {
                        label: format!("@{name}"),
                        detail: String::new(),
                        insert: format!("<@{id}> "),
                    });
                }
            };
            if let Some(chat) = &s.chat
                && let Some(page) = chat.page()
            {
                for m in page.messages.iter().rev() {
                    add(&m.author.id, display_name(&m.author));
                }
            }
            for row in s.people.visible_rows() {
                if !row.status.is_empty() {
                    add(&row.id, &row.name);
                }
            }
            if let Some(directory) = s.directory() {
                for dm in &directory.direct {
                    for p in &dm.people {
                        add(&p.id, display_name(p));
                    }
                }
            }
        }
        TriggerKind::Channel => {
            if let Some(directory) = s.directory()
                && let Some(community) = s.home.community(directory)
            {
                for ch in &community.channels {
                    // Text / announcement channels (kind 0 or 5).
                    if (ch.kind == 0 || ch.kind == 5)
                        && (q.is_empty() || ch.name.to_lowercase().contains(&q))
                    {
                        out.push(Candidate {
                            label: format!("# {}", ch.name),
                            detail: String::new(),
                            insert: format!("<#{}> ", ch.id),
                        });
                    }
                }
            }
        }
        TriggerKind::Emoji => {
            let mut seen = HashSet::new();
            for &(name, glyph) in EMOJIS {
                if name.contains(&q) && seen.insert(glyph) {
                    out.push(Candidate {
                        label: format!("{glyph} :{name}:"),
                        detail: String::new(),
                        insert: format!("{glyph} "),
                    });
                }
            }
        }
    }
    out.truncate(MAX_ITEMS);
    if out.is_empty() {
        None
    } else {
        Some((trigger, out))
    }
}

impl State {
    /// Applies the chosen autocomplete candidate into the compose box.
    pub fn apply_completion(&mut self, trigger: &Trigger, insert: &str) -> bool {
        let Some(compose) = self.compose() else {
            return false;
        };
        let text = &compose.text.text;
        if trigger.start > trigger.end || trigger.end > text.len() {
            return false;
        }
        let mut next =
            String::with_capacity(text.len() - (trigger.end - trigger.start) + insert.len());
        next.push_str(&text[..trigger.start]);
        next.push_str(insert);
        let new_cursor = next.len();
        next.push_str(&text[trigger.end..]);
        compose.text.text = next;
        compose.text.cursor = new_cursor;
        compose.text.anchor = new_cursor;
        self.autocomplete.reset();
        true
    }

    /// Handles Up / Down / Tab / Enter / Escape while autocomplete is open.
    pub fn on_autocomplete_key(&mut self, key: &KeyEvent) -> bool {
        let Some((trigger, list)) = candidates(self) else {
            return false;
        };
        match key.key {
            Key::Down => {
                self.autocomplete.selected = (self.autocomplete.selected + 1) % list.len();
                true
            }
            Key::Up => {
                let len = list.len();
                self.autocomplete.selected = (self.autocomplete.selected + len - 1) % len;
                true
            }
            Key::Tab => {
                let idx = self.autocomplete.selected.min(list.len() - 1);
                let insert = list[idx].insert.clone();
                self.apply_completion(&trigger, &insert)
            }
            Key::Enter if !key.mods.shift => {
                let idx = self.autocomplete.selected.min(list.len() - 1);
                let insert = list[idx].insert.clone();
                self.apply_completion(&trigger, &insert)
            }
            Key::Escape => {
                self.autocomplete.dismissed = Some(trigger.start);
                true
            }
            _ => false,
        }
    }
}

/// Renders the inline autocomplete popup right above the compose box when active.
pub fn view(s: &State, k: &Kit) -> Option<El> {
    let (trigger, list) = candidates(s)?;
    let selected = s.autocomplete.selected.min(list.len() - 1);
    let mut box_el = col()
        .key("autocomplete")
        .role("listbox")
        .label("Sugestões")
        .w_full()
        .padding(4.0)
        .gap(2.0)
        .radius(k.radius.md)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base);
    for (i, item) in list.iter().enumerate() {
        let active = i == selected;
        let trig = trigger.clone();
        let insert = item.insert.clone();
        let mut line = row()
            .key(format!("ac-{i}"))
            .role("option")
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .radius(k.radius.sm)
            .child(
                text(item.label.clone())
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
            );
        if !item.detail.is_empty() {
            line = line.child(
                text(item.detail.clone())
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            );
        }
        if active {
            line = line.fill(k.c.bg_deep);
        } else {
            line = line.hover(k.c.bg_deep);
        }
        line = line.on_press(move |s: &mut State, _: &mut Tx| {
            s.apply_completion(&trig, &insert);
        });
        box_el = box_el.child(line);
    }
    Some(box_el)
}

/// Populates an active `@` mention autocomplete scene for screenshots and tests.
pub fn sample_scene(s: &mut State) {
    s.chat = Some(crate::app::sample_chat(crate::chat::samples()));
    if let Some(compose) = s.compose() {
        compose.text.text = "Oi @b".into();
        compose.text.cursor = compose.text.text.len();
        compose.text.anchor = compose.text.cursor;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_detects_member_channel_and_emoji_at_cursor() {
        let t = active_trigger("oi @bi", 6).unwrap();
        assert_eq!(t.kind, TriggerKind::Member);
        assert_eq!(t.start, 3);
        assert_eq!(t.query, "bi");

        let t = active_trigger("veja #ger", 9).unwrap();
        assert_eq!(t.kind, TriggerKind::Channel);
        assert_eq!(t.query, "ger");

        let t = active_trigger("legal :fes", 10).unwrap();
        assert_eq!(t.kind, TriggerKind::Emoji);
        assert_eq!(t.query, "fes");

        assert!(active_trigger("a:b", 3).is_none());
        assert!(active_trigger("oi :", 4).is_none());
        assert!(active_trigger("oi :festa:", 10).is_none());
    }

    #[test]
    fn tab_completes_member_channel_and_emoji_in_compose() {
        let spec = crate::app::spec();
        let (_, set) = spec
            .scenes
            .iter()
            .find(|(name, _)| *name == "chat-autocomplete")
            .unwrap();
        let mut state = State::new();
        set(&mut state);
        let tab = KeyEvent {
            key: Key::Tab,
            mods: rune::Mods::default(),
        };
        assert!(state.on_autocomplete_key(&tab));
        assert_eq!(state.compose().unwrap().text.text, "Oi <@2> ");

        // Channel autocomplete
        {
            let c = state.compose().unwrap();
            c.text.text = "vai em #ger".into();
            c.text.cursor = c.text.text.len();
        }
        assert!(state.on_autocomplete_key(&tab));
        assert_eq!(state.compose().unwrap().text.text, "vai em <#102> ");

        // Emoji autocomplete
        {
            let c = state.compose().unwrap();
            c.text.text = "boa :festa".into();
            c.text.cursor = c.text.text.len();
        }
        assert!(state.on_autocomplete_key(&tab));
        assert_eq!(state.compose().unwrap().text.text, "boa 🎉 ");
    }
}

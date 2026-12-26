//! Pinned messages for the open channel: viewing, jumping to, pinning, and unpinning.

use std::collections::{HashMap, HashSet};

use fluxer_red_net::Message;
use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::{app::State, message, session::Session};

#[derive(Default)]
pub struct Pins {
    pub open: bool,
    pub channel: Option<String>,
    pub loaded: PinsLoaded,
    /// IDs known to be pinned in the currently open channel.
    pub ids: HashSet<String>,
    /// Optimistic pin/unpin overrides for messages in the open channel.
    pub overrides: HashMap<String, bool>,
}

#[derive(Default)]
pub enum PinsLoaded {
    #[default]
    Idle,
    Loading,
    Ready(Vec<Message>),
    Failed,
}

impl Pins {
    pub fn clear(&mut self) {
        self.open = false;
        self.channel = None;
        self.loaded = PinsLoaded::Idle;
        self.ids.clear();
        self.overrides.clear();
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
}

impl State {
    pub fn open_pins(&mut self) {
        let Some(channel) = self.chat.as_ref().map(|c| c.channel.clone()) else {
            return;
        };
        let same = self.pins.channel.as_deref() == Some(channel.as_str());
        self.pins.open = true;
        if !same || matches!(self.pins.loaded, PinsLoaded::Idle | PinsLoaded::Failed) {
            self.pins.channel = Some(channel.clone());
            self.pins.loaded = PinsLoaded::Loading;
            if let (Some(service), Session::SignedIn { account, .. }) =
                (&self.service, &self.session)
            {
                service.pins(account.token.clone(), channel);
            }
        }
    }

    pub fn close_pins(&mut self) -> bool {
        if self.pins.open {
            self.pins.open = false;
            true
        } else {
            false
        }
    }

    pub fn is_pinned(&self, message: &Message) -> bool {
        if let Some(&pinned) = self.pins.overrides.get(&message.id) {
            return pinned;
        }
        let loaded_for_channel = self.chat.as_ref().is_some_and(|c| {
            self.pins.channel.as_deref() == Some(c.channel.as_str())
                && matches!(self.pins.loaded, PinsLoaded::Ready(_))
        });
        if loaded_for_channel {
            self.pins.ids.contains(&message.id)
        } else {
            message.pinned
        }
    }

    pub fn toggle_pin(&mut self, id: &str) {
        let Some(channel) = self.chat.as_ref().map(|c| c.channel.clone()) else {
            return;
        };
        let currently_pinned = self
            .message(id)
            .map_or_else(|| self.pins.is_pinned(id), |m| self.is_pinned(m));
        let pin = !currently_pinned;
        self.close_menu();
        if self.pins.channel.as_deref() != Some(channel.as_str()) {
            self.pins.channel = Some(channel.clone());
            self.pins.loaded = PinsLoaded::Idle;
            self.pins.ids.clear();
            self.pins.overrides.clear();
        }
        self.pins.overrides.insert(id.to_owned(), pin);
        // Optimistic update of known pinned IDs for the open channel.
        if pin {
            let snapshot = self.message(id).cloned();
            self.pins.ids.insert(id.to_owned());
            if let (PinsLoaded::Ready(list), Some(msg)) = (&mut self.pins.loaded, snapshot)
                && !list.iter().any(|m| m.id == msg.id)
            {
                list.insert(0, msg);
            }
        } else {
            self.pins.ids.remove(id);
            if let PinsLoaded::Ready(list) = &mut self.pins.loaded {
                list.retain(|m| m.id != id);
            }
        }
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.set_pin(account.token.clone(), channel, id.to_owned(), pin);
        }
    }

    pub fn on_pins(&mut self, channel: String, messages: Option<Vec<Message>>) {
        if self.pins.channel.as_deref() != Some(channel.as_str()) {
            return;
        }
        match messages {
            Some(list) => {
                self.pins.ids = list.iter().map(|m| m.id.clone()).collect();
                self.pins.overrides.clear();
                self.pins.loaded = PinsLoaded::Ready(list);
            }
            None => self.pins.loaded = PinsLoaded::Failed,
        }
    }

    pub fn on_pin_changed(&mut self, channel: String, id: String, pinned: bool, ok: bool) {
        if self.chat.as_ref().map(|c| c.channel.as_str()) != Some(channel.as_str()) {
            return;
        }
        if !ok {
            // Roll back optimistic state.
            self.pins.overrides.remove(&id);
            if pinned {
                self.pins.ids.remove(&id);
                if let PinsLoaded::Ready(list) = &mut self.pins.loaded {
                    list.retain(|m| m.id != id);
                }
            } else {
                self.pins.ids.insert(id);
            }
        }
    }

    /// Whether the signed-in account can pin/unpin messages in the open channel.
    pub fn can_manage_pins(&self) -> bool {
        self.open_channel().is_some_and(|ch| ch.can_pin)
    }
}

/// Toolbar button that opens the pinned messages dialog.
pub fn button(s: &State, k: &Kit) -> El {
    let label = if !s.pins.ids.is_empty() {
        format!("Fixadas ({})", s.pins.ids.len())
    } else {
        "Fixadas".to_owned()
    };
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut State, _: &mut Tx| s.open_pins())
        .build(k)
        .key("pins-button")
}

/// Pinned messages dialog overlay.
pub fn overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    if !s.pins.open {
        return;
    }
    let can_unpin = s.can_manage_pins();
    let mut body = col().w_full().padding(14.0).gap(10.0);
    match &s.pins.loaded {
        PinsLoaded::Idle | PinsLoaded::Loading => {
            body = body.child(
                text("Carregando mensagens fixadas…")
                    .font(k.ty.ui)
                    .color(k.c.text_muted),
            );
        }
        PinsLoaded::Failed => {
            body = body
                .child(
                    text("Não deu para carregar as mensagens fixadas.")
                        .font(k.ty.ui)
                        .color(k.c.danger.fg),
                )
                .child(
                    Button::new("Tentar de novo")
                        .variant(ButtonVariant::Ghost)
                        .on_press(|s: &mut State, _: &mut Tx| s.open_pins())
                        .build(k)
                        .key("pins-retry"),
                );
        }
        PinsLoaded::Ready(list) if list.is_empty() => {
            body = body.child(
                text("Nenhuma mensagem fixada neste canal.")
                    .font(k.ty.ui)
                    .color(k.c.text_muted),
            );
        }
        PinsLoaded::Ready(list) => {
            for item in list.iter().take(12) {
                let author = message::display_name(&item.author);
                let preview = if !item.source.is_empty() {
                    item.source.clone()
                } else if !item.embeds.is_empty() {
                    "[embed]".to_owned()
                } else if !item.files.is_empty() {
                    "[arquivo]".to_owned()
                } else {
                    "[mensagem]".to_owned()
                };
                let jump_id = item.id.clone();
                let mut actions = row().gap(6.0).child(
                    Button::new("Ir")
                        .variant(ButtonVariant::Ghost)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.close_pins();
                            s.jump_to_message(&jump_id, tx);
                        })
                        .build(k)
                        .key(format!("pin-jump-{}", item.id)),
                );
                if can_unpin {
                    let unpin_id = item.id.clone();
                    actions = actions.child(
                        Button::new("Desafixar")
                            .variant(ButtonVariant::Ghost)
                            .on_press(move |s: &mut State, _: &mut Tx| s.toggle_pin(&unpin_id))
                            .build(k)
                            .key(format!("pin-remove-{}", item.id)),
                    );
                }
                let card = col()
                    .key(format!("pin-{}", item.id))
                    .w_full()
                    .padding(10.0)
                    .gap(4.0)
                    .radius(k.radius.md)
                    .fill(k.c.bg_deep)
                    .border(1.0, k.c.border_muted)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.0)
                            .child(
                                text(author.to_owned())
                                    .font(k.ty.body_medium)
                                    .color(k.c.text_base)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(actions),
                    )
                    .child(
                        text(preview)
                            .font(k.ty.ui)
                            .color(k.c.text_muted)
                            .w_full()
                            .max_lines(3)
                            .wrap(),
                    );
                body = body.child(card);
            }
        }
    }
    body = body.child(
        row().w_full().justify_end().child(
            Button::new("Fechar")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut State, _: &mut Tx| {
                    s.close_pins();
                })
                .build(k)
                .key("pins-close"),
        ),
    );

    Dialog::new("pins", "Mensagens fixadas")
        .width(520.0)
        .fit()
        .open(true)
        .close_button(false)
        .on_close(|s: &mut State| {
            s.close_pins();
        })
        .child(body)
        .build(k, layer);
}

/// Populates the pinned messages dialog for headless scenes and tests.
pub fn sample_scene(s: &mut State) {
    let messages = crate::chat::samples();
    let pinned = vec![messages[0].clone(), messages[2].clone()];
    s.chat = Some(crate::app::sample_chat(messages));
    s.pins.channel = Some("102".into());
    s.pins.ids = pinned.iter().map(|m| m.id.clone()).collect();
    s.pins.loaded = PinsLoaded::Ready(pinned);
    s.pins.open = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_dialog_jumps_to_message_and_closes() {
        let spec = crate::app::spec();
        let (_, set) = spec
            .scenes
            .iter()
            .find(|(name, _)| *name == "chat-pins")
            .unwrap();
        let mut state = State::new();
        set(&mut state);
        let mut rt =
            rune::Runtime::new(state, spec.view, (800.0, 600.0), rune::Env::new(true, 1.0));
        rt.frame(1.0 / 60.0);
        let (x, y) = rt.find("pin-jump-1").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.pins.open);
        assert!(crate::chat::is_highlighted(&rt.state, "1"));
    }
}

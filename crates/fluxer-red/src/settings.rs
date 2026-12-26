//! The settings window.

pub mod loudness;
pub mod profile;

use rune::{El, Icon, KeyEvent, Tx, col, icon, row, text};
use rune_kit::{Dialog, IconButton, IconButtonVariant, Kit, SegmentedControl, Switch};

use crate::{
    app::State,
    prefs::{Density, FontSize, Prefs, Theme},
};

static GEAR: Icon = Icon {
    name: "fluxer-red-settings",
    view: 16.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M2 4.5h6m4 0h2M2 11.5h2m4 0h6"/><circle cx="10" cy="4.5" r="1.8"/><circle cx="6" cy="11.5" r="1.8"/></g>"#,
};

const BUTTON: &str = "settings-open";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Look,
    Notices,
    Profile,
    Community,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Look, Self::Notices, Self::Profile, Self::Community];

    fn name(self) -> &'static str {
        match self {
            Self::Look => "Aparência",
            Self::Notices => "Notificações",
            Self::Profile => "Perfil",
            Self::Community => "Comunidade",
        }
    }
}

/// The settings window, if it is open.
#[derive(Debug, Default)]
pub struct Settings {
    pub open: Option<Tab>,
    form: profile::Form,
}

impl State {
    pub fn open_settings(&mut self) {
        self.open_tab(self.settings.open.unwrap_or_default());
    }

    pub fn open_tab(&mut self, tab: Tab) {
        self.settings.open = Some(tab);
        if tab == Tab::Community {
            self.default_place();
        }
    }

    pub fn close_settings(&mut self) {
        self.settings.open = None;
        // What came behind the window is seen only now.
        self.mark_read();
    }

    pub fn change_prefs(&mut self, change: impl FnOnce(&mut Prefs), tx: &mut Tx) {
        self.prefs.change(change);
        tx.set_color_scheme(self.prefs.now.theme.scheme());
        if !self.prefs.now.notify {
            self.alerts.clear_notices();
        }
    }
}

/// ⌘, or Ctrl+,
pub fn is_shortcut(key: &KeyEvent) -> bool {
    key.is_command(',') && !key.mods.shift && !key.mods.alt
}

pub fn button(k: &Kit) -> El {
    IconButton::from_el(icon(&GEAR, 16.0).color(k.c.text_muted))
        .variant(IconButtonVariant::Ghost)
        .label("Configurações")
        .on_press(|s: &mut State, _: &mut Tx| s.open_settings())
        .build(k)
        .key(BUTTON)
}

pub fn overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some(tab) = s.settings.open else {
        return;
    };
    let mut popups = Vec::new();
    let page = match tab {
        Tab::Look => look(s, k),
        Tab::Notices => notices(s, k),
        Tab::Profile => profile::page(s, k),
        Tab::Community => profile::community(s, k, &mut popups),
    };
    let mut body = col()
        .w_full()
        .px(16.0)
        .pb(16.0)
        .gap(20.0)
        .child(choice(
            "settings-tabs",
            "Seções",
            &Tab::ALL,
            tab,
            Tab::name,
            |s, tab, _| s.open_tab(tab),
            k,
        ))
        .child(page.key(format!("settings-{tab:?}")));
    if s.prefs.unsaved {
        body = body.child(
            hint(
                "Não deu para salvar. A mudança vale só até você fechar o app.",
                k,
            )
            .key("settings-unsaved")
            .color(k.c.danger.fg),
        );
    }
    Dialog::new("settings", "Configurações")
        .width(460.0)
        .fit()
        .body_scrollable(true)
        .open(true)
        .close_label("Fechar")
        .content_key("settings-panel")
        .focus_return(BUTTON)
        .on_close(State::close_settings)
        .child(body)
        .build(k, layer);
    layer.append(&mut popups);
}

fn look(s: &State, k: &Kit) -> El {
    let prefs = s.prefs.now;
    col()
        .w_full()
        .gap(18.0)
        .child(field(
            "Tema",
            choice(
                "theme",
                "Tema",
                &Theme::ALL,
                prefs.theme,
                |theme| match theme {
                    Theme::System => "Do sistema",
                    Theme::Light => "Claro",
                    Theme::Dark => "Escuro",
                },
                |s, theme, tx| s.change_prefs(|p| p.theme = theme, tx),
                k,
            ),
            k,
        ))
        .child(field(
            "Tamanho da fonte",
            choice(
                "font",
                "Tamanho da fonte",
                &FontSize::ALL,
                prefs.font,
                |font| match font {
                    FontSize::Small => "Pequena",
                    FontSize::Normal => "Normal",
                    FontSize::Large => "Grande",
                    FontSize::Huge => "Maior",
                },
                |s, font, tx| s.change_prefs(|p| p.font = font, tx),
                k,
            ),
            k,
        ))
        .child(field(
            "Espaço entre as mensagens",
            choice(
                "density",
                "Espaço entre as mensagens",
                &Density::ALL,
                prefs.density,
                |density| match density {
                    Density::Cozy => "Confortável",
                    Density::Compact => "Compacto",
                },
                |s, density, tx| s.change_prefs(|p| p.density = density, tx),
                k,
            ),
            k,
        ))
}

fn notices(s: &State, k: &Kit) -> El {
    let prefs = s.prefs.now;
    let mut page = col().w_full().gap(16.0).child(switch(
        "notify",
        "Avisar de mensagens novas",
        "Vale só neste computador.",
        prefs.notify,
        |s, tx| s.change_prefs(|p| p.notify ^= true, tx),
        k,
    ));
    if prefs.notify {
        page = page.child(switch(
            "preview",
            "Mostrar o texto da mensagem",
            "Sem isso, a notificação diz só de quem é e de onde vem.",
            prefs.preview,
            |s, tx| s.change_prefs(|p| p.preview ^= true, tx),
            k,
        ));
    }
    page
}

fn switch(
    key: &str,
    name: &str,
    about: &str,
    on: bool,
    toggle: fn(&mut State, &mut Tx),
    k: &Kit,
) -> El {
    row()
        .w_full()
        .items_center()
        .gap(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(name.to_owned())
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .w_full()
                        .wrap(),
                )
                .child(hint(about, k))
                .a11y_hidden(),
        )
        .child(
            Switch::new(on)
                .key(key)
                .label(name)
                .hide_label()
                .on_toggle_tx(toggle)
                .build(k),
        )
}

fn field(name: &str, control: El, k: &Kit) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(
            text(name.to_owned())
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .a11y_hidden(),
        )
        .child(control)
}

fn hint(words: &str, k: &Kit) -> El {
    text(words.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .w_full()
        .wrap()
}

/// One of a few values. Each segment has the key `{key}-{index}`.
fn choice<T: Copy + PartialEq + 'static>(
    key: &str,
    label: &str,
    all: &'static [T],
    now: T,
    name: impl Fn(T) -> &'static str,
    pick: fn(&mut State, T, &mut Tx),
    k: &Kit,
) -> El {
    let names: Vec<&str> = all.iter().map(|one| name(*one)).collect();
    let mut control = SegmentedControl::new(&names, all.iter().position(|one| *one == now))
        .key(key)
        .label(label)
        .fit()
        .scrolls(true);
    for i in 0..all.len() {
        control = control.segment_key(i, format!("{key}-{i}"));
    }
    control
        .on_pick(move |s: &mut State, i, tx: &mut Tx| pick(s, all[i], tx))
        .build(k)
}

#[cfg(test)]
mod tests;

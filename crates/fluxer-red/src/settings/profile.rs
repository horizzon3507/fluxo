//! The account's status, its profile and its name in each community.

use fluxer_red_net::{Change, CustomStatus, NetError, Own, Rules, Volume};
use jiff::Timestamp;
use rune::{Color, El, TextEdit, Tx, col, row};
use rune_kit::{
    Button, ButtonVariant, Field, Kit, Select, SelectAppearance, SelectOption, SelectState,
    TextArea, TextInput,
};

use crate::{app::State, compose, session::Session};

use super::{
    choice, field, hint,
    loudness::{self, Picker},
};

const CUSTOM_LIMIT: usize = 128;
const NAME_LIMIT: usize = 32;
const PRONOUNS_LIMIT: usize = 40;
const BIO_LIMIT: usize = 320;

/// The ID of the option for direct messages. No community has it.
const DIRECT: &str = "direct";

const STATUSES: [&str; 4] = ["online", "idle", "dnd", "invisible"];

/// A text being changed, and the one the server has.
#[derive(Debug, Default)]
struct Draft {
    edit: TextEdit,
    saved: String,
}

impl Draft {
    /// Takes in what the server has now, unless the person was writing something else.
    fn sync(&mut self, now: &str) {
        let settled = now != self.saved && (!self.changed() || self.words() == now);
        if self.edit.text == self.saved || settled {
            self.edit = TextEdit::new(now);
        }
        self.saved = now.to_owned();
    }

    fn words(&self) -> &str {
        self.edit.text.trim()
    }

    fn changed(&self) -> bool {
        self.words() != self.saved
    }
}

#[derive(Debug, Default)]
pub struct Form {
    custom: Draft,
    name: Draft,
    pronouns: Draft,
    bio: Draft,
    nick: Draft,
    /// The community of the nickname on the screen.
    pub place: Option<String>,
    pub places: SelectState,
    pub loudness: Picker,
    /// The status just chosen, until the server says it.
    status: Option<String>,
    /// What the server didn't answer yet.
    sent: Vec<Change>,
    trouble: Option<String>,
}

impl Form {
    pub fn sync(&mut self, own: &Own) {
        if !self.sending_status() {
            self.status = None;
        }
        self.custom.sync(&own.custom.text);
        self.name.sync(&own.name);
        self.pronouns.sync(&own.pronouns);
        self.bio.sync(&own.bio);
        self.sync_nick(own);
        self.loudness.sync(own);
    }

    #[cfg(test)]
    pub fn sent(&self) -> &[Change] {
        &self.sent
    }

    fn sending_status(&self) -> bool {
        let mut sent = self.sent.iter();
        sent.any(|change| matches!(change, Change::Status(_)))
    }

    fn sync_nick(&mut self, own: &Own) {
        let nick = self.place.as_ref().and_then(|id| own.nicks.get(id));
        self.nick.sync(nick.map_or("", String::as_str));
    }

    fn open(&mut self, place: String, own: &Own) {
        if self.place.as_ref() != Some(&place) {
            self.place = Some(place);
            self.nick = Draft::default();
            self.loudness.moved();
            self.sync_nick(own);
            self.trouble = None;
        }
    }

    /// What the button would send.
    fn changes(&self, own: &Own) -> Vec<Change> {
        let mut changes = vec![];
        if self.custom.changed() {
            let custom = match self.custom.words() {
                "" => CustomStatus::default(),
                text => CustomStatus {
                    text: text.into(),
                    // The server refuses a time that is over.
                    until: Some(own.custom.until.clone())
                        .filter(|until| until.parse().is_ok_and(|end| Timestamp::now() < end))
                        .unwrap_or_default(),
                    ..own.custom.clone()
                },
            };
            changes.push(Change::Custom(custom));
        }
        if self.name.changed() || self.pronouns.changed() || self.bio.changed() {
            changes.push(Change::Profile {
                name: self.name.words().into(),
                pronouns: self.pronouns.words().into(),
                bio: self.bio.words().into(),
            });
        }
        changes
    }
}

impl State {
    pub fn on_own(&mut self, own: Own) {
        if let Session::SignedIn { account, .. } = &mut self.session {
            account.user.username.clone_from(&own.username);
            account.user.global_name = Some(own.name.clone()).filter(|name| !name.is_empty());
            account.user.avatar = Some(own.avatar.clone()).filter(|hash| !hash.is_empty());
        }
        self.settings.form.sync(&own);
        self.own = Some(own);
        self.show_avatars();
    }

    pub fn change(&mut self, change: Change) {
        if let (
            Some(service),
            Session::SignedIn {
                attempt, account, ..
            },
        ) = (&mut self.service, &self.session)
        {
            service.change(*attempt, account.token.clone(), change.clone());
        }
        self.settings.form.trouble = None;
        self.settings.form.sent.push(change);
    }

    pub fn on_changed(&mut self, change: &Change, result: Result<(), NetError>) {
        let form = &mut self.settings.form;
        if let Some(at) = form.sent.iter().position(|sent| sent == change) {
            form.sent.remove(at);
        }
        if let Err(error) = &result {
            if matches!(change, Change::Volume { .. } | Change::Channels { .. }) {
                form.loudness.failed();
            }
            form.trouble = Some(compose::explain(error));
        }
        if let Change::Status(sent) = change {
            let known = self.own.as_ref().is_some_and(|own| own.status == *sent);
            match form.status.clone() {
                Some(next) if next != *sent => self.change(Change::Status(next)),
                _ if known || result.is_err() => form.status = None,
                _ => {}
            }
        }
    }

    /// The status to show: the one just chosen, or the one the server has.
    pub fn status(&self) -> Option<&str> {
        let own = self.own.as_ref()?;
        let over = own
            .status_until
            .parse::<Timestamp>()
            .is_ok_and(|end| end <= Timestamp::now());
        let now = match own.status_after.as_str() {
            _ if !over => &own.status,
            "" => "online",
            after => after,
        };
        Some(self.settings.form.status.as_deref().unwrap_or(now))
    }

    fn set_status(&mut self, status: &str) {
        if self.status() != Some(status) {
            let form = &mut self.settings.form;
            form.status = Some(status.to_owned());
            // Two at once could arrive in the other order. `on_changed` sends the last choice.
            if !form.sending_status() {
                self.change(Change::Status(status.to_owned()));
            }
        }
    }

    fn save_profile(&mut self) {
        let form = &self.settings.form;
        let Some(own) = self.own.as_ref().filter(|_| form.sent.is_empty()) else {
            return;
        };
        for change in form.changes(own) {
            self.change(change);
        }
    }

    fn save_nick(&mut self) {
        let form = &self.settings.form;
        if form.sent.is_empty()
            && form.nick.changed()
            && let Some(community) = form.place.clone()
        {
            let nick = form.nick.words().to_owned();
            self.change(Change::Nick { community, nick });
        }
    }

    pub fn choose_place(&mut self, id: &str) {
        if let Some(own) = &self.own {
            self.settings.form.open(id.to_owned(), own);
        }
    }

    /// The community on the screen, or the first one.
    pub fn default_place(&mut self) {
        let Some(directory) = self.directory() else {
            return;
        };
        let listed = |id: &&String| {
            // Empty for the direct messages.
            id.is_empty() || directory.communities.iter().any(|c| c.id == **id)
        };
        let known = self.settings.form.place.as_ref().filter(listed);
        let place = known
            .or_else(|| self.home.community(directory).map(|c| &c.id))
            .or_else(|| directory.communities.first().map(|c| &c.id))
            .cloned();
        match place {
            Some(place) => self.choose_place(&place),
            None => self.choose_place(""),
        }
    }
}

pub fn status_name(status: &str) -> &'static str {
    match status {
        "idle" => "Ausente",
        "dnd" => "Não perturbe",
        "invisible" => "Invisível",
        _ => "Online",
    }
}

pub fn status_dot(status: &str, k: &Kit) -> El {
    let dot = row().w(8.0).h(8.0).radius(4.0).shrink_by(0.0);
    let filled = |color: Color| dot.fill(color);
    match status {
        "idle" => filled(k.c.warning.icon),
        "dnd" => filled(k.c.danger.icon),
        "invisible" | "offline" => row()
            .w(8.0)
            .h(8.0)
            .radius(4.0)
            .shrink_by(0.0)
            .border(1.5, k.c.text_muted),
        _ => filled(k.c.success.icon),
    }
    .a11y_hidden()
}

pub fn page(s: &State, k: &Kit) -> El {
    let Some(own) = &s.own else {
        return waiting(k);
    };
    let form = &s.settings.form;
    let now = s
        .status()
        .and_then(|now| STATUSES.iter().find(|one| **one == now));
    let line =
        |key: &str, label: &str, draft: &Draft, limit, edit: fn(&mut State) -> &mut TextEdit| {
            Field::new()
                .label(label)
                .control(
                    TextInput::new(&draft.edit)
                        .label(label)
                        .width(None)
                        .max_len(limit)
                        .on_edit(edit)
                        .on_submit(|s: &mut State, _: &mut Tx| s.save_profile())
                        .build(k)
                        .key(key),
                )
                .build(k)
        };
    col()
        .w_full()
        .gap(18.0)
        .child(field(
            "Status",
            choice(
                "status",
                "Status",
                &STATUSES,
                now.copied().unwrap_or("online"),
                status_name,
                |s, status, _| s.set_status(status),
                k,
            ),
            k,
        ))
        .child(line(
            "custom",
            "Mensagem de status",
            &form.custom,
            CUSTOM_LIMIT,
            |s| &mut s.settings.form.custom.edit,
        ))
        .child(line(
            "display-name",
            "Nome de exibição",
            &form.name,
            NAME_LIMIT,
            |s| &mut s.settings.form.name.edit,
        ))
        .child(line(
            "pronouns",
            "Pronomes",
            &form.pronouns,
            PRONOUNS_LIMIT,
            |s| &mut s.settings.form.pronouns.edit,
        ))
        .child(
            Field::new()
                .label("Sobre você")
                .control(
                    TextArea::new(&form.bio.edit)
                        .label("Sobre você")
                        .width(None)
                        .auto_grow(2, 5)
                        .max_len(BIO_LIMIT)
                        .on_edit(|s: &mut State| &mut s.settings.form.bio.edit)
                        .build(k)
                        .key("bio"),
                )
                .build(k),
        )
        .child(save(
            form,
            !form.changes(own).is_empty(),
            |s, _| s.save_profile(),
            k,
        ))
}

/// The settings of one community. The list of communities opens over the window, in `layer`.
pub fn community(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let (Some(own), Some(directory)) = (&s.own, s.directory()) else {
        return waiting(k);
    };
    let form = &s.settings.form;
    let Some(place) = &form.place else {
        return waiting(k);
    };
    let direct = SelectOption::new(DIRECT, "Mensagens diretas");
    let options = directory.communities.iter().map(|c| {
        let name = match c.name.as_str() {
            "" => "Comunidade sem nome",
            name => name,
        };
        SelectOption::new(c.id.clone(), name)
    });
    let current = if place.is_empty() { DIRECT } else { place };
    let select = Select::options("place-select", options.chain([direct]))
        .label("Comunidade")
        .current(Some(current))
        .appearance(SelectAppearance::Field)
        .fill()
        .open_state(&form.places, |s: &mut State| &mut s.settings.form.places)
        .on_choose(|s: &mut State, id, _| {
            s.choose_place(if id == DIRECT { "" } else { id });
        })
        .build(k, layer);
    let mut page = col()
        .w_full()
        .gap(18.0)
        .child(field("Comunidade", select, k))
        .children(loudness::view(s, own, place, k, layer));
    if place.is_empty() {
        if let Some(trouble) = &form.trouble {
            page = page.child(trouble_line(trouble, k));
        }
        return page;
    }
    if own.fixed.contains(place) {
        return page.child(hint("Esta comunidade não deixa você mudar o apelido.", k));
    }
    let name = match own.name.as_str() {
        "" => &own.username,
        name => name,
    };
    page.child(
        Field::new()
            .label("Apelido")
            .suffix("Sem apelido, vale o seu nome de exibição.")
            .control(
                TextInput::new(&form.nick.edit)
                    .label("Apelido")
                    .placeholder(name)
                    .width(None)
                    .max_len(NAME_LIMIT)
                    .on_edit(|s: &mut State| &mut s.settings.form.nick.edit)
                    .on_submit(|s: &mut State, _: &mut Tx| s.save_nick())
                    .build(k)
                    .key("nick"),
            )
            .build(k),
    )
    .child(save(form, form.nick.changed(), |s, _| s.save_nick(), k))
}

fn waiting(k: &Kit) -> El {
    hint("Esperando a conexão com o Fluxer…", k)
}

fn trouble_line(trouble: &str, k: &Kit) -> El {
    hint(trouble, k)
        .key("trouble")
        .color(k.c.danger.fg)
        .role("alert")
}

/// The button, and what went wrong the last time.
fn save(form: &Form, changed: bool, press: fn(&mut State, &mut Tx), k: &Kit) -> El {
    let busy = !form.sent.is_empty();
    let mut line = row().w_full().items_center().gap(12.0);
    if let Some(trouble) = &form.trouble {
        line = line.child(trouble_line(trouble, k).grow(1.0).min_w(0.0));
    } else {
        line = line.child(row().grow(1.0));
    }
    line.child(
        Button::new(if busy { "Salvando…" } else { "Salvar" })
            .variant(ButtonVariant::Submit)
            .disabled(busy || !changed)
            .on_press(press)
            .build(k)
            .key("save"),
    )
}

pub fn sample() -> Own {
    Own {
        username: "marina".into(),
        name: "Marina".into(),
        avatar: "ava-marina".into(),
        bio: "Leio de tudo.\nModero o Fluxer em Português.".into(),
        pronouns: "ela/dela".into(),
        status: "dnd".into(),
        status_until: String::new(),
        status_after: String::new(),
        custom: CustomStatus {
            text: "Lendo até as 18h".into(),
            ..CustomStatus::default()
        },
        nicks: [("10".into(), "Mari".into())].into(),
        fixed: vec!["11".into()],
        rules: [(
            "10".into(),
            Rules {
                version: 1,
                channels: [(
                    "100".into(),
                    Volume {
                        muted: true,
                        ..Volume::default()
                    },
                )]
                .into(),
                ..Rules::default()
            },
        )]
        .into(),
    }
}

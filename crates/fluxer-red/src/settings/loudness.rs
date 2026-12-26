//! What the account hears of a community or a channel. It is the same in every client.

use std::fmt::Write as _;

use fluxer_red_net::{Change, Channel, Own, Rules, Volume};
use jiff::{Timestamp, ToSpan};
use rune::{El, Icon, Tx, col, icon};
use rune_kit::{
    IconButton, IconButtonVariant, Kit, Select, SelectAppearance, SelectOption, SelectState,
};

use crate::{
    app::State,
    home,
    session::{Link, Session},
};

use super::{Tab, choice, field, hint};

static BELL: Icon = Icon {
    name: "fluxer-red-bell",
    view: 16.0,
    body: r#"<path d="M8 2a3.8 3.8 0 0 0-3.8 3.8c0 3.6-1.5 4.7-1.5 5.4h10.6c0-.7-1.5-1.8-1.5-5.4A3.8 3.8 0 0 0 8 2ZM6.7 13.6a1.5 1.5 0 0 0 2.6 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// The ID of the option for the whole community. No channel has it.
const WHOLE: &str = "whole";
const ON: &str = "on";
const FOREVER: &str = "forever";

/// The same times as in the official client, in minutes.
const TIMES: [(i64, &str); 8] = [
    (15, "Por 15 minutos"),
    (30, "Por 30 minutos"),
    (60, "Por 1 hora"),
    (180, "Por 3 horas"),
    (240, "Por 4 horas"),
    (480, "Por 8 horas"),
    (1440, "Por 24 horas"),
    (4320, "Por 3 dias"),
];

const LEVELS: [u64; 4] = [Volume::INHERIT, 0, 1, 2];

#[derive(Debug, Default)]
pub struct Picker {
    /// The channel to change, or none for the whole community.
    channel: Option<String>,
    channels: SelectState,
    mutes: SelectState,
    /// The place just changed and the version it had. The next change starts from the new version, or
    /// it would undo this one.
    waiting: Option<(String, u64)>,
}

impl Picker {
    pub fn sync(&mut self, own: &Own) {
        if let Some((place, version)) = &self.waiting
            && version_of(own, place) != *version
        {
            self.waiting = None;
        }
    }

    pub fn failed(&mut self) {
        self.waiting = None;
    }

    pub fn moved(&mut self) {
        self.channel = None;
    }
}

fn version_of(own: &Own, place: &str) -> u64 {
    own.rules.get(place).map_or(0, |rules| rules.version)
}

fn is_muted(volume: &Volume) -> bool {
    volume.muted
        && (volume.until.is_empty()
            || volume
                .until
                .parse()
                .map_or(true, |end| Timestamp::now() < end))
}

impl State {
    /// Opens the settings of a channel, or of a whole community. An empty `place` is the direct messages.
    pub fn open_loudness(&mut self, place: &str, channel: Option<String>) {
        self.choose_place(place);
        self.settings.form.loudness.channel = channel;
        self.open_tab(Tab::Community);
    }

    /// Whether the channel, or the category it is in, is muted.
    pub fn is_muted(&self, place: &str, channel: &Channel) -> bool {
        let rules = self.own.as_ref().and_then(|own| own.rules.get(place));
        rules.is_some_and(|rules| {
            [&channel.id, &channel.parent]
                .into_iter()
                .filter_map(|id| rules.channels.get(id))
                .any(is_muted)
        })
    }

    /// The channel to change, if it is still there.
    fn loudness_channel(&self) -> Option<&Channel> {
        let form = &self.settings.form;
        let (id, place) = (form.loudness.channel.as_ref()?, form.place.as_ref()?);
        let directory = self.directory()?;
        let community = directory.communities.iter().find(|c| c.id == *place);
        let list = community.map_or(&directory.direct, |c| &c.channels);
        list.iter().find(|c| c.id == *id)
    }

    fn is_live(&self) -> bool {
        matches!(
            &self.session,
            Session::SignedIn {
                link: Link::Live(_),
                ..
            }
        )
    }

    fn change_volume(&mut self, change: impl FnOnce(&mut Volume)) {
        let channel = self.loudness_channel().map(|c| c.id.clone());
        let live = self.is_live();
        let form = &mut self.settings.form;
        let (Some(own), Some(community)) = (&self.own, form.place.clone()) else {
            return;
        };
        // Without the connection these rules can be old, and sending them would undo what is new.
        if !live || form.loudness.waiting.is_some() {
            return;
        }
        let rules = own.rules.get(&community).cloned().unwrap_or_default();
        let mut volume = volume_of(&rules, channel.as_deref());
        let old = volume.clone();
        change(&mut volume);
        if volume == old {
            return;
        }
        form.loudness.waiting = Some((community.clone(), rules.version));
        let change = match channel {
            None => Change::Volume { community, volume },
            Some(channel) => {
                let mut channels = rules.channels;
                channels.insert(channel, volume);
                Change::Channels {
                    community,
                    channels,
                }
            }
        };
        self.change(change);
    }

    fn mute(&mut self, choice: &str) {
        let minutes: Option<i64> = choice.parse().ok();
        self.change_volume(|volume| {
            volume.muted = choice != ON;
            volume.until.clear();
            volume.window = 0;
            if let Some(minutes) = minutes {
                let end = Timestamp::now() + minutes.minutes();
                volume.window = minutes * 60_000;
                volume.until = Timestamp::from_millisecond(end.as_millisecond())
                    .unwrap_or(end)
                    .to_string();
            }
        });
    }
}

fn volume_of(rules: &Rules, channel: Option<&str>) -> Volume {
    match channel {
        None => rules.volume.clone(),
        Some(id) => rules.channels.get(id).cloned().unwrap_or_default(),
    }
}

/// Opens the settings of the channel on the screen.
pub fn button(place: &str, channel: &Channel, k: &Kit) -> El {
    let (place, id) = (place.to_owned(), channel.id.clone());
    IconButton::from_el(icon(&BELL, 16.0).color(k.c.text_muted))
        .variant(IconButtonVariant::Ghost)
        .label("Avisos deste canal")
        .on_press(move |s: &mut State, _: &mut Tx| s.open_loudness(&place, Some(id.clone())))
        .build(k)
        .key("loudness-open")
}

pub fn view(s: &State, own: &Own, place: &str, k: &Kit, layer: &mut Vec<El>) -> Option<El> {
    let directory = s.directory()?;
    let community = directory.communities.iter().find(|c| c.id == place);
    let list = community.map_or(&directory.direct, |c| &c.channels);
    let picker = &s.settings.form.loudness;
    let channel = s.loudness_channel();
    let whole = if community.is_some() {
        "Toda a comunidade"
    } else {
        "Todas as mensagens diretas"
    };
    let options = std::iter::once(SelectOption::new(WHOLE, whole)).chain(
        list.iter()
            .filter(|c| c.kind != home::LINK)
            .map(|c| SelectOption::new(c.id.clone(), home::channel_name(c, community.is_some()))),
    );
    let scope = Select::options("scope-select", options)
        .label("Avisos de")
        .current(Some(channel.map_or(WHOLE, |c| c.id.as_str())))
        .appearance(SelectAppearance::Field)
        .fill()
        .max_height(280.0)
        .open_state(&picker.channels, |s: &mut State| {
            &mut s.settings.form.loudness.channels
        })
        .on_choose(|s: &mut State, id, _| {
            s.settings.form.loudness.channel = (id != WHOLE).then(|| id.to_owned());
        })
        .build(k, layer);

    let rules = own.rules.get(place).cloned().unwrap_or_default();
    let volume = volume_of(&rules, channel.map(|c| c.id.as_str()));
    let muted = is_muted(&volume);
    let mut mutes = vec![SelectOption::new(ON, "Não")];
    mutes.extend(TIMES.map(|(minutes, name)| SelectOption::new(minutes.to_string(), name)));
    mutes.push(SelectOption::new(FOREVER, "Até eu ligar de novo"));
    let now = match (muted, volume.until.is_empty()) {
        (false, _) => Some(ON),
        (true, true) => Some(FOREVER),
        (true, false) => None,
    };
    let mute = Select::options("mute-select", mutes)
        .label("Silenciar")
        .current(now)
        .placeholder(until(s, &volume))
        .appearance(SelectAppearance::Field)
        .fill()
        .disabled(picker.waiting.is_some() || !s.is_live())
        .max_height(280.0)
        .open_state(&picker.mutes, |s: &mut State| {
            &mut s.settings.form.loudness.mutes
        })
        .on_choose(|s: &mut State, id, _| s.mute(id))
        .build(k, layer);
    let mut page = col()
        .w_full()
        .gap(18.0)
        .child(field("Avisos de", scope, k))
        .child(field("Silenciar", mute, k));
    if community.is_some() {
        page = page.child(field(
            "Avisar de",
            choice(
                "level",
                "Avisar de",
                &LEVELS,
                volume.level,
                |level| match level {
                    0 => "Tudo",
                    1 => "Menções",
                    2 => "Nada",
                    _ => "Padrão",
                },
                |s, level, _| s.change_volume(|volume| volume.level = level),
                k,
            ),
            k,
        ));
    }
    let mut words = String::from(if s.is_live() {
        "Vale também no cliente oficial."
    } else {
        "Reconectando ao Fluxer… Dá para mudar quando a conexão voltar."
    });
    if channel.is_some() && is_muted(&rules.volume) {
        let _ = write!(words, " {whole} já está em silêncio.");
    }
    Some(page.child(hint(&words, k).key("loudness-note")))
}

fn until(s: &State, volume: &Volume) -> String {
    volume.until.parse::<Timestamp>().map_or_else(
        |_| "Silenciado".into(),
        |end| {
            let end = end.to_zoned_datetime(s.zone.clone());
            format!(
                "Até {:02}/{:02} às {:02}:{:02}",
                end.day(),
                end.month(),
                end.hour(),
                end.minute()
            )
        },
    )
}

#[cfg(test)]
mod tests;

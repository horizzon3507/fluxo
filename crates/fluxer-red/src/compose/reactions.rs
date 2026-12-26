//! Reactions to messages: the ones below each message, the searchable emoji picker,
//! and the "Quem reagiu" view with own and moderator reaction removal.

use fluxer_red_net::{Emoji, Message, NetError, Page, Person, Reaction, ServerEmoji};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, Popover, TextArea};

use super::{FIELD, Refusal, menu_key, problem, refusal, status, why};
use crate::{app::State, avatars, chat::Loaded, message, service::Write, session::Session};

/// Standard Unicode emojis with screen-reader name and search keywords.
const CHOICES: &[(&str, &str, &str)] = &[
    ("👍", "joinha", "sim legal ok curtir like thumbsup +1"),
    ("❤️", "coração", "amor coracao vermelho heart love"),
    ("😂", "chorando de rir", "risada haha kkk laugh joy"),
    ("😮", "surpresa", "uau choque wow open mouth"),
    ("😢", "triste", "choro lagrima sad cry"),
    ("😡", "com raiva", "bravo furioso angry mad"),
    ("🎉", "festa", "parabens comemorar party tada"),
    ("🔥", "fogo", "quente top fire lit"),
    ("👎", "não gostei", "nao ruim dislike thumbsdown -1"),
    ("👏", "palmas", "aplausos parabens clap"),
    ("🙏", "obrigado", "por favor rezar gratidao pray thanks"),
    ("🙌", "mãos para cima", "viva celebrar hooray hands"),
    ("👀", "olhos", "olhando vendo espiar eyes"),
    ("💯", "cem", "perfeito 100 hundred"),
    ("✅", "feito", "certo ok check verde"),
    ("❌", "xis", "erro nao cancelar cross x"),
    ("😀", "sorriso", "feliz alegre grin smile"),
    ("😅", "suando de rir", "alivio nervoso sweat smile"),
    ("😉", "piscadela", "piscar wink"),
    ("😍", "apaixonado", "amor olhos coracao heart eyes"),
    ("🥰", "com corações", "carinho amado smiling hearts"),
    ("😎", "de óculos escuros", "descolado legal cool sunglasses"),
    ("🤔", "pensando", "duvida refletir thinking hmm"),
    ("🙄", "revirando os olhos", "tedio eyeroll"),
    ("😴", "dormindo", "sono cansado sleep zzz"),
    ("😭", "chorando", "muito triste sob cry"),
    ("😱", "com medo", "susto grito scream fear"),
    ("🤯", "mente explodindo", "chocado incrivel mind blown"),
    ("🤝", "aperto de mãos", "acordo combinado handshake"),
    ("💪", "força", "forte musculo forca muscle"),
    ("👋", "tchau", "oi ola acenar wave"),
    ("👌", "ok", "perfeito certo beleza"),
    ("🚀", "foguete", "lancamento rapido rocket launch"),
    ("⭐", "estrela", "favorito destaque star"),
    ("💡", "ideia", "lampada dica idea bulb"),
    ("🎂", "bolo", "aniversario festa cake birthday"),
    ("☕", "café", "cafe bebida manha coffee"),
    ("🐛", "inseto", "bug erro bicho"),
    ("💜", "coração roxo", "amor roxo purple heart"),
    ("🌱", "broto", "planta natureza crescer seedling"),
    ("😄", "sorrindo", "feliz contente smile happy"),
    ("😁", "sorriso aberto", "alegre dentes grin"),
    ("🤣", "rolando de rir", "gargalhada rofl kkk"),
    ("🙂", "levemente sorridente", "ok simpatico slight smile"),
    ("🙃", "de cabeça para baixo", "ironia upside down"),
    ("😇", "anjo", "inocente santo angel"),
    ("🤩", "encantado", "estrelas uau star struck"),
    ("😘", "mandando beijo", "beijo carinho kiss"),
    ("😋", "delícia", "comida gostoso yum"),
    ("😜", "língua para fora", "brincadeira wink tongue"),
    ("🤪", "maluco", "doido zany"),
    ("🤨", "desconfiado", "suspeito raised eyebrow"),
    ("😐", "neutro", "indiferente neutral"),
    ("😶", "sem palavras", "silencio mudo"),
    ("😏", "sorriso maroto", "smirk"),
    ("😒", "sem graça", "chateado unamused"),
    ("😬", "sem jeito", "tenso grimace"),
    ("😌", "aliviado", "calmo paz relieved"),
    ("😔", "cabisbaixo", "triste pensive"),
    ("🤒", "doente", "febre termometro sick"),
    ("🤧", "espirrando", "gripe resfriado sneeze"),
    ("🥵", "com calor", "quente suando hot"),
    ("🥶", "com frio", "gelado congelando cold"),
    ("🥳", "festejando", "aniversario festa party"),
    ("🥺", "pidão", "fofo por favor pleading"),
    ("😤", "bufando", "raiva orgulho triumph"),
    ("🤬", "xingando", "furioso raiva cursing"),
    ("😈", "diabinho", "travesso devil"),
    ("💀", "caveira", "morto rindo skull"),
    ("💩", "cocô", "coco brincadeira poop"),
    ("🤡", "palhaço", "palhaco clown"),
    ("👻", "fantasma", "halloween ghost"),
    ("🤖", "robô", "robo bot ai"),
    ("🫶", "mãos em coração", "carinho amor heart hands"),
    ("✌️", "paz e amor", "vitoria dois peace victory"),
    ("🤞", "dedos cruzados", "sorte torcendo crossed fingers"),
    ("🤙", "shaka", "beleza liga call me"),
    ("🫡", "continência", "respeito sim senhor salute"),
    ("🤦", "mão na cara", "vergonha erro facepalm"),
    ("🤷", "tanto faz", "nao sei shrug"),
    ("🧡", "coração laranja", "amor laranja orange heart"),
    ("💛", "coração amarelo", "amor amarelo yellow heart"),
    ("💚", "coração verde", "amor verde green heart"),
    ("💙", "coração azul", "amor azul blue heart"),
    ("🖤", "coração preto", "amor preto black heart"),
    ("🤍", "coração branco", "amor branco white heart"),
    ("💔", "coração partido", "triste fim broken heart"),
    ("✨", "brilhos", "magica novo sparkles"),
    ("⚡", "raio", "rapido energia zap lightning"),
    ("💥", "explosão", "impacto boom collision"),
    ("🌈", "arco-íris", "cores arco iris rainbow"),
    ("☀️", "sol", "dia quente sun"),
    ("🌙", "lua", "noite moon"),
    ("❄️", "floco de neve", "frio inverno snow"),
    ("🍕", "pizza", "comida lanche"),
    ("🍔", "hambúrguer", "comida lanche burger"),
    ("🍟", "batata frita", "comida fries"),
    ("🍺", "cerveja", "bebida brinde beer"),
    ("🥂", "brinde", "comemorar champagne cheers"),
    ("🎵", "nota musical", "musica som music"),
    ("🎮", "videogame", "jogo controle game"),
    ("🏆", "troféu", "vitoria campeao primeiro trophy"),
    ("🎯", "alvo", "meta foco acerto target"),
    ("📌", "alfinete", "fixar pin"),
    ("🔒", "cadeado", "seguro privado lock"),
    ("🔑", "chave", "acesso segredo key"),
    ("🛠️", "ferramentas", "conserto build tools"),
    ("📦", "pacote", "entrega release package"),
    ("📝", "anotação", "nota texto memo"),
    ("💬", "balão de fala", "conversa mensagem speech"),
    ("🔔", "sino", "alerta notificacao bell"),
    ("⚠️", "aviso", "cuidado atencao warning"),
    ("❓", "interrogação", "duvida pergunta question"),
    ("❗", "exclamação", "importante alerta exclamation"),
    ("➕", "mais", "adicionar soma plus"),
    ("➖", "menos", "remover subtrair minus"),
    ("🐶", "cachorro", "cao pet dog"),
    ("🐱", "gato", "gatinho pet cat"),
    ("🦊", "raposa", "fox"),
    ("🐸", "sapo", "frog"),
    ("🦋", "borboleta", "butterfly"),
    ("🐙", "polvo", "octopus"),
    ("🌍", "planeta terra", "mundo global earth"),
    ("💻", "notebook", "computador codigo laptop"),
    ("📱", "celular", "telefone mobile phone"),
    ("🎧", "fone de ouvido", "musica audio headphones"),
];

const COLUMNS: usize = 8;
const SIZE: f32 = 32.0;
const PICKER: &str = "reactions";
const SEARCH_FIELD: &str = "reaction-search";
const REACTORS_PAGE: usize = 100;

#[derive(Default)]
pub struct Reactions {
    /// The message getting a reaction.
    picker: Option<String>,
    /// Filter typed into the emoji picker.
    search: TextEdit,
    /// Reaction requests in flight, with the message's reactions before each one.
    busy: Vec<Pending>,
    /// The last reaction the server refused, until another is tried.
    refused: Option<(String, Refusal)>,
    /// Open "Quem reagiu" dialog.
    reactors: Option<ReactorsView>,
}

struct Pending {
    channel: String,
    id: String,
    emoji: Emoji,
    on: bool,
    /// Set when removing another user's reaction as moderator.
    user: Option<String>,
    before: Vec<Reaction>,
    removed_person: Option<Person>,
}

pub(crate) struct ReactorsView {
    pub(crate) channel: String,
    pub(crate) message: String,
    pub(crate) selected: Emoji,
    pub(crate) loading: bool,
    pub(crate) loading_more: bool,
    pub(crate) has_more: bool,
    pub(crate) people: Vec<Person>,
    pub(crate) failed: Option<Refusal>,
}

#[derive(Clone)]
enum PickEntry {
    Server { emoji: ServerEmoji },
    Standard { index: usize },
    CustomUnicode { glyph: String },
}

impl PickEntry {
    fn emoji(&self) -> Emoji {
        match self {
            Self::Server { emoji } => Emoji {
                name: emoji.name.clone(),
                id: emoji.id.clone(),
            },
            Self::Standard { index } => Emoji {
                name: CHOICES[*index].0.into(),
                id: String::new(),
            },
            Self::CustomUnicode { glyph } => Emoji {
                name: glyph.clone(),
                id: String::new(),
            },
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Server { emoji } => format!("react-server-{}", emoji.id),
            Self::Standard { index } => choice_key(*index),
            Self::CustomUnicode { .. } => "react-custom-unicode".into(),
        }
    }
}

impl Reactions {
    pub fn choosing(&self, message: &str) -> bool {
        self.picker.as_deref() == Some(message)
    }

    pub fn reactors_people(&self) -> &[Person] {
        self.reactors
            .as_ref()
            .map(|r| r.people.as_slice())
            .unwrap_or(&[])
    }

    /// Drops the open picker and dialog, and any error shown for another channel.
    pub fn close(&mut self) {
        self.picker = None;
        self.search.clear();
        self.refused = None;
        self.reactors = None;
    }

    pub fn refused_for(&self, id: &str) -> Option<Refusal> {
        self.refused
            .as_ref()
            .filter(|(m, _)| m == id)
            .map(|(_, r)| *r)
    }

    pub fn reapply(&self, channel: &str, page: &mut Page) {
        for p in self.busy.iter().filter(|p| p.channel == channel) {
            apply(page, &p.id, &p.emoji, p.on, p.user.is_none());
        }
    }

    #[cfg(test)]
    pub fn is_busy(&self, id: &str, name: &str) -> bool {
        self.busy.iter().any(|p| p.id == id && p.emoji.name == name)
    }

    #[cfg(test)]
    pub fn is_inspecting(&self, id: &str) -> bool {
        self.reactors.as_ref().is_some_and(|r| r.message == id)
    }
}

impl State {
    pub(super) fn choose_reaction(&mut self, id: &str, tx: &mut Tx) {
        self.desk.menu = None;
        self.desk.reactions.reactors = None;
        self.desk.reactions.search.clear();
        self.desk.reactions.picker = Some(id.to_owned());
        tx.focus(choice_key(0), true);
    }

    pub(super) fn close_picker(&mut self) {
        self.desk.reactions.picker = None;
        self.desk.reactions.search.clear();
    }

    pub(super) fn inspect_reactions(&mut self, id: &str, emoji: Emoji) {
        self.desk.menu = None;
        self.desk.reactions.picker = None;
        let Some(channel) = self.chat.as_ref().map(|c| c.channel.clone()) else {
            return;
        };
        self.desk.reactions.reactors = Some(ReactorsView {
            channel: channel.clone(),
            message: id.to_owned(),
            selected: emoji.clone(),
            loading: true,
            loading_more: false,
            has_more: false,
            people: Vec::new(),
            failed: None,
        });
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.reaction_users(account.token.clone(), channel, id.to_owned(), emoji, None);
        }
    }

    pub(super) fn load_more_reactors(&mut self) {
        let Some(view) = &mut self.desk.reactions.reactors else {
            return;
        };
        if view.loading || view.loading_more || !view.has_more {
            return;
        }
        let Some(after) = view.people.last().map(|p| p.id.clone()) else {
            return;
        };
        view.loading_more = true;
        let (channel, message, emoji) = (
            view.channel.clone(),
            view.message.clone(),
            view.selected.clone(),
        );
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.reaction_users(account.token.clone(), channel, message, emoji, Some(after));
        }
    }

    pub(super) fn close_reactors(&mut self) {
        self.desk.reactions.reactors = None;
    }

    pub fn on_reactors(
        &mut self,
        channel: &str,
        message: &str,
        emoji: &Emoji,
        after: Option<&str>,
        people: Result<Vec<Person>, NetError>,
    ) {
        let Some(view) = &mut self.desk.reactions.reactors else {
            return;
        };
        if view.channel != channel || view.message != message || view.selected != *emoji {
            return;
        }
        view.loading = false;
        view.loading_more = false;
        match people {
            Ok(list) => {
                view.has_more = list.len() >= REACTORS_PAGE;
                if after.is_some() {
                    for person in list {
                        if !view.people.iter().any(|p| p.id == person.id) {
                            view.people.push(person);
                        }
                    }
                } else {
                    view.people = list;
                }
                view.failed = None;
                self.show_avatars();
            }
            Err(err) => {
                view.failed = Some(refusal(&err));
            }
        }
    }

    /// Toggles the account's own reaction on one message.
    pub(super) fn react(&mut self, id: &str, emoji: Emoji) {
        self.desk.reactions.picker = None;
        self.desk.reactions.search.clear();
        let Some(chat) = &self.chat else { return };
        let channel = chat.channel.clone();
        if self
            .desk
            .reactions
            .busy
            .iter()
            .any(|p| p.channel == channel && p.id == id && p.emoji == emoji && p.user.is_none())
        {
            return;
        }
        let Some(me) = self.me().map(str::to_owned) else {
            return;
        };
        let Some(before) = self.message(id).map(|m| m.reactions.clone()) else {
            return;
        };
        let on = !before.iter().any(|r| same_emoji(r, &emoji) && r.mine);
        self.desk.reactions.refused = None;
        if let Some(chat) = &mut self.chat
            && let Loaded::Ready { page, .. } = &mut chat.page
        {
            apply(page, id, &emoji, on, true);
        }
        self.desk.reactions.busy.push(Pending {
            channel: channel.clone(),
            id: id.to_owned(),
            emoji: emoji.clone(),
            on,
            user: None,
            before,
            removed_person: None,
        });
        let id = id.to_owned();
        self.write(channel, Write::React { me, id, emoji, on });
    }

    /// Removes one user's reaction from the "Quem reagiu" view (own reaction or moderator).
    pub(super) fn remove_user_reaction(&mut self, id: &str, emoji: Emoji, user: &str) {
        let Some(me) = self.me().map(str::to_owned) else {
            return;
        };
        let is_self = user == me;
        if !is_self && !self.can_moderate() {
            return;
        }
        let Some(chat) = &self.chat else { return };
        let channel = chat.channel.clone();
        if self.desk.reactions.busy.iter().any(|p| {
            p.channel == channel
                && p.id == id
                && p.emoji == emoji
                && p.user.as_deref() == Some(user)
        }) {
            return;
        }
        let Some(before) = self.message(id).map(|m| m.reactions.clone()) else {
            return;
        };
        let removed_person = self
            .desk
            .reactions
            .reactors
            .as_mut()
            .filter(|r| r.channel == channel && r.message == id && r.selected == emoji)
            .and_then(|r| {
                let pos = r.people.iter().position(|p| p.id == user)?;
                Some(r.people.remove(pos))
            });
        self.desk.reactions.refused = None;
        if let Some(chat) = &mut self.chat
            && let Loaded::Ready { page, .. } = &mut chat.page
        {
            apply(page, id, &emoji, false, is_self);
        }
        self.desk.reactions.busy.push(Pending {
            channel: channel.clone(),
            id: id.to_owned(),
            emoji: emoji.clone(),
            on: false,
            user: Some(user.to_owned()),
            before,
            removed_person,
        });
        let write = if is_self {
            Write::React {
                me,
                id: id.to_owned(),
                emoji,
                on: false,
            }
        } else {
            Write::RemoveReaction {
                id: id.to_owned(),
                emoji,
                user: user.to_owned(),
            }
        };
        self.write(channel, write);
    }

    pub(super) fn on_reacted(
        &mut self,
        channel: &str,
        id: &str,
        emoji: &Emoji,
        user: Option<&str>,
        result: &Result<(), NetError>,
    ) {
        let pos = self.desk.reactions.busy.iter().position(|p| {
            p.channel == channel
                && p.id == id
                && p.emoji == *emoji
                && (p.user.as_deref() == user || (user.is_none() && p.user.is_some()))
        });
        let Some(pending) = pos.map(|i| self.desk.reactions.busy.remove(i)) else {
            return;
        };
        let Err(error) = result else {
            self.sync_reactors_tab(channel, id);
            return;
        };
        if let Some(chat) = &mut self.chat
            && chat.channel == channel
            && let Loaded::Ready { page, .. } = &mut chat.page
            && let Some(message) = page.messages.iter_mut().find(|m| m.id == id)
        {
            message.reactions = pending.before;
        }
        if let Some(person) = pending.removed_person
            && let Some(view) = &mut self.desk.reactions.reactors
            && view.channel == channel
            && view.message == id
            && view.selected == *emoji
            && !view.people.iter().any(|p| p.id == person.id)
        {
            view.people.push(person);
        }
        let refusal = refusal(error);
        if let Some(view) = &mut self.desk.reactions.reactors
            && view.channel == channel
            && view.message == id
        {
            view.failed = Some(refusal);
        }
        self.desk.reactions.refused = Some((id.to_owned(), refusal));
    }

    fn sync_reactors_tab(&mut self, channel: &str, id: &str) {
        let next_emoji = {
            let Some(view) = &self.desk.reactions.reactors else {
                return;
            };
            if view.channel != channel || view.message != id {
                return;
            }
            let Some(msg) = self.message(id) else {
                self.desk.reactions.reactors = None;
                return;
            };
            if msg.reactions.iter().any(|r| same_emoji(r, &view.selected)) {
                return;
            }
            msg.reactions.first().map(|r| Emoji {
                name: r.name.clone(),
                id: r.id.clone(),
            })
        };
        match next_emoji {
            Some(emoji) => self.inspect_reactions(id, emoji),
            None => self.desk.reactions.reactors = None,
        }
    }
}

fn same_emoji(r: &Reaction, e: &Emoji) -> bool {
    if e.id.is_empty() && r.id.is_empty() {
        r.name == e.name
    } else {
        r.id == e.id
    }
}

fn apply(page: &mut Page, id: &str, emoji: &Emoji, on: bool, affect_mine: bool) {
    let Some(message) = page.messages.iter_mut().find(|m| m.id == id) else {
        return;
    };
    let found = message.reactions.iter().position(|r| same_emoji(r, emoji));
    match (found, on) {
        (Some(i), true) => {
            message.reactions[i].count += 1;
            if affect_mine {
                message.reactions[i].mine = true;
            }
        }
        (None, true) => message.reactions.push(Reaction {
            name: emoji.name.clone(),
            id: emoji.id.clone(),
            count: 1,
            mine: affect_mine,
        }),
        (Some(i), false) => {
            if message.reactions[i].count <= 1 {
                message.reactions.remove(i);
            } else {
                message.reactions[i].count -= 1;
                if affect_mine {
                    message.reactions[i].mine = false;
                }
            }
        }
        (None, false) => {}
    }
}

/// The reactions under one message, and why the last one didn't work.
pub fn view(s: &State, message: &Message, k: &Kit) -> Vec<El> {
    let mut out = vec![];
    if !message.reactions.is_empty() {
        let first = &message.reactions[0];
        let first_emoji = Emoji {
            name: first.name.clone(),
            id: first.id.clone(),
        };
        let id = message.id.clone();
        let who = row()
            .key(format!("reactors-{}", message.id))
            .role("button")
            .label("Quem reagiu")
            .focusable(true)
            .focus_ring(2.0, 1.0, k.c.border_focus)
            .h(24.0)
            .px(8.0)
            .items_center()
            .radius(12.0)
            .fill(k.c.surface_base)
            .hover_fill(k.c.surface_hover)
            .border(1.0, k.c.border_muted)
            .child(
                text("Quem reagiu")
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .truncate(),
            )
            .on_press(move |s: &mut State, _: &mut Tx| {
                s.inspect_reactions(&id, first_emoji.clone())
            });
        out.push(
            row()
                .key("reactions")
                .role("group")
                .label("Reações")
                .w_full()
                .flex_wrap()
                .items_center()
                .gap(4.0)
                .pt(2.0)
                .children(message.reactions.iter().map(|r| chip(s, message, r, k)))
                .child(who),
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
    if !reaction.id.is_empty()
        && let Some(image) = avatars::emoji(s, &reaction.id, 16.0)
    {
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
    picker_overlay(s, k, layer);
    reactors_overlay(s, k, layer);
}

fn picker_overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let picker = s.desk.reactions.picker.as_ref();
    let Some(message) = picker.and_then(|id| s.message(id)) else {
        return;
    };
    let query = s.desk.reactions.search.text.trim();
    let server = filtered_server_emojis(s, query);
    let standard = filtered_standard_emojis(query);
    let custom_unicode = custom_unicode_choice(query, &standard);
    let first_entry = server
        .first()
        .map(|e| PickEntry::Server { emoji: e.clone() })
        .or_else(|| standard.first().map(|&index| PickEntry::Standard { index }))
        .or_else(|| {
            custom_unicode
                .as_ref()
                .map(|g| PickEntry::CustomUnicode { glyph: g.clone() })
        });
    let first_key = first_entry.as_ref().map(PickEntry::key);
    let first_emoji = first_entry.as_ref().map(PickEntry::emoji);
    let msg_id_submit = message.id.clone();
    let first_key_down = first_key.clone();
    let search = TextArea::new(&s.desk.reactions.search)
        .label("Buscar emoji")
        .placeholder("Buscar emoji…")
        .width(None)
        .auto_grow(1, 1)
        .on_edit(|s: &mut State| &mut s.desk.reactions.search)
        .on_submit(move |s: &mut State, _: &mut Tx| {
            if let Some(emoji) = &first_emoji {
                s.react(&msg_id_submit, emoji.clone());
            }
        })
        .on_key_preview(
            move |s: &mut State, key: &KeyEvent, tx: &mut Tx| match key.key {
                Key::Escape => {
                    s.close_picker();
                    true
                }
                Key::Down => {
                    if let Some(k) = &first_key_down {
                        tx.focus(k.clone(), true);
                        return true;
                    }
                    false
                }
                _ => false,
            },
        )
        .build(k)
        .key(SEARCH_FIELD);

    let grid_w = SIZE * COLUMNS as f32;
    let mut sections = col().w(grid_w).gap(8.0);
    if let Some(glyph) = &custom_unicode {
        let id = message.id.clone();
        let emoji = Emoji {
            name: glyph.clone(),
            id: String::new(),
        };
        sections = sections.child(
            row()
                .key("react-custom-unicode")
                .role("button")
                .label(format!("Reagir com {glyph}"))
                .focusable(true)
                .focus_ring(2.0, -2.0, k.c.border_focus)
                .w_full()
                .items_center()
                .gap(8.0)
                .px(8.0)
                .py(6.0)
                .radius(k.radius.md)
                .fill(k.c.surface_base)
                .hover_fill(k.c.surface_hover)
                .child(text(glyph.clone()).font(k.ty.body))
                .child(
                    text(format!("Usar {glyph}"))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate(),
                )
                .on_press(move |s: &mut State, _: &mut Tx| s.react(&id, emoji.clone())),
        );
    }
    if !server.is_empty() {
        sections = sections
            .child(
                text("Servidor")
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .w_full()
                    .truncate(),
            )
            .child(
                row()
                    .role("toolbar")
                    .label("Emojis do servidor")
                    .focus_group()
                    .w(grid_w)
                    .flex_wrap()
                    .children(server.iter().map(|e| server_choice(s, &message.id, e, k))),
            );
    }
    if !standard.is_empty() {
        if !server.is_empty() {
            sections = sections.child(
                text("Padrão")
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .w_full()
                    .truncate(),
            );
        }
        sections = sections.child(
            row()
                .role("toolbar")
                .label("Emoji")
                .focus_group()
                .w(grid_w)
                .flex_wrap()
                .children(standard.iter().map(|&i| standard_choice(&message.id, i, k))),
        );
    }
    if server.is_empty() && standard.is_empty() && custom_unicode.is_none() {
        sections = sections.child(
            text("Nenhum emoji encontrado")
                .key("reaction-empty")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .w_full()
                .py(8.0)
                .truncate(),
        );
    }

    let body = col().w(grid_w).gap(8.0).child(search).child(
        col()
            .w(grid_w)
            .max_h(220.0)
            .scroll(ScrollSpec::default())
            .child(sections),
    );

    Popover::new(PICKER)
        .anchor_key(format!("{}-trigger", menu_key(&message.id)))
        .label("Reagir")
        .padding(8.0)
        .close_on_escape(true)
        .open(true)
        .focus_return_key(format!("more-{}", message.id))
        .on_close(|s: &mut State| s.close_picker())
        .child(body)
        .build_overlay(k, layer);
}

fn server_choice(s: &State, message_id: &str, e: &ServerEmoji, k: &Kit) -> El {
    let id = message_id.to_owned();
    let emoji = Emoji {
        name: e.name.clone(),
        id: e.id.clone(),
    };
    let mut btn = col()
        .key(format!("react-server-{}", e.id))
        .role("button")
        .label(format!(":{}:", e.name))
        .focusable(true)
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .w(SIZE)
        .h(SIZE)
        .center()
        .radius(k.radius.md)
        .hover_fill(k.c.surface_hover);
    if let Some(img) = avatars::emoji(s, &e.id, 22.0) {
        btn = btn.child(img);
    } else {
        btn = btn.child(
            text(format!(":{}:", e.name))
                .font(k.ty.small)
                .color(k.c.text_base)
                .truncate(),
        );
    }
    btn.on_press(move |s: &mut State, _: &mut Tx| s.react(&id, emoji.clone()))
}

fn standard_choice(message_id: &str, i: usize, k: &Kit) -> El {
    let (glyph, name, _) = CHOICES[i];
    let id = message_id.to_owned();
    let emoji = Emoji {
        name: glyph.into(),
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
}

fn reactors_overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some(view) = &s.desk.reactions.reactors else {
        return;
    };
    let Some(msg) = s.message(&view.message) else {
        return;
    };
    let me = s.me().unwrap_or_default();
    let can_mod = s.can_moderate();

    let tabs = row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .children(msg.reactions.iter().map(|r| {
            let active = same_emoji(r, &view.selected);
            let emoji = Emoji {
                name: r.name.clone(),
                id: r.id.clone(),
            };
            let msg_id = msg.id.clone();
            let (fill, border, color) = if active {
                (k.c.surface_hover, k.c.text_accent, k.c.text_base)
            } else {
                (k.c.surface_base, k.c.border_muted, k.c.text_muted)
            };
            let mut tab = row()
                .key(format!("reactors-tab-{}{}", r.name, r.id))
                .role("button")
                .label(format!("Reação {}, {}", r.name, r.count))
                .focusable(true)
                .focus_ring(2.0, 1.0, k.c.border_focus)
                .h(26.0)
                .items_center()
                .gap(4.0)
                .px(8.0)
                .radius(13.0)
                .fill(fill)
                .border(1.0, border)
                .hover_fill(k.c.surface_hover);
            if !r.id.is_empty()
                && let Some(img) = avatars::emoji(s, &r.id, 16.0)
            {
                tab = tab
                    .child(img)
                    .child(text(r.count.to_string()).font(k.ty.small).color(color));
            } else {
                let name = if r.id.is_empty() {
                    r.name.clone()
                } else {
                    format!(":{}:", r.name)
                };
                tab = tab.child(
                    text(format!("{name} {}", r.count))
                        .font(k.ty.small)
                        .color(color),
                );
            }
            tab.on_press(move |s: &mut State, _: &mut Tx| {
                s.inspect_reactions(&msg_id, emoji.clone())
            })
        }));

    let mut body = col().w_full().padding(16.0).gap(12.0).child(tabs);
    if let Some(refusal) = view.failed {
        let retry_msg = msg.id.clone();
        let retry_emoji = view.selected.clone();
        body = body.child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(col().grow(1.0).min_w(0.0).child(problem(&why(refusal), k)))
                .child(
                    Button::new("Tentar de novo")
                        .variant(ButtonVariant::Ghost)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.inspect_reactions(&retry_msg, retry_emoji.clone())
                        })
                        .build(k)
                        .key("reactors-retry"),
                ),
        );
    }
    if view.loading {
        body = body.child(status("Carregando quem reagiu…", k));
    } else if view.people.is_empty() && view.failed.is_none() {
        body = body.child(status("Ninguém reagiu com este emoji.", k));
    } else if !view.people.is_empty() {
        let mut list = col()
            .w_full()
            .max_h(260.0)
            .scroll(ScrollSpec::default())
            .gap(6.0);
        for person in &view.people {
            let can_remove = person.id == me || can_mod;
            let name = message::display_name(person).to_owned();
            let mut item = row()
                .key(format!("reactor-{}", person.id))
                .w_full()
                .items_center()
                .gap(8.0)
                .py(2.0)
                .child(avatars::face(
                    s,
                    avatars::person_asset(person),
                    &name,
                    24.0,
                    k,
                ))
                .child(
                    text(name.clone())
                        .font(k.ty.body)
                        .color(k.c.text_base)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                );
            if can_remove {
                let msg_id = msg.id.clone();
                let emoji = view.selected.clone();
                let uid = person.id.clone();
                item = item.child(
                    Button::new("Remover")
                        .variant(ButtonVariant::Ghost)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.remove_user_reaction(&msg_id, emoji.clone(), &uid)
                        })
                        .build(k)
                        .key(format!("remove-reaction-{}", person.id)),
                );
            }
            list = list.child(item);
        }
        if view.has_more {
            list = list.child(
                Button::new(if view.loading_more {
                    "Carregando…"
                } else {
                    "Carregar mais"
                })
                .variant(ButtonVariant::Ghost)
                .disabled(view.loading_more)
                .on_press(|s: &mut State, _: &mut Tx| s.load_more_reactors())
                .build(k)
                .key("reactors-more"),
            );
        }
        body = body.child(list);
    }

    body = body.child(
        row().w_full().justify_end().child(
            Button::new("Fechar")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut State, _: &mut Tx| s.close_reactors())
                .build(k)
                .key("close-reactors"),
        ),
    );

    Dialog::alert("reactors", "Quem reagiu")
        .width(340.0)
        .fit()
        .open(true)
        .close_button(false)
        .focus_return(FIELD)
        .on_close(|s: &mut State| s.close_reactors())
        .child(body)
        .build(k, layer);
}

fn filtered_server_emojis(s: &State, query: &str) -> Vec<ServerEmoji> {
    let Some(dir) = s.directory() else {
        return Vec::new();
    };
    let q = normalize(query.trim_matches(':'));
    let open = s.home.community(dir).map(|c| c.id.as_str());
    let mut out = Vec::new();
    // Open community first, then other communities.
    for community in dir
        .communities
        .iter()
        .filter(|c| Some(c.id.as_str()) == open)
        .chain(
            dir.communities
                .iter()
                .filter(|c| Some(c.id.as_str()) != open),
        )
    {
        for e in &community.emojis {
            if !q.is_empty() && !normalize(&e.name).contains(&q) {
                continue;
            }
            if !out.iter().any(|seen: &ServerEmoji| seen.id == e.id) {
                out.push(e.clone());
            }
        }
    }
    out
}

fn filtered_standard_emojis(query: &str) -> Vec<usize> {
    let q = normalize(query);
    if q.is_empty() {
        return (0..CHOICES.len()).collect();
    }
    CHOICES
        .iter()
        .enumerate()
        .filter(|(_, (glyph, name, keywords))| {
            *glyph == query || normalize(name).contains(&q) || normalize(keywords).contains(&q)
        })
        .map(|(i, _)| i)
        .collect()
}

/// Offers a directly typed/pasted non-ASCII Unicode emoji when it isn't in `CHOICES`.
fn custom_unicode_choice(query: &str, standard: &[usize]) -> Option<String> {
    let q = query.trim();
    if q.is_empty()
        || q.is_ascii()
        || q.chars().any(char::is_whitespace)
        || q.chars().count() > 8
        || q.chars().all(|c| c.is_alphanumeric() || c == ':')
    {
        return None;
    }
    if standard.iter().any(|&i| CHOICES[i].0 == q) {
        return None;
    }
    Some(q.to_owned())
}

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn choice_key(i: usize) -> String {
    format!("react-{i}")
}

/// Opens the picker on one message, for scenes.
pub fn sample(s: &mut State) {
    s.desk.reactions.picker = Some("3".into());
    s.desk.reactions.refused = Some(("3".into(), Refusal::TooMany));
}

/// Opens the picker with a pre-filled search query, for scenes and tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn open_picker_with_query(s: &mut State, message: &str, query: &str) {
    s.desk.reactions.picker = Some(message.to_owned());
    s.desk.reactions.search = TextEdit::new(query);
}

/// Opens the "Quem reagiu" dialog with pre-populated people, for scenes and tests.
pub fn open_reactors(s: &mut State, message: &str, emoji: Emoji, people: Vec<Person>) {
    let Some(channel) = s.chat.as_ref().map(|c| c.channel.clone()) else {
        return;
    };
    s.desk.reactions.reactors = Some(ReactorsView {
        channel,
        message: message.to_owned(),
        selected: emoji,
        loading: false,
        loading_more: false,
        has_more: false,
        people,
        failed: None,
    });
}

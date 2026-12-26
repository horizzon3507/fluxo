//! Writing: the field below the messages, what is on its way, and the actions of a message.

mod attach;
mod reactions;
mod sending;
mod typing;

use std::collections::{HashMap, VecDeque};

pub use attach::{MAX_BYTES, Trouble};
use fluxer_red_net::{
    Attachment, Block, BlockKind, Draft, Message, NetError, Run, RunKind, Transfer,
};
use jiff::Timestamp;
pub use reactions::{
    open_reactors as sample_reactors, sample as sample_reactions, view as reactions,
};
use rune::{Color, El, Icon, Key, KeyEvent, TextEdit, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Dialog, IconButton, IconButtonVariant, Kit, Menu, MenuItem, TextArea,
};
pub use typing::sample as sample_typing;

use crate::{
    app::State,
    chat::{Chat, Loaded},
    message,
    service::Write,
    session::Session,
};

const FIELD: &str = "compose";

static MORE: Icon = Icon {
    name: "fluxer-red-more",
    view: 16.0,
    body: r#"<circle cx="3.5" cy="8" r="1.25" fill="currentColor"/><circle cx="8" cy="8" r="1.25" fill="currentColor"/><circle cx="12.5" cy="8" r="1.25" fill="currentColor"/>"#,
};

/// What one account is writing.
#[derive(Default)]
pub struct Desk {
    /// By channel, so what is written survives a visit to another one.
    channels: HashMap<String, Compose>,
    /// The message with its actions open.
    menu: Option<String>,
    deletion: Option<Deletion>,
    /// Optimistically applied edits awaiting server confirmation, keyed by `(channel, message_id)`.
    pending_edits: HashMap<(String, String), (String, PreviousEdit)>,
    reactions: reactions::Reactions,
    pub typing: typing::Typing,
    /// Files are being dragged over the messages.
    pub over: bool,
}

#[derive(Default)]
pub struct Compose {
    pub text: TextEdit,
    files: Vec<Attachment>,
    /// Groups of files still being read. The message waits for them.
    reading: usize,
    trouble: Option<Trouble>,
    /// The message the next one answers.
    answer: Option<Answer>,
    edit: Option<Edit>,
    /// Sent one at a time, so they arrive in order. One that fails holds the ones after it.
    queue: VecDeque<Outgoing>,
    first: Phase,
    /// The first one, while it is busy.
    sending: Option<Transfer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Answer {
    id: String,
    name: String,
}

struct Edit {
    id: String,
    /// What was in the field before.
    kept: String,
    phase: Phase,
}

struct PreviousEdit {
    source: String,
    blocks: Vec<Block>,
    edited: bool,
}

struct Outgoing {
    draft: Draft,
    answer: Option<Answer>,
}

struct Deletion {
    channel: String,
    id: String,
    phase: Phase,
    /// The message optimistically hidden while the server answers, to restore if refused.
    removed: Option<(usize, Message)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Busy,
    Failed(Refusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Refusal {
    /// By the person.
    Cancelled,
    Offline,
    /// For this many seconds.
    Wait(u64),
    Forbidden,
    /// The person doesn't take messages from this account.
    Closed,
    /// The message, or the one it answers, was deleted.
    Gone,
    Text,
    /// A file, or all of them.
    TooBig,
    /// The message has every reaction it can.
    TooMany,
    /// The account has to confirm its email first.
    Unverified,
    Server,
}

impl Desk {
    pub fn open(&mut self, channel: &str) {
        self.menu = None;
        self.deletion = None;
        self.reactions.close();
        self.typing.forget_people();
        self.over = false;
        self.channels.entry(channel.to_owned()).or_default();
    }

    /// How many messages are on their way to a channel.
    pub fn waiting(&self, channel: &str) -> usize {
        self.channels.get(channel).map_or(0, |c| c.queue.len())
    }

    pub fn waiting_id(&self, channel: &str, i: usize) -> Option<&str> {
        let out = self.channels.get(channel)?.queue.get(i)?;
        Some(&out.draft.nonce)
    }

    pub fn reactors_people(&self) -> &[fluxer_red_net::Person] {
        self.reactions.reactors_people()
    }

    /// Hashes everything in `Desk` that affects how one message row is drawn.
    pub fn hash_message_state(&self, id: &str, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        (self.menu.as_deref() == Some(id)).hash(h);
        self.reactions.choosing(id).hash(h);
        self.reactions.refused_for(id).hash(h);
    }
}

impl Compose {
    /// What has to end before the message that failed can go back to the field.
    fn in_the_way(&self) -> Option<&'static str> {
        if self.edit.is_some() {
            return Some("Para voltar ao texto, termine a edição.");
        }
        let failed = self.queue.front()?;
        if self.answer.is_some() && self.answer != failed.answer {
            return Some("Para voltar ao texto, cancele a resposta abaixo.");
        }
        if self.files.len() + failed.draft.files.len() > attach::MAX {
            return Some("Para voltar ao texto, tire alguns anexos abaixo.");
        }
        None
    }

    fn is_ready(&self) -> bool {
        let words = !self.text.text.trim().is_empty();
        match &self.edit {
            Some(edit) => words && edit.phase != Phase::Busy,
            None => self.reading == 0 && (words || !self.files.is_empty()),
        }
    }

    /// Leaves the edit and brings back what was in the field before.
    fn end_edit(&mut self) {
        if let Some(edit) = self.edit.take() {
            self.text = TextEdit::new(edit.kept);
            if self.trouble == Some(Trouble::Editing) {
                self.trouble = None;
            }
        }
    }
}

impl State {
    pub fn compose(&mut self) -> Option<&mut Compose> {
        let channel = &self.chat.as_ref()?.channel;
        self.desk.channels.get_mut(channel)
    }

    pub fn compose_ref(&self) -> Option<&Compose> {
        let channel = &self.chat.as_ref()?.channel;
        self.desk.channels.get(channel)
    }

    pub fn close_menu(&mut self) {
        self.desk.menu = None;
    }

    /// The ID of the account.
    fn me(&self) -> Option<&str> {
        match &self.session {
            Session::SignedIn { account, .. } => Some(&account.user.id),
            _ => None,
        }
    }

    pub fn open_channel(&self) -> Option<&fluxer_red_net::Channel> {
        let id = &self.chat.as_ref()?.channel;
        let dir = self.directory()?;
        dir.communities
            .iter()
            .flat_map(|c| &c.channels)
            .chain(&dir.direct)
            .find(|c| c.id == *id)
    }

    /// Whether the account can send messages in the open channel.
    pub fn can_write(&self) -> bool {
        self.open_channel().is_some_and(|c| c.can_write)
    }

    fn is_mine(&self, message: &Message) -> bool {
        message::is_normal(message) && self.me() == Some(&message.author.id)
    }

    pub(super) fn can_moderate(&self) -> bool {
        self.open_channel().is_some_and(|c| c.can_delete)
    }

    /// Whether the account can delete this message: its own, or any normal message as a moderator.
    fn can_delete(&self, message: &Message) -> bool {
        self.is_mine(message) || (message::is_normal(message) && self.can_moderate())
    }

    pub fn message(&self, id: &str) -> Option<&Message> {
        let page = self.chat.as_ref()?.page()?;
        page.messages.iter().find(|m| m.id == id)
    }

    fn answer(&mut self, id: &str, tx: &mut Tx) {
        self.desk.menu = None;
        if !self.can_write() {
            return;
        }
        let Some(message) = self.message(id) else {
            return;
        };
        let answer = Answer {
            id: message.id.clone(),
            name: message::display_name(&message.author).to_owned(),
        };
        if let Some(compose) = self.compose() {
            compose.end_edit();
            compose.answer = Some(answer);
            tx.focus_when_shown(FIELD, true);
        }
    }

    fn edit(&mut self, id: &str, tx: &mut Tx) {
        self.desk.menu = None;
        let Some(message) = self.message(id) else {
            return;
        };
        if !self.is_mine(message) {
            return;
        }
        let (id, source) = (message.id.clone(), message.source.clone());
        if let Some(compose) = self.compose() {
            compose.end_edit();
            compose.edit = Some(Edit {
                id,
                kept: compose.text.text.clone(),
                phase: Phase::Idle,
            });
            compose.text = TextEdit::new(source);
            tx.focus_when_shown(FIELD, true);
        }
    }

    fn edit_last(&mut self, tx: &mut Tx) -> bool {
        let page = self.chat.as_ref().and_then(Chat::page);
        let mut messages = page.into_iter().flat_map(|p| p.messages.iter().rev());
        let Some(id) = messages.find(|m| self.is_mine(m)).map(|m| m.id.clone()) else {
            return false;
        };
        self.edit(&id, tx);
        true
    }

    /// Leaves an edit, or an answer. Returns false if there is neither.
    fn step_back(&mut self) -> bool {
        let Some(compose) = self.compose() else {
            return false;
        };
        if compose.edit.is_some() {
            compose.end_edit();
            return true;
        }
        compose.answer.take().is_some()
    }

    fn submit(&mut self, tx: &mut Tx) {
        let Some(channel) = self.chat.as_ref().map(|c| c.channel.clone()) else {
            return;
        };
        let can_write = self.can_write();
        let Some(compose) = self.compose() else {
            return;
        };
        let words = tidy(&compose.text.text).to_owned();
        if !compose.is_ready() {
            return;
        }
        if let Some(edit) = &mut compose.edit {
            edit.phase = Phase::Busy;
            let id = edit.id.clone();
            let whole = compose.text.text.clone();
            if self
                .message(&id)
                .is_some_and(|m| m.source == words || m.source == whole)
            {
                self.step_back();
            } else {
                let previous = self
                    .chat
                    .as_mut()
                    .filter(|c| c.channel == channel)
                    .and_then(|c| match &mut c.page {
                        Loaded::Ready { page, .. } => {
                            let message = page.messages.iter_mut().find(|m| m.id == id)?;
                            let prev = PreviousEdit {
                                source: message.source.clone(),
                                blocks: message.blocks.clone(),
                                edited: message.edited,
                            };
                            message.source = words.clone();
                            message.edited = true;
                            message.blocks = optimistic_blocks(&words);
                            Some(prev)
                        }
                        _ => None,
                    });
                if let Some(prev) = previous {
                    let key = (channel.clone(), id.clone());
                    self.desk
                        .pending_edits
                        .entry(key)
                        .and_modify(|(pending, _)| *pending = words.clone())
                        .or_insert((words.clone(), prev));
                }
                self.write(channel, Write::Edit { id, text: words });
            }
            return;
        }
        if !can_write {
            return;
        }
        compose.text.clear();
        compose.trouble = None;
        let files = std::mem::take(&mut compose.files);
        let answer = compose.answer.take();
        compose.queue.push_back(Outgoing {
            draft: Draft {
                nonce: Timestamp::now().as_nanosecond().to_string(),
                text: words,
                reply: answer.as_ref().map(|a| a.id.clone()),
                files,
            },
            answer,
        });
        self.send_next(&channel);
        tx.scroll_to_bottom(format!("chat-{channel}"));
    }

    fn send_next(&mut self, channel: &str) {
        if let Some(compose) = self.desk.channels.get_mut(channel)
            && compose.first == Phase::Idle
            && let Some(out) = compose.queue.front()
        {
            compose.first = Phase::Busy;
            let transfer = Transfer::default();
            compose.sending = Some(transfer.clone());
            let draft = out.draft.clone();
            self.write(channel.to_owned(), Write::Send(draft, transfer));
        }
    }

    fn send_again(&mut self) {
        if let Some(compose) = self.compose() {
            compose.first = Phase::Idle;
        }
        if let Some(channel) = self.chat.as_ref().map(|c| c.channel.clone()) {
            self.send_next(&channel);
        }
    }

    /// Puts the message that failed back in the field, before what is there.
    fn take_back(&mut self, tx: &mut Tx) {
        let Some(compose) = self.compose() else {
            return;
        };
        if !matches!(compose.first, Phase::Failed(_)) || compose.in_the_way().is_some() {
            return;
        }
        let Some(out) = compose.queue.pop_front() else {
            return;
        };
        let gone = compose.first == Phase::Failed(Refusal::Gone);
        compose.first = Phase::Idle;
        let mut words = out.draft.text;
        if !compose.text.text.trim().is_empty() {
            if !words.is_empty() {
                words.push('\n');
            }
            words.push_str(&compose.text.text);
        }
        compose.text = TextEdit::new(words);
        compose.files.splice(0..0, out.draft.files);
        compose.answer = out.answer.filter(|_| !gone);
        tx.focus_when_shown(FIELD, true);
        if let Some(channel) = self.chat.as_ref().map(|c| c.channel.clone()) {
            self.send_next(&channel);
        }
    }

    fn delete(&mut self) {
        let Some((channel, id)) = self
            .desk
            .deletion
            .as_ref()
            .filter(|d| d.phase != Phase::Busy)
            .map(|d| (d.channel.clone(), d.id.clone()))
        else {
            return;
        };
        let removed = self
            .chat
            .as_mut()
            .filter(|c| c.channel == channel)
            .and_then(|c| match &mut c.page {
                Loaded::Ready { page, .. } => {
                    let pos = page.messages.iter().position(|m| m.id == id)?;
                    Some((pos, page.messages.remove(pos)))
                }
                _ => None,
            });
        if let Some(deletion) = &mut self.desk.deletion {
            deletion.phase = Phase::Busy;
            if deletion.removed.is_none() {
                deletion.removed = removed;
            }
        }
        self.write(channel, Write::Delete { id });
    }

    /// Re-applies in-flight optimistic reactions, edits and deletes after a fresh page lands.
    pub fn apply_pending(&mut self) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let Loaded::Ready { page, .. } = &mut chat.page else {
            return;
        };
        self.desk.reactions.reapply(&chat.channel, page);
        for ((ch, id), (words, _)) in &self.desk.pending_edits {
            if *ch == chat.channel
                && let Some(message) = page.messages.iter_mut().find(|m| m.id == *id)
                && message.source != *words
            {
                message.source = words.clone();
                message.edited = true;
                message.blocks = optimistic_blocks(words);
            }
        }
        if let Some(deletion) = &self.desk.deletion
            && deletion.channel == chat.channel
            && deletion.phase == Phase::Busy
        {
            page.messages.retain(|m| m.id != deletion.id);
        }
    }

    /// Drops outgoing messages that already came back from the server with their nonce.
    pub fn confirm_sent(&mut self) {
        let Some(me) = self.me().map(str::to_owned) else {
            return;
        };
        let Some(chat) = &self.chat else {
            return;
        };
        let Some(page) = chat.page() else {
            return;
        };
        let channel = chat.channel.clone();
        let arrived = |nonce: &str| {
            !nonce.is_empty()
                && page
                    .messages
                    .iter()
                    .any(|m| m.author.id == me && m.nonce == nonce)
        };
        let Some(compose) = self.desk.channels.get_mut(&channel) else {
            return;
        };
        let mut popped = false;
        while let Some(out) = compose.queue.front() {
            if !arrived(&out.draft.nonce) {
                break;
            }
            compose.queue.pop_front();
            compose.sending = None;
            compose.first = Phase::Idle;
            popped = true;
        }
        if popped {
            self.send_next(&channel);
        }
    }

    /// What came of something this app wrote.
    pub fn on_written(&mut self, channel: &str, write: &Write, result: Result<(), NetError>) {
        let phase = match &result {
            Ok(()) => Phase::Idle,
            Err(error) => {
                eprintln!("fluxer-red: can't write to the channel: {error}");
                Phase::Failed(refusal(error))
            }
        };
        let compose = self.desk.channels.get_mut(channel);
        match write {
            // One that was cancelled has nothing left to say.
            Write::Send(_, transfer) => {
                if let Some(compose) = compose
                    && compose.sending.as_ref() == Some(transfer)
                {
                    compose.sending = None;
                    compose.first = phase;
                    if result.is_ok() {
                        compose.queue.pop_front();
                        self.send_next(channel);
                    }
                }
            }
            Write::Edit { id, text } => {
                if let Some(compose) = compose
                    && let Some(edit) = &mut compose.edit
                    && edit.id == *id
                    && edit.phase == Phase::Busy
                {
                    edit.phase = phase;
                    // What was typed while it saved is still to be saved.
                    if result.is_ok() && tidy(&compose.text.text) == text {
                        compose.end_edit();
                    }
                }
                let pending = self
                    .desk
                    .pending_edits
                    .remove(&(channel.to_owned(), id.clone()));
                if result.is_err()
                    && let Some((_, prev)) = pending
                    && let Some(chat) = &mut self.chat
                    && chat.channel == channel
                    && let Loaded::Ready { page, .. } = &mut chat.page
                    && let Some(message) = page.messages.iter_mut().find(|m| m.id == *id)
                {
                    message.source = prev.source;
                    message.blocks = prev.blocks;
                    message.edited = prev.edited;
                }
            }
            Write::React { id, emoji, .. } => self.on_reacted(channel, id, emoji, None, &result),
            Write::RemoveReaction { id, emoji, user } => {
                self.on_reacted(channel, id, emoji, Some(user), &result)
            }
            Write::Delete { id } => {
                let mut restore = None;
                if let Some(deletion) = &mut self.desk.deletion
                    && deletion.id == *id
                {
                    deletion.phase = phase;
                    if result.is_ok() {
                        self.desk.deletion = None;
                    } else {
                        restore = deletion.removed.take();
                    }
                }
                if let Some((pos, message)) = restore
                    && let Some(chat) = &mut self.chat
                    && chat.channel == channel
                    && let Loaded::Ready { page, .. } = &mut chat.page
                    && !page.messages.iter().any(|m| m.id == message.id)
                {
                    let at = pos.min(page.messages.len());
                    page.messages.insert(at, message);
                }
            }
        }
    }
}

/// Plain paragraph blocks shown immediately while an edit waits for the server's parsed update.
fn optimistic_blocks(words: &str) -> Vec<Block> {
    vec![Block {
        kind: BlockKind::Text,
        level: 0,
        marker: String::new(),
        runs: vec![Run {
            kind: RunKind::Plain,
            style: 0,
            text: words.to_owned(),
            target: String::new(),
        }],
    }]
}

/// Leaves out the blank lines around the text. The indentation of its first line means something.
fn tidy(words: &str) -> &str {
    let blank = words.len() - words.trim_start().len();
    let start = words[..blank].rfind('\n').map_or(0, |i| i + 1);
    words[start..].trim_end()
}

/// Tells the person why the server didn't take a change.
pub fn explain(error: &NetError) -> String {
    why(refusal(error))
}

fn refusal(error: &NetError) -> Refusal {
    match error {
        NetError::Unreachable(_) => Refusal::Offline,
        NetError::Api {
            retry_after: Some(wait),
            ..
        } => Refusal::Wait(wait.as_secs_f64().ceil().max(1.0) as u64),
        NetError::Api { status, code, .. } => match (code.as_str(), status) {
            ("CANNOT_SEND_MESSAGES_TO_USER" | "COMMUNITY_MEMBER_DMS_DISABLED", _) => {
                Refusal::Closed
            }
            ("UNKNOWN_MESSAGE", _) => Refusal::Gone,
            ("INVALID_FORM_BODY" | "CANNOT_SEND_EMPTY_MESSAGE", _) => Refusal::Text,
            ("MAX_REACTIONS", _) => Refusal::TooMany,
            ("REACTION_EMAIL_VERIFICATION_REQUIRED", _) => Refusal::Unverified,
            ("FILE_SIZE_TOO_LARGE", _) | (_, 413) => Refusal::TooBig,
            (_, 403) => Refusal::Forbidden,
            _ => Refusal::Server,
        },
        NetError::BadAnswer(_) => Refusal::Server,
    }
}

fn why(refusal: Refusal) -> String {
    match refusal {
        Refusal::Cancelled => "Você cancelou o envio.".into(),
        Refusal::Offline => "Não deu para falar com o Fluxer.".into(),
        Refusal::Wait(seconds) => {
            format!("O Fluxer pediu uma pausa. Tente de novo em {seconds} s.")
        }
        Refusal::Forbidden => "Você não tem permissão para isso.".into(),
        Refusal::Closed => "Esta pessoa não recebe mensagens suas.".into(),
        Refusal::Gone => "A mensagem não existe mais.".into(),
        Refusal::Text => "O Fluxer recusou o texto. Ele pode ser longo demais.".into(),
        Refusal::TooBig => "O Fluxer recusou os anexos. Eles são grandes demais.".into(),
        Refusal::TooMany => "Esta mensagem já tem todas as reações que cabem.".into(),
        Refusal::Unverified => "Confirme seu e-mail no Fluxer para reagir.".into(),
        Refusal::Server => "O Fluxer respondeu com um erro.".into(),
    }
}

/// The field, with what it is for above it when that isn't a new message.
pub fn view(s: &State, chat: &Chat, name: &str, k: &Kit) -> Option<El> {
    let compose = s.desk.channels.get(&chat.channel)?;
    if !s.can_write() && compose.edit.is_none() {
        return Some(
            col()
                .key("read-only")
                .w_full()
                .shrink_by(0.0)
                .px(16.0)
                .py(10.0)
                .child(
                    text("Você não pode enviar mensagens neste canal.")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .role("status")
                        .w_full()
                        .wrap(),
                ),
        );
    }
    let mut out = col()
        .key("compose-place")
        .w_full()
        .shrink_by(0.0)
        .px(16.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0);
    if let Some(edit) = &compose.edit {
        out = out.child(purpose("Editando a mensagem", k));
        match edit.phase {
            Phase::Failed(refusal) => out = out.child(problem(&why(refusal), k)),
            Phase::Busy => out = out.child(status("Salvando…", k)),
            Phase::Idle => {}
        }
    } else if let Some(answer) = &compose.answer {
        out = out.child(purpose(&format!("Respondendo a {}", answer.name), k));
    }
    let action = if compose.edit.is_some() {
        "Salvar"
    } else {
        "Enviar"
    };
    out = out.children(attach::view(compose, s.desk.over, k));
    out = out.children(crate::autocomplete::view(s, k));
    let ready = compose.is_ready();
    let field = TextArea::new(&compose.text)
        .label(format!("Mensagem para {name}"))
        .placeholder(format!("Mensagem para {name}"))
        .width(None)
        .auto_grow(1, 8)
        .on_edit_opt(|s: &mut State| s.compose().map(|c| &mut c.text))
        .on_input_paste(|s: &mut State, content, _| s.paste(content))
        .on_submit(|s: &mut State, tx: &mut Tx| s.submit(tx))
        .on_key_preview(|s: &mut State, key: &KeyEvent, tx: &mut Tx| {
            if s.on_autocomplete_key(key) {
                return true;
            }
            match key.key {
                Key::Escape => s.step_back(),
                Key::Up => {
                    let empty = s
                        .compose()
                        .is_some_and(|c| c.text.text.is_empty() && c.edit.is_none());
                    empty && s.edit_last(tx)
                }
                _ => false,
            }
        })
        .build(k)
        .key(FIELD);
    let clip = compose.edit.is_none().then(|| attach::button(k));
    Some(
        out.child(
            row()
                .w_full()
                .gap(8.0)
                .items_end()
                .children(clip)
                .child(col().grow(1.0).min_w(0.0).child(field))
                .child(
                    Button::new(action)
                        .variant(ButtonVariant::Submit)
                        .disabled(!ready)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.submit(tx);
                            tx.focus(FIELD, false);
                        })
                        .build(k)
                        .key("send"),
                ),
        )
        .child(typing::view(s, k)),
    )
}

fn purpose(words: &str, k: &Kit) -> El {
    row()
        .key("purpose")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            text(words.to_owned())
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            Button::new("Cancelar")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.step_back();
                    tx.focus(FIELD, false);
                })
                .build(k)
                .key("step-back"),
        )
}

fn status(words: &str, k: &Kit) -> El {
    line(words, k.c.text_muted, k).key("status").role("status")
}

fn problem(words: &str, k: &Kit) -> El {
    line(words, k.c.danger.fg, k).key("problem").role("alert")
}

fn line(words: &str, color: Color, k: &Kit) -> El {
    text(words.to_owned())
        .font(k.ty.small)
        .color(color)
        .w_full()
        .wrap()
}

/// A message that is still on its way.
pub fn outgoing(s: &State, channel: &str, i: usize, k: &Kit) -> El {
    let place = col()
        .w_full()
        .role("listitem")
        .gap(4.0)
        .px(16.0)
        .pt(12.0)
        .pl(16.0 + message::FACE + 12.0);
    let Some(compose) = s.desk.channels.get(channel) else {
        return place;
    };
    let Some(out) = compose.queue.get(i) else {
        return place;
    };
    let mut place = place;
    if let Some(answer) = &out.answer {
        place = place.child(
            text(format!("Respondendo a {}", answer.name))
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .w_full()
                .truncate(),
        );
    }
    if !out.draft.text.is_empty() {
        place = place.child(
            text(out.draft.text.clone())
                .font(k.ty.body)
                .color(k.c.text_muted)
                .w_full()
                .wrap(),
        );
    }
    for file in &out.draft.files {
        let words = format!("Anexo: {}", file.name);
        place = place.child(line(&words, k.c.text_muted, k));
    }
    match compose.first {
        Phase::Failed(refusal) if i == 0 => {
            let in_the_way = compose.in_the_way();
            let place = place.child(problem(&why(refusal), k)).child(
                row()
                    .gap(8.0)
                    .child(
                        Button::new("Tentar de novo")
                            .on_press(|s: &mut State, _: &mut Tx| s.send_again())
                            .build(k)
                            .key("send-again"),
                    )
                    .child(
                        Button::new("Voltar ao texto")
                            .variant(ButtonVariant::Ghost)
                            .disabled(in_the_way.is_some())
                            .on_press(|s: &mut State, tx: &mut Tx| s.take_back(tx))
                            .build(k)
                            .key("take-back"),
                    ),
            );
            match in_the_way {
                Some(words) => place.child(status(words, k)),
                None => place,
            }
        }
        _ if i == 0 => place.child(sending::view(compose, k)),
        _ => place.child(status("Esperando a mensagem anterior", k)),
    }
}

fn menu_key(message: &str) -> String {
    format!("actions-{message}")
}

/// Opens the actions of a message. It shows under the pointer or with the keyboard on it.
pub fn actions(s: &State, message: &Message, k: &Kit) -> El {
    let open = s.desk.menu.as_deref() == Some(&message.id);
    let id = message.id.clone();
    let color = k.c.text_muted;
    let button = IconButton::from_el(icon(&MORE, 16.0).color(color))
        .variant(IconButtonVariant::Ghost)
        .label(format!(
            "Ações da mensagem de {}",
            message::display_name(&message.author)
        ))
        .on_press(move |s: &mut State, _: &mut Tx| {
            let open = s.desk.menu.as_ref() == Some(&id);
            s.desk.menu = (!open).then(|| id.clone());
        })
        .build(k)
        .key(format!("more-{}", message.id));
    let rest = if open || s.desk.reactions.choosing(&message.id) {
        1.0
    } else {
        0.0
    };
    Menu::new(menu_key(&message.id))
        .open(open)
        .trigger(button)
        .build_trigger(k)
        .shrink_by(0.0)
        .group_opacity(rest, 1.0)
}

/// The open actions and the question before a message is deleted, over everything else.
pub fn overlays(s: &State, k: &Kit, layer: &mut Vec<El>) {
    if let Some(message) = s.desk.menu.as_ref().and_then(|id| s.message(id)) {
        let id = || message.id.clone();
        let reacted = id();
        let mut menu = Menu::new(menu_key(&message.id))
            .open(true)
            .on_close(|s: &mut State| s.desk.menu = None);
        if s.can_write() {
            let answered = id();
            menu = menu.item(
                MenuItem::new("Responder")
                    .key("answer")
                    .on_select_tx(move |s: &mut State, tx: &mut Tx| s.answer(&answered, tx)),
            );
        }
        menu = menu.item(
            MenuItem::new("Reagir…")
                .key("react")
                .on_select_tx(move |s: &mut State, tx: &mut Tx| s.choose_reaction(&reacted, tx)),
        );
        if let Some(first) = message.reactions.first() {
            let inspected = id();
            let first_emoji = fluxer_red_net::Emoji {
                name: first.name.clone(),
                id: first.id.clone(),
            };
            menu = menu.item(MenuItem::new("Quem reagiu").key("reactors").on_select(
                move |s: &mut State| s.inspect_reactions(&inspected, first_emoji.clone()),
            ));
        }
        if !message.source.is_empty() {
            let source = message.source.clone();
            menu = menu.item(MenuItem::new("Copiar texto").key("copy-text").on_select_tx(
                move |s: &mut State, tx: &mut Tx| {
                    tx.copy(source.clone());
                    s.desk.menu = None;
                },
            ));
        }
        let copied_id = id();
        menu = menu.item(MenuItem::new("Copiar ID").key("copy-id").on_select_tx(
            move |s: &mut State, tx: &mut Tx| {
                tx.copy(copied_id.clone());
                s.desk.menu = None;
            },
        ));
        let favorite = id();
        menu = menu.item(
            MenuItem::new("Salvar nos favoritos")
                .key("save-favorite")
                .on_select(move |s: &mut State| {
                    s.close_menu();
                    if let Some(chat) = &s.chat {
                        s.load_favorites(
                            None,
                            Some((chat.channel.clone(), favorite.clone(), true)),
                        );
                    }
                }),
        );
        if s.can_manage_pins() {
            let pinned_id = id();
            let label = if s.is_pinned(message) {
                "Desafixar"
            } else {
                "Fixar"
            };
            menu = menu.item(
                MenuItem::new(label)
                    .key("pin")
                    .on_select(move |s: &mut State| s.toggle_pin(&pinned_id)),
            );
        }
        if s.is_mine(message) {
            let edited = id();
            menu = menu.item(
                MenuItem::new("Editar")
                    .key("edit")
                    .on_select_tx(move |s: &mut State, tx: &mut Tx| s.edit(&edited, tx)),
            );
        }
        if s.can_delete(message) {
            let deleted = id();
            menu = menu.item(
                MenuItem::new("Apagar…")
                    .key("delete")
                    .danger(true)
                    .on_select(move |s: &mut State| s.ask_to_delete(&deleted)),
            );
        }
        menu.build_overlay(k, layer);
    }
    reactions::overlay(s, k, layer);

    let Some(deletion) = &s.desk.deletion else {
        return;
    };
    if deletion.phase == Phase::Busy {
        return;
    }
    let busy = deletion.phase == Phase::Busy;
    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(message) = s.message(&deletion.id)
        && !message.source.is_empty()
    {
        body = body.child(
            text(message.source.clone())
                .font(k.ty.body)
                .color(k.c.text_base)
                .w_full()
                .max_lines(4),
        );
    }
    if let Phase::Failed(refusal) = deletion.phase {
        body = body.child(problem(&why(refusal), k));
    }
    let close = |s: &mut State| s.desk.deletion = None;
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(
                Button::new("Cancelar")
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |s: &mut State, _: &mut Tx| close(s))
                    .build(k)
                    .key("keep"),
            )
            .child(
                Button::new(if busy { "Apagando…" } else { "Apagar" })
                    .variant(ButtonVariant::Danger)
                    .disabled(busy)
                    .on_press(|s: &mut State, _: &mut Tx| s.delete())
                    .build(k)
                    .key("delete-now"),
            ),
    );
    Dialog::alert("deletion", "Apagar a mensagem?")
        .description("Ela some para todo mundo e não volta.")
        .width(320.0)
        .fit()
        .open(true)
        .close_button(false)
        .focus_return(FIELD)
        .on_close(close)
        .child(body)
        .build(k, layer);
}

impl State {
    fn ask_to_delete(&mut self, id: &str) {
        self.desk.menu = None;
        if !self.message(id).is_some_and(|m| self.can_delete(m)) {
            return;
        }
        if let Some(chat) = &self.chat {
            self.desk.deletion = Some(Deletion {
                channel: chat.channel.clone(),
                id: id.to_owned(),
                phase: Phase::Idle,
                removed: None,
            });
        }
    }
}

/// Opens the action menu on one message, for scenes.
pub fn sample_menu(s: &mut State, id: &str) {
    s.desk.menu = Some(id.into());
}

/// Every way of writing at once, for scenes.
pub fn sample(s: &mut State) {
    if let Some(compose) = s.compose() {
        compose.answer = Some(Answer {
            id: "3".into(),
            name: "Caio".into(),
        });
        compose.text = TextEdit::new("Combinado! Levo o bolo\ne o café.");
        let out = |nonce: &str, words: &str| Outgoing {
            draft: Draft {
                nonce: nonce.into(),
                text: words.into(),
                reply: None,
                files: vec![],
            },
            answer: None,
        };
        compose.queue = [
            out("a", "Que horas começa?"),
            out("b", "Posso levar alguém?"),
        ]
        .into();
        compose.first = Phase::Failed(Refusal::Offline);
    }
}

pub fn sample_files(s: &mut State) {
    if let Some(compose) = s.compose() {
        let file = |name: &str, size: usize| Attachment {
            name: name.into(),
            bytes: vec![0; size].into(),
        };
        compose.files = vec![
            file("tela.png", 184_320),
            file("notas da reunião de planejamento do mês.txt", 900),
        ];
        compose.trouble = Some(Trouble::TooBig("férias.mp4".into()));
        compose.queue = [Outgoing {
            draft: Draft {
                nonce: "a".into(),
                text: String::new(),
                reply: None,
                files: vec![file("bolo.jpg", 2048)],
            },
            answer: None,
        }]
        .into();
        compose.first = Phase::Failed(Refusal::TooBig);
    }
}

pub fn sample_sending(s: &mut State) {
    sample_files(s);
    if let Some(compose) = s.compose() {
        compose.files.clear();
        compose.trouble = None;
        compose.first = Phase::Busy;
        compose.sending = Some(Transfer::default());
    }
}

pub fn sample_deletion(s: &mut State) {
    s.ask_to_delete("2");
}

#[cfg(test)]
mod tests;

//! Friends management, starting direct messages, and server invites.

use fluxer_red_net::{
    Directory, InviteAccepted, InviteInfo, NetError, Relationship, parse_invite_code,
};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, CopyButton, Dialog, Kit, TextArea};

use crate::{app::State, avatars, profile::ProfileSeed, session::Session};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FriendsTab {
    #[default]
    All,
    Pending,
    Blocked,
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvitePhase {
    Idle,
    Loading(String),
    Ready(Box<InviteInfo>),
    Joining(String),
    Failed(String),
}

pub struct InviteModal {
    pub input: TextEdit,
    pub phase: InvitePhase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharePhase {
    Loading,
    Ready(String),
    Failed(String),
}

pub struct ShareInviteModal {
    pub community_name: String,
    pub phase: SharePhase,
}

#[derive(Default)]
pub struct Social {
    pub friends_open: bool,
    pub tab: FriendsTab,
    pub add_input: TextEdit,
    pub notice: Option<(String, bool)>,
    pub invite: Option<InviteModal>,
    pub share: Option<ShareInviteModal>,
    pub pending_dm: Option<String>,
    pub pending_community: Option<(String, Option<String>)>,
}

impl Social {
    pub fn forget(&mut self) {
        self.friends_open = false;
        self.tab = FriendsTab::All;
        self.add_input.clear();
        self.notice = None;
        self.invite = None;
        self.share = None;
        self.pending_dm = None;
        self.pending_community = None;
    }
}

pub fn pending_incoming(directory: &Directory) -> u64 {
    directory
        .relationships
        .iter()
        .filter(|r| r.kind == Relationship::INCOMING)
        .count() as u64
}

pub fn relationship_of<'a>(directory: &'a Directory, user_id: &str) -> Option<&'a Relationship> {
    directory.relationships.iter().find(|r| r.id == user_id)
}

impl State {
    fn signed_in_id(&self) -> Option<&str> {
        match &self.session {
            Session::SignedIn { account, .. } => Some(account.user.id.as_str()),
            _ => None,
        }
    }

    pub fn open_friends(&mut self, tx: &mut Tx) {
        self.note_covered();
        self.home.go_to(None);
        self.social.friends_open = true;
        self.social.notice = None;
        self.follow_home(tx);
        self.show_avatars();
    }

    pub fn open_invite_modal(&mut self, tx: &mut Tx) {
        self.social.invite = Some(InviteModal {
            input: TextEdit::default(),
            phase: InvitePhase::Idle,
        });
        tx.focus_when_shown("invite-input", true);
    }

    pub fn close_invite_modal(&mut self) {
        self.social.invite = None;
    }

    pub fn open_share_invite(&mut self, community_name: String, channel_id: String) {
        self.social.share = Some(ShareInviteModal {
            community_name,
            phase: SharePhase::Loading,
        });
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.create_invite(account.user.id.clone(), account.token.clone(), channel_id);
        }
    }

    pub fn close_share_invite(&mut self) {
        self.social.share = None;
    }

    pub fn send_friend_request(&mut self) {
        let target = self.social.add_input.text.trim().to_owned();
        if target.is_empty() {
            self.social.notice = Some(("Digite um nome de usuário.".into(), false));
            return;
        }
        self.social.add_input.clear();
        self.social.notice = Some((format!("Enviando pedido para {target}…"), true));
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.add_friend(account.user.id.clone(), account.token.clone(), target);
        }
    }

    pub fn send_friend_request_by_id(&mut self, user_id: String) {
        self.social.notice = Some(("Enviando pedido de amizade…".into(), true));
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.put_relationship(
                account.user.id.clone(),
                account.token.clone(),
                user_id,
                Relationship::FRIEND,
            );
        }
    }

    pub fn accept_friend(&mut self, user_id: String) {
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.put_relationship(
                account.user.id.clone(),
                account.token.clone(),
                user_id,
                Relationship::FRIEND,
            );
        }
    }

    pub fn remove_friend(&mut self, user_id: String) {
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.remove_relationship(account.user.id.clone(), account.token.clone(), user_id);
        }
    }

    pub fn start_dm(&mut self, user_id: String, tx: &mut Tx) {
        if let Some(existing) = self.directory().and_then(|dir| {
            dir.direct
                .iter()
                .find(|ch| ch.kind == 1 && ch.people.len() == 1 && ch.people[0].id == user_id)
                .map(|ch| ch.id.clone())
        }) {
            self.social.friends_open = false;
            self.home.open(None, existing);
            self.follow_home(tx);
            return;
        }
        self.social.notice = Some(("Abrindo conversa…".into(), true));
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.open_dm(account.user.id.clone(), account.token.clone(), user_id);
        }
    }

    pub fn lookup_invite(&mut self) {
        let raw = match &self.social.invite {
            Some(modal) => modal.input.text.clone(),
            None => return,
        };
        let Some(code) = parse_invite_code(&raw) else {
            if let Some(modal) = &mut self.social.invite {
                modal.phase =
                    InvitePhase::Failed("Cole um código ou link de convite válido.".into());
            }
            return;
        };
        if let Some(modal) = &mut self.social.invite {
            modal.phase = InvitePhase::Loading(code.clone());
        }
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.preview_invite(account.user.id.clone(), account.token.clone(), code);
        }
    }

    pub fn join_invite(&mut self) {
        let code = match &self.social.invite {
            Some(modal) => parse_invite_code(&modal.input.text),
            None => return,
        };
        let Some(code) = code else {
            if let Some(modal) = &mut self.social.invite {
                modal.phase =
                    InvitePhase::Failed("Cole um código ou link de convite válido.".into());
            }
            return;
        };
        if let Some(modal) = &mut self.social.invite {
            modal.phase = InvitePhase::Joining(code.clone());
        }
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.accept_invite(account.user.id.clone(), account.token.clone(), code);
        }
    }

    pub fn on_social_action(&mut self, requester: &str, message: String, ok: bool) {
        if self.signed_in_id() != Some(requester) {
            return;
        }
        self.social.notice = Some((message, ok));
    }

    pub fn on_direct_opened(
        &mut self,
        requester: &str,
        result: Result<String, NetError>,
        tx: &mut Tx,
    ) {
        if self.signed_in_id() != Some(requester) {
            return;
        }
        match result {
            Ok(channel_id) => {
                self.social.notice = None;
                let exists = self
                    .directory()
                    .is_some_and(|dir| dir.direct.iter().any(|c| c.id == channel_id));
                if exists {
                    self.social.friends_open = false;
                    self.home.open(None, channel_id);
                    self.follow_home(tx);
                } else {
                    self.social.pending_dm = Some(channel_id);
                }
            }
            Err(_) => {
                self.social.notice = Some(("Não foi possível abrir a conversa.".into(), false));
            }
        }
    }

    pub fn on_invite_preview(
        &mut self,
        requester: &str,
        code: &str,
        result: Result<InviteInfo, NetError>,
    ) {
        if self.signed_in_id() != Some(requester) {
            return;
        }
        let Some(modal) = &mut self.social.invite else {
            return;
        };
        if !matches!(&modal.phase, InvitePhase::Loading(pending) if pending == code) {
            return;
        }
        modal.phase = match result {
            Ok(info) => InvitePhase::Ready(Box::new(info)),
            Err(NetError::Api { status: 404, .. }) => {
                InvitePhase::Failed("Convite não encontrado ou expirado.".into())
            }
            Err(_) => InvitePhase::Failed("Não foi possível consultar o convite.".into()),
        };
    }

    pub fn on_invite_joined(
        &mut self,
        requester: &str,
        result: Result<InviteAccepted, NetError>,
        tx: &mut Tx,
    ) {
        if self.signed_in_id() != Some(requester) {
            return;
        }
        match result {
            Ok(accepted) => {
                self.social.invite = None;
                if let Some(guild_id) = accepted.guild_id {
                    self.try_open_joined(guild_id, accepted.channel_id, tx);
                } else if let Some(channel_id) = accepted.channel_id {
                    self.on_direct_opened(requester, Ok(channel_id), tx);
                }
            }
            Err(NetError::Api { status: 404, .. }) => {
                if let Some(modal) = &mut self.social.invite {
                    modal.phase = InvitePhase::Failed("Convite não encontrado ou expirado.".into());
                }
            }
            Err(_) => {
                if let Some(modal) = &mut self.social.invite {
                    modal.phase =
                        InvitePhase::Failed("Não foi possível entrar na comunidade.".into());
                }
            }
        }
    }

    pub fn on_invite_created(&mut self, requester: &str, result: Result<String, NetError>) {
        if self.signed_in_id() != Some(requester) {
            return;
        }
        let Some(modal) = &mut self.social.share else {
            return;
        };
        modal.phase = match result {
            Ok(url) => SharePhase::Ready(url),
            Err(_) => SharePhase::Failed("Não foi possível gerar o convite.".into()),
        };
    }

    /// Jumps into a newly created DM or joined community once it arrives in the directory.
    pub fn apply_pending_social(&mut self, tx: &mut Tx) {
        if let Some(channel_id) = self.social.pending_dm.clone()
            && self
                .directory()
                .is_some_and(|dir| dir.direct.iter().any(|c| c.id == channel_id))
        {
            self.social.pending_dm = None;
            self.social.friends_open = false;
            self.home.open(None, channel_id);
            self.follow_home(tx);
        }
        if let Some((guild_id, channel_id)) = self.social.pending_community.clone() {
            self.try_open_joined(guild_id, channel_id, tx);
        }
    }

    fn try_open_joined(&mut self, guild_id: String, channel_id: Option<String>, tx: &mut Tx) {
        let target = self.directory().and_then(|dir| {
            let community = dir.communities.iter().find(|c| c.id == guild_id)?;
            let ch = channel_id
                .as_deref()
                .and_then(|id| community.channels.iter().find(|c| c.id == id))
                .or_else(|| community.channels.iter().find(|c| crate::home::can_open(c)))
                .map(|c| c.id.clone());
            Some((community.id.clone(), ch))
        });
        if let Some((gid, cid)) = target {
            self.social.pending_community = None;
            self.social.friends_open = false;
            if let Some(cid) = cid {
                self.home.open(Some(gid), cid);
            } else {
                self.home.go_to(Some(gid));
            }
            self.follow_home(tx);
        } else {
            self.social.pending_community = Some((guild_id, channel_id));
        }
    }
}

pub fn friends_view(s: &State, directory: &Directory, k: &Kit) -> El {
    let all_count = directory
        .relationships
        .iter()
        .filter(|r| r.kind == Relationship::FRIEND)
        .count();
    let pending_count = directory
        .relationships
        .iter()
        .filter(|r| matches!(r.kind, Relationship::INCOMING | Relationship::OUTGOING))
        .count();
    let blocked_count = directory
        .relationships
        .iter()
        .filter(|r| r.kind == Relationship::BLOCKED)
        .count();

    let tab_btn = |label: String, tab: FriendsTab, key: &'static str| {
        let active = s.social.tab == tab;
        Button::new(label)
            .variant(if active {
                ButtonVariant::Contrast
            } else {
                ButtonVariant::Ghost
            })
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.social.tab = tab;
                s.social.notice = None;
                if tab == FriendsTab::Add {
                    tx.focus_when_shown("add-friend-input", true);
                }
            })
            .build(k)
            .key(key)
    };

    let tabs = row()
        .key("friends-tabs")
        .w_full()
        .gap(8.0)
        .items_center()
        .px(16.0)
        .py(12.0)
        .child(tab_btn(
            format!("Todos ({all_count})"),
            FriendsTab::All,
            "tab-all",
        ))
        .child(tab_btn(
            if pending_count > 0 {
                format!("Pendentes ({pending_count})")
            } else {
                "Pendentes".into()
            },
            FriendsTab::Pending,
            "tab-pending",
        ))
        .child(tab_btn(
            if blocked_count > 0 {
                format!("Bloqueados ({blocked_count})")
            } else {
                "Bloqueados".into()
            },
            FriendsTab::Blocked,
            "tab-blocked",
        ))
        .child(tab_btn(
            "Adicionar amigo".into(),
            FriendsTab::Add,
            "tab-add",
        ));

    let mut content = col()
        .key("friends-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(16.0)
        .gap(10.0);

    if let Some((msg, ok)) = &s.social.notice {
        content = content.child(
            row()
                .key("social-notice")
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(k.radius.sm)
                .fill(if *ok { k.c.layer_01 } else { k.c.danger.bg })
                .border(
                    1.0,
                    if *ok {
                        k.c.border_base
                    } else {
                        k.c.danger.border
                    },
                )
                .child(
                    text(msg.clone())
                        .font(k.ty.small)
                        .color(if *ok { k.c.text_base } else { k.c.danger.fg })
                        .wrap(),
                ),
        );
    }

    match s.social.tab {
        FriendsTab::Add => {
            let field = TextArea::new(&s.social.add_input)
                .label("Nome de usuário")
                .placeholder("Digite usuario#0000 (ex: bia#0001)")
                .width(None)
                .auto_grow(1, 1)
                .on_edit(|s: &mut State| &mut s.social.add_input)
                .on_submit(|s: &mut State, _| s.send_friend_request())
                .build(k)
                .key("add-friend-input")
                .grow(1.0)
                .min_w(0.0);
            content = content
                .child(
                    text("Adicione amigos pelo nome de usuário e tag (ex: bia#0001).")
                        .font(k.ty.body)
                        .color(k.c.text_muted)
                        .wrap(),
                )
                .child(
                    row()
                        .key("add-friend-form")
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(field)
                        .child(
                            Button::new("Enviar pedido")
                                .variant(ButtonVariant::Contrast)
                                .on_press(|s: &mut State| s.send_friend_request())
                                .build(k)
                                .key("send-friend-request"),
                        ),
                );
        }
        FriendsTab::All => {
            let friends: Vec<&Relationship> = directory
                .relationships
                .iter()
                .filter(|r| r.kind == Relationship::FRIEND)
                .collect();
            if friends.is_empty() {
                content = content.child(empty_note(
                    "Nenhum amigo ainda. Use \"Adicionar amigo\" para enviar um pedido.",
                    k,
                ));
            } else {
                for rel in friends {
                    content = content.child(friend_row(s, rel, k));
                }
            }
        }
        FriendsTab::Pending => {
            let pending: Vec<&Relationship> = directory
                .relationships
                .iter()
                .filter(|r| matches!(r.kind, Relationship::INCOMING | Relationship::OUTGOING))
                .collect();
            if pending.is_empty() {
                content = content.child(empty_note("Nenhum pedido pendente.", k));
            } else {
                for rel in pending {
                    content = content.child(pending_row(s, rel, k));
                }
            }
        }
        FriendsTab::Blocked => {
            let blocked: Vec<&Relationship> = directory
                .relationships
                .iter()
                .filter(|r| r.kind == Relationship::BLOCKED)
                .collect();
            if blocked.is_empty() {
                content = content.child(empty_note("Nenhuma pessoa bloqueada.", k));
            } else {
                for rel in blocked {
                    content = content.child(blocked_row(s, rel, k));
                }
            }
        }
    }

    col()
        .key("page")
        .w_full()
        .h_full()
        .child(tabs)
        .child(row().w_full().h(1.0).fill(k.c.border_base))
        .child(content)
}

fn empty_note(msg: &str, k: &Kit) -> El {
    text(msg)
        .key("friends-empty")
        .font(k.ty.body)
        .color(k.c.text_muted)
        .wrap()
}

fn person_identity(s: &State, rel: &Relationship, subtitle: &str, k: &Kit) -> El {
    let display = if rel.user.name.is_empty() {
        rel.id.as_str()
    } else {
        rel.user.name.as_str()
    };
    let asset = avatars::person_asset(&rel.user);
    let seed = ProfileSeed {
        user_id: rel.id.clone(),
        name: display.to_owned(),
        username: None,
        community: None,
        avatar: asset.clone(),
        status: None,
        color: 0,
        focus_return: Some(format!("friend-profile-{}", rel.id)),
    };
    row()
        .key(format!("friend-profile-{}", rel.id))
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .items_center()
        .radius(k.radius.sm)
        .focusable(true)
        .focus_ring(2.0, 0.0, k.c.border_focus)
        .label(format!("Abrir perfil de {display}"))
        .on_press(move |s: &mut State| s.open_profile(seed.clone()))
        .child(avatars::face(s, asset, display, 32.0, k))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(display.to_owned())
                        .font(k.ty.body_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(
                    text(subtitle.to_owned())
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        )
}

fn card_row(key: String, k: &Kit) -> El {
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
}

fn friend_row(s: &State, rel: &Relationship, k: &Kit) -> El {
    let dm_id = rel.id.clone();
    let rm_id = rel.id.clone();
    card_row(format!("friend-{}", rel.id), k)
        .child(person_identity(s, rel, "Amigo", k))
        .child(
            Button::new("Mensagem")
                .variant(ButtonVariant::Contrast)
                .on_press(move |s: &mut State, tx: &mut Tx| s.start_dm(dm_id.clone(), tx))
                .build(k)
                .key(format!("dm-{}", rel.id)),
        )
        .child(
            Button::new("Remover")
                .variant(ButtonVariant::Ghost)
                .on_press(move |s: &mut State| s.remove_friend(rm_id.clone()))
                .build(k)
                .key(format!("remove-{}", rel.id)),
        )
}

fn pending_row(s: &State, rel: &Relationship, k: &Kit) -> El {
    let incoming = rel.kind == Relationship::INCOMING;
    let subtitle = if incoming {
        "Pedido recebido"
    } else {
        "Pedido enviado"
    };
    let mut r =
        card_row(format!("pending-{}", rel.id), k).child(person_identity(s, rel, subtitle, k));
    if incoming {
        let accept_id = rel.id.clone();
        r = r.child(
            Button::new("Aceitar")
                .variant(ButtonVariant::Contrast)
                .on_press(move |s: &mut State| s.accept_friend(accept_id.clone()))
                .build(k)
                .key(format!("accept-{}", rel.id)),
        );
    }
    let cancel_id = rel.id.clone();
    r.child(
        Button::new(if incoming { "Recusar" } else { "Cancelar" })
            .variant(ButtonVariant::Ghost)
            .on_press(move |s: &mut State| s.remove_friend(cancel_id.clone()))
            .build(k)
            .key(format!("decline-{}", rel.id)),
    )
}

fn blocked_row(s: &State, rel: &Relationship, k: &Kit) -> El {
    let unblock_id = rel.id.clone();
    card_row(format!("blocked-{}", rel.id), k)
        .child(person_identity(s, rel, "Bloqueado", k))
        .child(
            Button::new("Desbloquear")
                .on_press(move |s: &mut State| s.remove_friend(unblock_id.clone()))
                .build(k)
                .key(format!("unblock-{}", rel.id)),
        )
}

pub fn overlays(s: &State, k: &Kit, layer: &mut Vec<El>) {
    if let Some(modal) = &s.social.invite {
        let field = TextArea::new(&modal.input)
            .label("Código ou link de convite")
            .placeholder("fluxer-br ou https://fluxer.com/invite/fluxer-br")
            .width(None)
            .auto_grow(1, 1)
            .on_edit_opt(|s: &mut State| s.social.invite.as_mut().map(|m| &mut m.input))
            .on_submit(|s: &mut State, _| s.lookup_invite())
            .build(k)
            .key("invite-input")
            .grow(1.0)
            .min_w(0.0);

        let mut body = col()
            .key("invite-body")
            .w_full()
            .padding(16.0)
            .gap(12.0)
            .child(
                text("Cole um link ou código de convite para entrar em uma comunidade.")
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .wrap(),
            )
            .child(
                row().w_full().gap(8.0).items_center().child(field).child(
                    Button::new("Ver")
                        .on_press(|s: &mut State| s.lookup_invite())
                        .build(k)
                        .key("invite-lookup"),
                ),
            );

        match &modal.phase {
            InvitePhase::Idle => {}
            InvitePhase::Loading(_) => {
                body = body.child(
                    text("Consultando convite…")
                        .key("invite-loading")
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                );
            }
            InvitePhase::Joining(_) => {
                body = body.child(
                    text("Entrando na comunidade…")
                        .key("invite-joining")
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                );
            }
            InvitePhase::Failed(err) => {
                body = body.child(
                    text(err.clone())
                        .key("invite-error")
                        .font(k.ty.small)
                        .color(k.c.danger.fg)
                        .wrap(),
                );
            }
            InvitePhase::Ready(info) => {
                let mut counts = Vec::new();
                if let Some(online) = info.online_count {
                    counts.push(format!("{online} online"));
                }
                if let Some(total) = info.member_count {
                    counts.push(format!("{total} membros"));
                }
                let mut card = col()
                    .key("invite-preview")
                    .w_full()
                    .padding(12.0)
                    .gap(4.0)
                    .radius(k.radius.sm)
                    .fill(k.c.bg_base)
                    .border(1.0, k.c.border_base)
                    .child(
                        text(if info.guild_name.is_empty() {
                            info.code.clone()
                        } else {
                            info.guild_name.clone()
                        })
                        .font(k.ty.body_medium)
                        .color(k.c.text_base)
                        .wrap(),
                    );
                if let Some(ch) = &info.channel_name
                    && !ch.is_empty()
                {
                    card = card.child(
                        text(format!("Canal #{ch}"))
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    );
                }
                if !counts.is_empty() {
                    card = card.child(
                        text(counts.join(" · "))
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    );
                }
                body = body.child(card);
            }
        }

        let join_label = match &modal.phase {
            InvitePhase::Ready(_) => "Entrar na comunidade",
            _ => "Entrar com convite",
        };
        let actions = row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(
                Button::new("Cancelar")
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut State| s.close_invite_modal())
                    .build(k)
                    .key("invite-cancel"),
            )
            .child(
                Button::new(join_label)
                    .variant(ButtonVariant::Contrast)
                    .on_press(|s: &mut State| s.join_invite())
                    .build(k)
                    .key("invite-join"),
            );
        body = body.child(actions);

        Dialog::new("invite-dialog", "Usar convite de servidor")
            .width(420.0)
            .fit()
            .open(true)
            .close_button(true)
            .on_close(|s: &mut State| s.close_invite_modal())
            .child(body)
            .build(k, layer);
    }

    if let Some(modal) = &s.social.share {
        let mut body = col()
            .key("share-invite-body")
            .w_full()
            .padding(16.0)
            .gap(12.0)
            .child(
                text(format!(
                    "Compartilhe este link para convidar pessoas para {}.",
                    modal.community_name
                ))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap(),
            );
        match &modal.phase {
            SharePhase::Loading => {
                body = body.child(
                    text("Gerando convite…")
                        .key("share-invite-loading")
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                );
            }
            SharePhase::Failed(err) => {
                body = body.child(
                    text(err.clone())
                        .key("share-invite-error")
                        .font(k.ty.small)
                        .color(k.c.danger.fg)
                        .wrap(),
                );
            }
            SharePhase::Ready(url) => {
                body = body.child(
                    row()
                        .key("share-invite-link")
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .gap(8.0)
                        .items_center()
                        .radius(k.radius.sm)
                        .fill(k.c.bg_base)
                        .border(1.0, k.c.border_base)
                        .child(
                            text(url.clone())
                                .font(k.ty.small)
                                .color(k.c.text_base)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            CopyButton::new(url.clone())
                                .show_label(true)
                                .label("Copiar")
                                .copied_label("Copiado")
                                .bind(&s.copied, |s: &mut State| &mut s.copied)
                                .build(k)
                                .key("share-invite-copy"),
                        ),
                );
            }
        }
        Dialog::new("share-invite-dialog", "Convidar pessoas")
            .width(420.0)
            .fit()
            .open(true)
            .close_button(true)
            .on_close(|s: &mut State| s.close_share_invite())
            .child(body)
            .build(k, layer);
    }
}

pub fn sample_invite(s: &mut State) {
    s.social.invite = Some(InviteModal {
        input: TextEdit::new("https://fluxer.com/invite/rust-br"),
        phase: InvitePhase::Ready(Box::new(InviteInfo {
            code: "rust-br".into(),
            guild_id: "30".into(),
            guild_name: "Rust Brasil".into(),
            guild_icon: None,
            channel_name: Some("boas-vindas".into()),
            member_count: Some(420),
            online_count: Some(58),
        })),
    });
}

#[cfg(test)]
mod tests {
    use rune::{Env, Key, KeyEvent, Runtime};

    use super::*;
    use crate::{app, session::Event};

    fn scene(name: &str) -> Runtime<State> {
        let spec = app::spec();
        let (_, set) = spec
            .scenes
            .iter()
            .find(|(n, _)| *n == name)
            .expect("scene exists");
        let mut state = State::new();
        set(&mut state);
        let mut rt = Runtime::new(state, spec.view, (1080.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    fn press(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is drawn"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..5 {
            rt.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn friends_view_opens_switches_tabs_and_starts_existing_dm() {
        let mut rt = scene("signed-in");
        press(&mut rt, "friends-row");
        assert!(rt.state.social.friends_open);
        assert!(rt.find("friend-2").is_some());

        press(&mut rt, "tab-pending");
        assert_eq!(rt.state.social.tab, FriendsTab::Pending);
        assert!(rt.find("pending-3").is_some());
        assert!(rt.find("accept-3").is_some());
        assert!(rt.find("pending-4").is_some());

        press(&mut rt, "tab-blocked");
        assert_eq!(rt.state.social.tab, FriendsTab::Blocked);
        assert!(rt.find("friends-empty").is_some());

        press(&mut rt, "tab-add");
        assert_eq!(rt.state.social.tab, FriendsTab::Add);
        assert!(rt.find("add-friend-form").is_some());

        press(&mut rt, "tab-all");
        press(&mut rt, "dm-2");
        assert!(!rt.state.social.friends_open);
        assert_eq!(
            rt.state.chat.as_ref().map(|c| c.channel.as_str()),
            Some("200")
        );
    }

    #[test]
    fn profile_card_can_start_a_dm_and_closes_itself() {
        let mut rt = scene("profile");
        assert!(rt.find("profile-dm").is_some());
        assert!(rt.find("profile-relationship").is_some());

        press(&mut rt, "profile-dm");
        assert!(rt.state.profile.is_none());
        assert_eq!(
            rt.state.chat.as_ref().map(|c| c.channel.as_str()),
            Some("200")
        );
    }

    #[test]
    fn server_invite_dialog_opens_previews_and_handles_errors_and_escape() {
        let mut rt = scene("chat");
        press(&mut rt, "join-invite");
        assert!(rt.find("invite-body").is_some());

        rt.update(|s, _| {
            if let Some(m) = &mut s.social.invite {
                m.input = TextEdit::new("https://fluxer.com/invite/rust-br");
            }
            s.lookup_invite();
            // Wrong account is ignored.
            s.on_invite_preview("999", "rust-br", Err(NetError::Unreachable(String::new())));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("invite-loading").is_some());

        rt.update(|s, _| {
            s.on_invite_preview(
                "1",
                "rust-br",
                Ok(InviteInfo {
                    code: "rust-br".into(),
                    guild_id: "30".into(),
                    guild_name: "Rust Brasil".into(),
                    guild_icon: None,
                    channel_name: Some("boas-vindas".into()),
                    member_count: Some(420),
                    online_count: Some(58),
                }),
            );
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("invite-preview").is_some());

        rt.key(KeyEvent::from(Key::Escape));
        for _ in 0..5 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.social.invite.is_none());
    }

    #[test]
    fn community_invite_button_creates_share_dialog_and_sign_out_clears_social_state() {
        let mut rt = scene("chat");
        press(&mut rt, "community-invite");
        assert!(rt.find("share-invite-loading").is_some());

        rt.update(|s, _| {
            s.on_invite_created("1", Ok("https://fluxer.com/invite/fluxer-mock".into()));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("share-invite-link").is_some());

        rt.update(|s, tx| s.on(Event::SignOut, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.social.share.is_none());
        assert!(!rt.state.social.friends_open);
    }

    #[test]
    fn friends_page_hides_chat_and_go_to_channel_closes_friends() {
        let mut rt = scene("signed-in");
        rt.update(|s, tx| {
            s.go_to_channel("200", tx);
            s.set_focused(true);
        });
        rt.frame(1.0 / 60.0);
        press(&mut rt, "friends-row");
        assert!(rt.state.social.friends_open);
        assert!(!rt.state.sees("200"));

        rt.update(|s, tx| s.go_to_channel("200", tx));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.social.friends_open);
    }

    #[test]
    fn edited_invite_input_uses_new_code_and_group_invite_opens_channel() {
        let mut rt = scene("chat");
        press(&mut rt, "join-invite");
        rt.update(|s, _| {
            if let Some(m) = &mut s.social.invite {
                m.input = TextEdit::new("rust-br");
                m.phase = InvitePhase::Ready(Box::new(InviteInfo {
                    code: "rust-br".into(),
                    guild_id: "30".into(),
                    guild_name: "Rust Brasil".into(),
                    guild_icon: None,
                    channel_name: None,
                    member_count: None,
                    online_count: None,
                }));
                m.input = TextEdit::new("https://fluxer.com/invite/novo-convite");
            }
            s.join_invite();
        });
        assert_eq!(
            rt.state.social.invite.as_ref().map(|m| &m.phase),
            Some(&InvitePhase::Joining("novo-convite".into()))
        );

        rt.update(|s, tx| {
            s.on_invite_joined(
                "1",
                Ok(InviteAccepted {
                    code: "novo-convite".into(),
                    guild_id: None,
                    channel_id: Some("200".into()),
                }),
                tx,
            );
        });
        assert!(rt.state.social.invite.is_none());
        assert_eq!(
            rt.state.chat.as_ref().map(|c| c.channel.as_str()),
            Some("200")
        );
    }
}

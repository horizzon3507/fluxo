//! The slow work behind the session: the network and the system's keychain, off the UI thread.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read as _,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{self, RecvTimeoutError, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use fluxer_red_net::{
    Ask, Asset, Attachment, Change, Draft, Emoji, End, Focus, Handoff, HandoffStatus, Instance,
    InviteAccepted, InviteInfo, Message, NetError, News, Notice, Pace, Person, Profile, RoomNews,
    Secret, Transfer, Watch,
};
use rune::{
    credentials::Credentials,
    image::{Image, ImageCache, ImageLimits},
    machine::Attempt,
};

use crate::{
    compose::{MAX_BYTES, Trouble},
    session::{Account, Answer, Problem},
};

const VAULT: &str = "fluxer-red";
/// Where older builds saved the login, before the rename.
const LEGACY_VAULT: &str = "fluxo";
/// The server takes 60 status requests a minute.
const POLL: Duration = Duration::from_secs(2);
/// The server ends a code after 5 minutes. This is for when it can't be reached to say so.
const LOGIN_LIMIT: Duration = Duration::from_secs(6 * 60);

/// Before looking for the server again, when it can't be found or its answers don't agree.
const LOST: Duration = Duration::from_secs(15);

/// Reading goes on while messages come in, so what was read is told at most this often.
const SETTLE: Duration = Duration::from_millis(500);
/// Before telling again what was read, when the server didn't take it.
const RETRY: Duration = Duration::from_secs(5);

type Report = Arc<dyn Fn(Attempt, Answer) + Send + Sync>;
type RoomReport = Arc<dyn Fn(Attempt, RoomNews) + Send + Sync>;
type NoticeReport = Arc<dyn Fn(Attempt, Notice) + Send + Sync>;
/// The channel, what was written to it, and what came of it.
type WriteReport = Arc<dyn Fn(String, Write, Result<(), NetError>) + Send + Sync>;

type FileReport = Arc<dyn Fn(FileNews) + Send + Sync>;

/// What came of a file someone asked for, by its ID.
pub enum FileNews {
    /// A message with files got further, which its transfer says.
    Moved,
    Picture {
        id: String,
        image: Option<Image>,
    },
    Asset {
        asset: Asset,
        image: Option<Image>,
    },
    /// Files of this machine, for a message to this channel, and why some aren't there.
    Read {
        channel: String,
        files: Vec<Attachment>,
        refused: Option<Trouble>,
    },
    /// Where a browser can open it.
    Address {
        id: String,
        address: Option<String>,
    },
    /// The people who reacted to a message with one emoji.
    Reactors {
        channel: String,
        message: String,
        emoji: Emoji,
        after: Option<String>,
        people: Result<Vec<Person>, NetError>,
    },
    Favorites(u64, Option<fluxer_red_net::SavedPage>),
    Search(u64, Option<fluxer_red_net::SearchOutcome>),
    /// Pinned messages of a channel, or `None` if loading failed.
    Pins {
        channel: String,
        messages: Option<Vec<Message>>,
    },
    /// Result of pinning or unpinning a message.
    PinChanged {
        channel: String,
        id: String,
        pinned: bool,
        ok: bool,
    },
    /// A person's profile loaded from the server.
    Profile {
        requester: String,
        user: String,
        community: Option<String>,
        result: Box<Result<Profile, NetError>>,
    },
    /// Outcome of adding, accepting, blocking, or removing a relationship.
    SocialAction {
        requester: String,
        message: String,
        ok: bool,
    },
    /// A direct message channel opened or created for a person.
    DirectOpened {
        requester: String,
        result: Result<String, NetError>,
    },
    /// Preview of a server invite code.
    InvitePreview {
        requester: String,
        code: String,
        result: Box<Result<InviteInfo, NetError>>,
    },
    /// Outcome of accepting a server invite.
    InviteJoined {
        requester: String,
        result: Box<Result<InviteAccepted, NetError>>,
    },
    /// Shareable invite URL created for a channel.
    InviteCreated {
        requester: String,
        result: Result<String, NetError>,
    },
}

/// Something to do to the messages of a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    /// With how far it got.
    Send(Draft, Transfer),
    Edit {
        id: String,
        text: String,
    },
    Delete {
        id: String,
    },
    /// Adds a reaction, or takes it away.
    React {
        /// The ID of the account.
        me: String,
        id: String,
        emoji: Emoji,
        on: bool,
    },
    /// Removes one user's reaction from a message.
    RemoveReaction {
        id: String,
        emoji: Emoji,
        user: String,
    },
}

pub struct Service {
    work: Work,
    report: Report,
    rooms: RoomReport,
    writes: WriteReport,
    notices: NoticeReport,
    files: FileReport,
    /// Dropping it cancels the login in progress.
    login: Option<Sender<()>>,
    /// Dropping it closes the live connection.
    live: Option<Sender<Focus>>,
    /// A channel and the last message read in it. Dropping it ends the thread that tells the server.
    marks: Option<Sender<(String, String)>>,
    /// Work that has to end before the app does.
    running: Vec<JoinHandle<()>>,
}

#[derive(Clone)]
struct Work {
    address: String,
    vault: Credentials,
    poll: Duration,
    lost: Duration,
    settle: Duration,
    /// Whoever reads the open channel. Dropping it closes the channel.
    room: Arc<Mutex<Option<Sender<Ask>>>>,
    /// Where files are asked for, so each one doesn't have to look for the server.
    server: Arc<Mutex<Option<Instance>>>,
}

impl Service {
    pub fn new(
        address: String,
        vault: Credentials,
        report: Report,
        rooms: RoomReport,
        writes: WriteReport,
        notices: NoticeReport,
        files: FileReport,
    ) -> Self {
        let work = Work {
            address,
            vault,
            poll: POLL,
            lost: LOST,
            settle: SETTLE,
            room: Arc::default(),
            server: Arc::default(),
        };
        Self {
            work,
            report,
            rooms,
            writes,
            notices,
            files,
            login: None,
            live: None,
            marks: None,
            running: Vec::new(),
        }
    }

    pub fn restore(&self, attempt: Attempt) {
        let (work, report) = (self.work.clone(), self.report.clone());
        spawn("restore login", move || report(attempt, work.restore()));
    }

    pub fn sign_in(&mut self, attempt: Attempt) {
        let (work, report) = (self.work.clone(), self.report.clone());
        let (keep, cancelled) = mpsc::channel();
        self.login = Some(keep);
        self.keep(spawn("login", move || {
            let show = |answer| report(attempt, answer);
            if let Some(answer) = work.sign_in(&cancelled, &show) {
                show(answer);
            }
        }));
    }

    pub fn cancel(&mut self) {
        self.login = None;
    }

    pub fn follow(&mut self, attempt: Attempt, token: Secret) {
        let (work, reader) = (self.work.clone(), token.clone());
        let (keep, marks) = mpsc::channel();
        self.marks = Some(keep);
        self.keep(spawn("read marks", move || work.tell_read(&reader, &marks)));

        let (work, report) = (self.work.clone(), self.report.clone());
        let notices = self.notices.clone();
        let (keep, mut watch) = Watch::new();
        self.live = Some(keep);
        self.keep(spawn("live connection", move || {
            let show = |answer| report(attempt, answer);
            let notify = |notice| notices(attempt, notice);
            if let Some(answer) = work.follow(&token, &mut watch, &show, &notify) {
                show(answer);
            }
        }));
    }

    /// Says what is open, so the server sends everything that happens in it.
    pub fn watch(&self, focus: Focus) {
        if let Some(live) = &self.live {
            // It fails when the connection ended for good.
            let _ = live.send(focus);
        }
    }

    /// Tells the server that a channel was read up to a message.
    pub fn mark_read(&self, channel: String, id: String) {
        if let Some(marks) = &self.marks {
            let _ = marks.send((channel, id));
        }
    }

    /// Reads a channel until another one opens or it closes.
    pub fn open_room(&mut self, attempt: Attempt, channel: String, token: Secret, me: String) {
        let (work, rooms) = (self.work.clone(), self.rooms.clone());
        let (keep, asks) = mpsc::channel();
        *self.work.room() = Some(keep);
        spawn("channel", move || {
            work.read_channel(&token, &me, &channel, &asks, &mut |news| {
                rooms(attempt, news)
            });
        });
    }

    pub fn close_room(&mut self) {
        *self.work.room() = None;
    }

    pub fn ask_room(&self, ask: Ask) {
        self.work.ask_room(ask);
    }

    /// Reads an image and has it ready to be drawn, at most `width` pixels wide.
    pub fn picture(&self, token: Secret, id: String, url: String, width: u32) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("picture", move || {
            let image = work
                .file(|server| server.image(&token, &url, width))
                .and_then(decode);
            files(FileNews::Picture { id, image });
        });
    }

    /// Reads a community icon or user avatar from the media CDN and decodes it.
    pub fn asset(&self, asset: Asset) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("asset", move || {
            let image = work.file(|server| server.asset(&asset)).and_then(decode);
            files(FileNews::Asset { asset, image });
        });
    }

    /// Fetches a person's profile, optionally in the context of one community.
    pub fn profile(
        &self,
        requester: String,
        token: Secret,
        user: String,
        community: Option<String>,
    ) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("profile", move || {
            let result = work.call(|server| server.profile(&token, &user, community.as_deref()));
            files(FileNews::Profile {
                requester,
                user,
                community,
                result: Box::new(result),
            });
        });
    }

    /// Sends a friend request by username.
    pub fn add_friend(&self, requester: String, token: Secret, target: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("add friend", move || {
            let (message, ok) = match work.call(|server| server.add_friend(&token, &target)) {
                Ok(()) => (format!("Pedido de amizade enviado para {target}."), true),
                Err(NetError::Api { status: 404, .. }) => (
                    "Pessoa não encontrada. Confira o nome de usuário.".into(),
                    false,
                ),
                Err(_) => ("Não foi possível enviar o pedido de amizade.".into(), false),
            };
            files(FileNews::SocialAction {
                requester,
                message,
                ok,
            });
        });
    }

    /// Accepts a friend request (`kind = 1`) or blocks a person (`kind = 2`).
    pub fn put_relationship(&self, requester: String, token: Secret, user: String, kind: u64) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("put relationship", move || {
            let (message, ok) =
                match work.call(|server| server.put_relationship(&token, &user, kind)) {
                    Ok(()) if kind == 2 => ("Pessoa bloqueada.".into(), true),
                    Ok(()) => ("Pedido de amizade aceito.".into(), true),
                    Err(_) => ("Não foi possível atualizar a amizade.".into(), false),
                };
            files(FileNews::SocialAction {
                requester,
                message,
                ok,
            });
        });
    }

    /// Removes a friend, cancels/declines a request, or unblocks a person.
    pub fn remove_relationship(&self, requester: String, token: Secret, user: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("remove relationship", move || {
            let (message, ok) = match work.call(|server| server.remove_relationship(&token, &user))
            {
                Ok(()) => ("Relação removida.".into(), true),
                Err(_) => ("Não foi possível remover a relação.".into(), false),
            };
            files(FileNews::SocialAction {
                requester,
                message,
                ok,
            });
        });
    }

    /// Opens or creates a direct message channel with `recipient`.
    pub fn open_dm(&self, requester: String, token: Secret, recipient: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("open dm", move || {
            let result = work.call(|server| server.open_dm(&token, &recipient));
            files(FileNews::DirectOpened { requester, result });
        });
    }

    /// Looks up a server invite without joining yet.
    pub fn preview_invite(&self, requester: String, token: Secret, code: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("preview invite", move || {
            let result = work.call(|server| server.preview_invite(&token, &code));
            files(FileNews::InvitePreview {
                requester,
                code,
                result: Box::new(result),
            });
        });
    }

    /// Accepts a server invite and joins its community.
    pub fn accept_invite(&self, requester: String, token: Secret, code: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("accept invite", move || {
            let result = work.call(|server| server.accept_invite(&token, &code));
            files(FileNews::InviteJoined {
                requester,
                result: Box::new(result),
            });
        });
    }

    /// Creates a shareable server invite URL for `channel`.
    pub fn create_invite(&self, requester: String, token: Secret, channel: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("create invite", move || {
            let result = work.call(|server| {
                let code = server.create_invite(&token, &channel)?;
                Ok(server.invite_url(&code))
            });
            files(FileNews::InviteCreated { requester, result });
        });
    }

    /// Finds the address that opens a file in a browser.
    pub fn address(&self, token: Secret, id: String, url: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("file address", move || {
            let address = work.file(|server| server.link(&token, &url));
            files(FileNews::Address { id, address });
        });
    }

    /// Lists who reacted to a message with one emoji, optionally paging after a user ID.
    pub fn reaction_users(
        &self,
        token: Secret,
        channel: String,
        message: String,
        emoji: Emoji,
        after: Option<String>,
    ) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("reaction users", move || {
            let people = Instance::discover(&work.address).and_then(|server| {
                server.reaction_users(&token, &channel, &message, &emoji, after.as_deref())
            });
            files(FileNews::Reactors {
                channel,
                message,
                emoji,
                after,
                people,
            });
        });
    }

    /// Reads files of this machine.
    pub fn read_files(&self, channel: String, paths: Vec<PathBuf>) {
        let report = self.files.clone();
        spawn("read files", move || {
            let (mut files, mut refused) = (vec![], None);
            for path in paths {
                match read_file(&path) {
                    Ok(file) => files.push(file),
                    Err(trouble) => refused = Some(trouble),
                }
            }
            report(FileNews::Read {
                channel,
                files,
                refused,
            });
        });
    }

    /// Reports after the open channel knows about the change.
    pub fn write(&mut self, token: Secret, channel: String, write: Write) {
        let (work, writes) = (self.work.clone(), self.writes.clone());
        let files = self.files.clone();
        self.keep(spawn("write", move || {
            let moved = move || files(FileNews::Moved);
            let result = work.write(&token, &channel, &write, moved);
            writes(channel, write, result);
        }));
    }

    /// Changes the account itself. What is new comes through the live connection.
    pub fn change(&mut self, attempt: Attempt, token: Secret, change: Change) {
        let (work, report) = (self.work.clone(), self.report.clone());
        self.keep(spawn("change", move || {
            let result = Instance::discover(&work.address)
                .and_then(|instance| instance.change(&token, &change));
            report(attempt, Answer::Changed(change, result));
        }));
    }

    /// Says that the account is writing. Nothing is lost if it doesn't get there.
    pub fn tell_typing(&self, token: Secret, channel: String) {
        let work = self.work.clone();
        spawn("typing", move || {
            let told = Instance::discover(&work.address)
                .and_then(|instance| instance.typing(&token, &channel));
            if let Err(error) = told {
                eprintln!("fluxer-red: can't say that the account is writing: {error}");
            }
        });
    }

    pub fn favorites(
        &self,
        request: u64,
        token: Secret,
        me: String,
        before: Option<String>,
        change: Option<(String, String, bool)>,
    ) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("favorites", move || {
            let result = work.file(|instance| {
                if let Some((channel, id, save)) = change {
                    instance.set_saved(&token, &channel, &id, save)?;
                }
                instance.saved_messages(&token, &me, before.as_deref())
            });
            files(FileNews::Favorites(request, result));
        });
    }

    pub fn search(
        &self,
        request: u64,
        token: Secret,
        me: String,
        query: fluxer_red_net::SearchQuery,
    ) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("search", move || {
            let result = work.file(|instance| instance.search_messages(&token, &me, &query));
            files(FileNews::Search(request, result));
        });
    }

    pub fn pins(&self, token: Secret, channel: String) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("pins", move || {
            let messages = work.file(|instance| instance.pins(&token, &channel));
            files(FileNews::Pins { channel, messages });
        });
    }

    pub fn set_pin(&self, token: Secret, channel: String, id: String, pin: bool) {
        let (work, files) = (self.work.clone(), self.files.clone());
        spawn("set-pin", move || {
            let ok = work
                .file(|instance| {
                    if pin {
                        instance.pin(&token, &channel, &id)
                    } else {
                        instance.unpin(&token, &channel, &id)
                    }
                })
                .is_some();
            files(FileNews::PinChanged {
                channel,
                id,
                pinned: pin,
                ok,
            });
        });
    }

    pub fn sign_out(&mut self, token: Secret) {
        self.live = None;
        self.marks = None;
        let work = self.work.clone();
        self.keep(spawn("logout", move || work.sign_out(&token)));
    }

    /// Cancels the login in progress, closes the live connection and calls `done` when nothing is left halfway.
    pub fn shut_down(&mut self, done: impl FnOnce() + Send + 'static) {
        self.cancel();
        self.live = None;
        self.marks = None;
        let running = std::mem::take(&mut self.running);
        spawn("quit", move || {
            for work in running {
                let _ = work.join();
            }
            done();
        });
    }

    fn keep(&mut self, work: JoinHandle<()>) {
        self.running.retain(|work| !work.is_finished());
        self.running.push(work);
    }
}

impl Work {
    fn room(&self) -> MutexGuard<'_, Option<Sender<Ask>>> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file<T>(&self, ask: impl FnOnce(&Instance) -> Result<T, NetError>) -> Option<T> {
        let result = self.call(ask);
        if let Err(error) = &result {
            eprintln!("fluxer-red: can't read a file: {error}");
        }
        result.ok()
    }

    fn call<T>(&self, ask: impl FnOnce(&Instance) -> Result<T, NetError>) -> Result<T, NetError> {
        let server = || self.server.lock().unwrap_or_else(|e| e.into_inner());
        let known = server().clone();
        let result = known
            .map_or_else(|| Instance::discover(&self.address), Ok)
            .and_then(|instance| {
                *server() = Some(instance.clone());
                ask(&instance)
            });
        if result.is_err() {
            // The server can have moved.
            *server() = None;
        }
        result
    }

    fn ask_room(&self, ask: Ask) {
        if let Some(room) = &*self.room() {
            // It ends by itself only on a bug in the core, which it reports.
            let _ = room.send(ask);
        }
    }

    fn write(
        &self,
        token: &Secret,
        channel: &str,
        write: &Write,
        moved: impl Fn() + 'static,
    ) -> Result<(), NetError> {
        let instance = Instance::discover(&self.address)?;
        let frame = match write {
            Write::Send(draft, transfer) => instance.send(token, channel, draft, transfer, moved),
            Write::Edit { id, text } => instance.edit(token, channel, id, text),
            Write::Delete { id } => instance.delete(token, channel, id),
            Write::React { me, id, emoji, on } => {
                instance.react(token, me, channel, id, emoji, *on)
            }
            Write::RemoveReaction { id, emoji, user } => {
                return instance.remove_reaction(token, channel, id, emoji, user);
            }
        }?;
        self.ask_room(Ask::Frame(frame));
        Ok(())
    }

    fn read_channel(
        &self,
        token: &Secret,
        me: &str,
        channel: &str,
        asks: &mpsc::Receiver<Ask>,
        tell: &mut dyn FnMut(RoomNews),
    ) {
        loop {
            match Instance::discover(&self.address) {
                Ok(instance) => {
                    if let Err(bug) = instance.read_channel(token, me, channel, asks, tell) {
                        tell(RoomNews::Failed(NetError::BadAnswer(bug.to_string())));
                    }
                    return;
                }
                Err(error) => tell(RoomNews::Failed(error)),
            }
            // Tries again when the person asks or the live connection comes back.
            loop {
                match asks.recv() {
                    Ok(Ask::Refresh) => break,
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        }
    }

    fn restore(&self) -> Answer {
        let (saved, from_legacy) = match self.vault.read_account(VAULT, &self.address) {
            Ok(Some(saved)) => (saved, false),
            Ok(None) => match self.vault.read_account(LEGACY_VAULT, &self.address) {
                Ok(Some(saved)) => (saved, true),
                Ok(None) => return Answer::NothingSaved,
                Err(error) => {
                    eprintln!("fluxer-red: can't read the keychain: {error}");
                    return Answer::NothingSaved;
                }
            },
            Err(error) => {
                eprintln!("fluxer-red: can't read the keychain: {error}");
                return Answer::NothingSaved;
            }
        };
        let Ok(token) = std::str::from_utf8(saved.secret()).map(Secret::new) else {
            eprintln!("fluxer-red: the login in the keychain is damaged");
            return Answer::NothingSaved;
        };
        let instance = match Instance::discover(&self.address) {
            Ok(instance) => instance,
            Err(error) => {
                eprintln!("fluxer-red: can't confirm the saved login: {error}");
                return Answer::Unconfirmed;
            }
        };
        // Only an answer to the token itself can say that it was revoked.
        match instance.me(&token) {
            Ok(user) => {
                if from_legacy {
                    self.save(&token);
                }
                Answer::SignedIn(Account {
                    user,
                    token,
                    saved: true,
                })
            }
            Err(error) if error.is_signed_out() => {
                self.forget(&token);
                Answer::Failed(Problem::Revoked)
            }
            Err(error) => {
                eprintln!("fluxer-red: can't confirm the saved login: {error}");
                Answer::Unconfirmed
            }
        }
    }

    /// Returns `None` if the person cancelled.
    fn sign_in(&self, cancelled: &mpsc::Receiver<()>, show: &dyn Fn(Answer)) -> Option<Answer> {
        let started = Instance::discover(&self.address)
            .and_then(|instance| Ok((Handoff::start(&instance)?, instance)));
        let (handoff, instance) = match started {
            Ok(started) => started,
            Err(error) => return Some(Answer::Failed(problem(&error))),
        };
        show(Answer::Code {
            code: handoff.code(),
            page: handoff.approval_page(),
        });
        let deadline = Instant::now() + LOGIN_LIMIT;
        let mut wait = self.poll;
        loop {
            if cancelled.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
                if let Err(error) = handoff.cancel() {
                    eprintln!("fluxer-red: can't withdraw the login code: {error}");
                }
                return None;
            }
            wait = self.poll;
            match handoff.status() {
                Ok(HandoffStatus::Pending) => {}
                Ok(HandoffStatus::Denied) => return Some(Answer::Failed(Problem::Denied)),
                Ok(HandoffStatus::Expired) => return Some(Answer::Failed(Problem::Expired)),
                Ok(HandoffStatus::Completed { token, user }) => {
                    // The server won't send the token again, so it is saved before anything else.
                    let saved = self.save(&token);
                    let user = match user.map_or_else(|| instance.me(&token), Ok) {
                        Ok(user) => user,
                        Err(_) if cancelled.try_recv() == Err(TryRecvError::Disconnected) => {
                            self.sign_out(&token);
                            return None;
                        }
                        Err(_) if saved => return Some(Answer::Unconfirmed),
                        Err(error) => return Some(Answer::Failed(problem(&error))),
                    };
                    return Some(Answer::SignedIn(Account { user, token, saved }));
                }
                Err(NetError::Api {
                    status: 429,
                    retry_after,
                    code,
                }) if code != "HANDOFF_ATTEMPTS_EXCEEDED" => {
                    wait = retry_after.unwrap_or_default().max(self.poll);
                }
                Err(NetError::Unreachable(_)) => {}
                Err(NetError::Api { status, .. }) if status >= 500 => {}
                Err(error) => return Some(Answer::Failed(problem(&error))),
            }
            if Instant::now() > deadline {
                return Some(Answer::Failed(Problem::Offline));
            }
        }
    }

    /// Returns `None` if it was told to stop.
    fn follow(
        &self,
        token: &Secret,
        watch: &mut Watch,
        show: &dyn Fn(Answer),
        notify: &dyn Fn(Notice),
    ) -> Option<Answer> {
        loop {
            match Instance::discover(&self.address) {
                Ok(instance) => {
                    let mut tell = |news| match news {
                        News::Live(directory) => show(Answer::Live(directory)),
                        News::Members(list) => show(Answer::Members(list)),
                        News::Own(own) => show(Answer::Own(own)),
                        News::Down => show(Answer::Down),
                        News::Up => self.ask_room(Ask::Refresh),
                        News::Notice(notice) => notify(notice),
                        News::Event(frame) => self.ask_room(Ask::Frame(frame)),
                    };
                    match instance.follow(token, Pace::default(), watch, &mut tell) {
                        Ok(End::Stopped) => return None,
                        Ok(End::Outdated) => return Some(Answer::Outdated),
                        // The login is only forgotten if the API agrees that it ended.
                        Ok(End::SignedOut) => {
                            if instance.me(token).is_err_and(|e| e.is_signed_out()) {
                                self.forget(token);
                                return Some(Answer::Failed(Problem::Revoked));
                            }
                        }
                        Err(error) => eprintln!("fluxer-red: the live connection failed: {error}"),
                    }
                }
                Err(error) => eprintln!("fluxer-red: can't find the live connection: {error}"),
            }
            show(Answer::Down);
            if !watch.pause(self.lost) {
                return None;
            }
        }
    }

    /// Runs until the other side is gone, then tries once more what is left.
    fn tell_read(&self, token: &Secret, marks: &mpsc::Receiver<(String, String)>) {
        let mut left = HashMap::new();
        let mut instance = None;
        while let Ok((channel, id)) = marks.recv() {
            left.insert(channel, id);
            let mut wait = self.settle;
            loop {
                let deadline = Instant::now() + wait;
                let end = loop {
                    let rest = deadline.saturating_duration_since(Instant::now());
                    match marks.recv_timeout(rest) {
                        Ok((channel, id)) => drop(left.insert(channel, id)),
                        Err(end) => break end,
                    }
                };
                match self.send_read(token, &mut instance, &mut left) {
                    Some(retry) if end == RecvTimeoutError::Timeout => wait = retry,
                    _ => break,
                }
            }
        }
    }

    /// Returns how long to wait if something is still `left`.
    fn send_read(
        &self,
        token: &Secret,
        instance: &mut Option<Instance>,
        left: &mut HashMap<String, String>,
    ) -> Option<Duration> {
        if instance.is_none() {
            *instance = Instance::discover(&self.address).ok();
        }
        let Some(server) = instance else {
            return Some(RETRY);
        };
        let marks: Vec<_> = left.iter().map(|(c, id)| (c.clone(), id.clone())).collect();
        for (channel, id) in marks {
            if let Err(error) = server.mark_read(token, &channel, &id) {
                let wait = match &error {
                    NetError::Unreachable(_) => Some(RETRY),
                    NetError::Api {
                        status,
                        retry_after,
                        ..
                    } if *status == 429 || *status >= 500 => {
                        Some(retry_after.unwrap_or_default().max(RETRY))
                    }
                    _ => None,
                };
                eprintln!("fluxer-red: can't mark a channel read: {error}");
                if wait.is_some() {
                    // The server can have moved.
                    *instance = None;
                    return wait;
                }
            }
            left.remove(&channel);
        }
        None
    }

    fn save(&self, token: &Secret) -> bool {
        let saved = self
            .vault
            .write_account(VAULT, &self.address, token.expose().as_bytes());
        match &saved {
            Ok(()) => {
                // Once the new vault holds a login, drop any superseded entry under the old name.
                if let Err(error) = self.vault.delete_account(LEGACY_VAULT, &self.address) {
                    eprintln!(
                        "fluxer-red: can't remove the legacy login from the keychain: {error}"
                    );
                }
            }
            Err(error) => {
                eprintln!("fluxer-red: can't save the login in the keychain: {error}");
            }
        }
        saved.is_ok()
    }

    fn sign_out(&self, token: &Secret) {
        self.forget(token);
        let ended = Instance::discover(&self.address).and_then(|i| i.sign_out(token));
        if let Err(error) = ended {
            eprintln!("fluxer-red: the session is still open on the server: {error}");
        }
    }

    /// Removes this login from the keychain, unless a newer one took its place.
    fn forget(&self, token: &Secret) {
        self.forget_in(VAULT, token);
        self.forget_in(LEGACY_VAULT, token);
    }

    fn forget_in(&self, vault: &str, token: &Secret) {
        let removed = match self.vault.read_account(vault, &self.address) {
            Ok(Some(saved)) if saved.secret() == token.expose().as_bytes() => {
                self.vault.delete_account(vault, &self.address).map(drop)
            }
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = removed {
            eprintln!("fluxer-red: can't remove the login from the keychain: {error}");
        }
    }
}

fn read_file(path: &Path) -> Result<Attachment, Trouble> {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy().into_owned();
    let read = || -> std::io::Result<Option<Vec<u8>>> {
        // Opening a pipe would wait for someone to write to it.
        if !fs::metadata(path)?.is_file() {
            return Err(std::io::Error::other("not a file"));
        }
        let mut bytes = vec![];
        let file = File::open(path)?;
        if file.metadata()?.len() > MAX_BYTES {
            return Ok(None);
        }
        // It can grow while it is read.
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Ok((bytes.len() as u64 <= MAX_BYTES).then_some(bytes))
    };
    match read() {
        Ok(Some(bytes)) => Ok(Attachment {
            name,
            bytes: bytes.into(),
        }),
        Ok(None) => Err(Trouble::TooBig(name)),
        Err(error) => {
            eprintln!("fluxer-red: can't read a file to send: {error}");
            Err(Trouble::Unreadable(name))
        }
    }
}

fn decode(bytes: Vec<u8>) -> Option<Image> {
    let limits = ImageLimits::new()
        .with_first_frame_only(true)
        .with_max_pixels(4096 * 4096);
    let image = ImageCache::new(Arc::new(|| {})).load_with_limits(bytes, limits);
    if let Err(error) = image.wait() {
        eprintln!("fluxer-red: can't show an image: {error}");
        return None;
    }
    Some(image)
}

fn problem(error: &NetError) -> Problem {
    eprintln!("fluxer-red: login failed: {error}");
    match error {
        NetError::Unreachable(_) => Problem::Offline,
        // For a code the server has just made, an "invalid code" means this network is blocked.
        NetError::Api { code, .. }
            if code == "HANDOFF_ATTEMPTS_EXCEEDED" || code == "INVALID_HANDOFF_CODE" =>
        {
            Problem::Blocked
        }
        NetError::Api { .. } | NetError::BadAnswer(_) => Problem::Server,
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .expect("start a thread")
}

#[cfg(test)]
mod tests;

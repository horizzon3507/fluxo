//! The WebSocket side of the instance. It keeps sessions and replays what a client missed.

use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::{Value, json};
use tungstenite::{
    Error, Message, WebSocket,
    handshake::server::{Request, Response},
    protocol::{CloseFrame, frame::coding::CloseCode},
};

use crate::Mock;

/// How long a connection waits before it looks at the state again.
const TICK: Duration = Duration::from_millis(5);

pub(crate) struct State {
    /// Where discovery says the gateway is.
    pub url: String,
    sessions: HashMap<String, Session>,
    sessions_made: usize,
    guilds: Vec<Value>,
    direct: Vec<Value>,
    /// Communities with so many members that a session only gets everything from the ones it opened.
    large: HashSet<String>,
    /// The last message read in each channel and the mentions after it.
    reads: HashMap<String, (String, u64)>,
    pub settings: Vec<Value>,
    pub user: Value,
    pub user_settings: Value,
    /// The status the last client said it has.
    pub shown_status: Option<String>,
    /// The people of the first community, as ID, name and status.
    members: Vec<(String, String, String)>,
    /// Milliseconds, as Hello says it.
    interval: u64,
    seen: Seen,
    /// Connections older than this one end, with this close code or none.
    cut: (usize, Option<u16>),
    ignores_heartbeats: bool,
    asks_for_heartbeat: bool,
}

/// What clients have done so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub connections: usize,
    pub identifies: usize,
    pub resumes: usize,
    pub heartbeats: usize,
    /// Connections the client closed properly.
    pub goodbyes: usize,
}

struct Session {
    token: String,
    /// Every Dispatch so far. The first has sequence 1.
    log: Vec<Value>,
    /// The communities it opened.
    active: HashSet<String>,
    /// The channel with its member list open, and the ranges it gets.
    list: Option<(String, Vec<(usize, usize)>)>,
}

impl Default for State {
    fn default() -> Self {
        let channel = |id: &str, kind: u64, name: &str, parent: Option<&str>, position: u64| json!({ "id": id, "type": kind, "name": name, "parent_id": parent, "position": position });
        // VIEW_CHANNEL (1024) | SEND_MESSAGES (2048) | READ_MESSAGE_HISTORY (65536) | ADD_REACTIONS (64) | ATTACH_FILES (32768)
        let everyone = "101440";
        // The same and CHANGE_NICKNAME (1 << 26)
        let named = "274945117248"; // Also SEND_MESSAGES_IN_THREADS
        // MANAGE_MESSAGES (8192)
        let moderator = "8192";
        Self {
            url: String::new(),
            sessions: HashMap::new(),
            sessions_made: 0,
            guilds: vec![
                json!({
                    "id": "10",
                    "properties": { "name": "Fluxer em Português", "icon": "ico-fluxer", "owner_id": "2" },
                    "roles": [
                        { "id": "10", "name": "@everyone", "permissions": named, "color": 0, "position": 0 },
                        { "id": "90", "name": "Equipe", "permissions": moderator, "color": 0xE06C75, "position": 2 },
                        { "id": "91", "name": "Membros", "permissions": everyone, "color": 0x61AFEF, "position": 1 },
                    ],
                    "emojis": [
                        { "id": "9", "name": "fluxer", "animated": false },
                        { "id": "10", "name": "bolo", "animated": false },
                    ],
                    "members": [
                        { "user": { "id": "1", "username": "marina", "global_name": "Marina", "avatar": "ava-marina" }, "roles": ["90"] },
                        { "user": { "id": "2", "username": "bia", "global_name": "Bia", "avatar": "ava-bia" }, "roles": ["91"] },
                    ],
                    "threads": [channel("106", 11, "Revisão do projeto", Some("102"), 0)],
                    "channels": [
                        {
                            "id": "100", "type": 5, "name": "avisos", "parent_id": null, "position": 0,
                            "permission_overwrites": [
                                { "id": "10", "type": 0, "allow": "0", "deny": "2048" },
                            ],
                        },
                        channel("101", 4, "Conversa", None, 1),
                        channel("102", 0, "geral", Some("101"), 0),
                        channel("103", 0, "ajuda", Some("101"), 1),
                        channel("104", 2, "Sala de voz", Some("101"), 0),
                        channel("105", 4, "Projetos", None, 2),
                        channel("106", 0, "bots", Some("105"), 0),
                        { "id": "107", "type": 998, "name": "Site do Fluxer", "parent_id": "105", "position": 1, "url": "https://fluxer.com" },
                    ],
                }),
                json!({
                    "id": "11",
                    "properties": { "name": "Clube do Livro", "owner_id": "2" },
                    "roles": [{ "id": "11", "name": "@everyone", "permissions": everyone }],
                    "members": [{ "user": { "id": "1" }, "roles": [] }],
                    "channels": [channel("110", 0, "leituras", None, 0)],
                }),
                json!({
                    "id": "12",
                    "properties": { "name": "Rust Brasil", "owner_id": "1" },
                    "roles": [{ "id": "12", "name": "@everyone", "permissions": everyone }],
                    "members": [{ "user": { "id": "1" }, "roles": [] }],
                    "channels": [],
                }),
            ],
            direct: vec![
                json!({
                    "id": "200", "type": 1, "last_message_id": "900",
                    "recipients": [{ "id": "2", "username": "bia", "global_name": "Bia", "avatar": "ava-bia" }],
                }),
                json!({
                    "id": "201", "type": 3, "name": null, "last_message_id": "901",
                    "recipients": [
                        { "id": "3", "username": "caio", "global_name": null },
                        { "id": "4", "username": "davi", "global_name": "Davi" },
                    ],
                }),
            ],
            large: HashSet::from(["10".into()]),
            reads: HashMap::from([
                ("102".into(), ("1120".into(), 0)),
                ("200".into(), ("900".into(), 0)),
                ("201".into(), ("901".into(), 0)),
            ]),
            settings: Vec::new(),
            user: crate::user(),
            user_settings: json!({ "status": "online", "custom_status": null, "theme": "dark" }),
            shown_status: None,
            members: [
                ("1", "Marina", "online"),
                ("2", "Bia", "idle"),
                ("3", "caio", "offline"),
                ("4", "Davi", "offline"),
            ]
            .map(|(id, name, status)| (id.into(), name.into(), status.into()))
            .into(),
            interval: 41_250,
            seen: Seen::default(),
            cut: (0, None),
            ignores_heartbeats: false,
            asks_for_heartbeat: false,
        }
    }
}

impl Mock {
    pub fn seen(&self) -> Seen {
        self.state().gateway.seen
    }

    pub fn set_heartbeat_interval(&self, interval: Duration) {
        self.state().gateway.interval = interval.as_millis() as u64;
    }

    /// Stops answering heartbeats, as a connection that died without a word.
    pub fn ignore_heartbeats(&self, ignores: bool) {
        self.state().gateway.ignores_heartbeats = ignores;
    }

    /// Asks one client for a heartbeat.
    pub fn ask_for_heartbeat(&self) {
        self.state().gateway.asks_for_heartbeat = true;
    }

    /// Ends every connection, with a close code or by just dropping it. Sessions stay.
    pub fn cut(&self, code: Option<u16>) {
        let mut state = self.state();
        state.gateway.cut = (state.gateway.seen.connections, code);
    }

    /// Closes the gateway and opens it at another address. Sessions stay.
    pub fn move_gateway(&mut self) {
        let new = Listener::start(self.state.clone());
        std::mem::replace(&mut self.gateway, new).stop();
    }

    /// Whether a session gets everything from this community.
    pub fn has_open(&self, community: &str) -> bool {
        let state = self.state();
        let mut sessions = state.gateway.sessions.values();
        sessions.any(|session| session.active.contains(community))
    }

    /// Whether a session has the member list of this channel open.
    pub fn has_list(&self, channel: &str) -> bool {
        let state = self.state();
        let mut lists = state.gateway.sessions.values().flat_map(|s| &s.list);
        lists.any(|(id, _)| id == channel)
    }

    /// Adds someone to the first community, or changes them.
    pub fn set_member(&self, id: &str, name: &str, status: &str) {
        self.state().gateway.set_member(id, name, status);
    }

    /// The last message read in a channel.
    pub fn read_up_to(&self, channel: &str) -> Option<String> {
        let state = self.state();
        state.gateway.reads.get(channel).map(|(id, _)| id.clone())
    }

    /// Changes how the account is told about a place, as another session would.
    pub fn set_notifications(&self, settings: Value) {
        let mut state = self.state();
        let old = &mut state.gateway.settings;
        old.retain(|one| one["guild_id"] != settings["guild_id"]);
        old.push(settings.clone());
        state
            .gateway
            .dispatch("USER_GUILD_SETTINGS_UPDATE", &settings);
    }

    /// Forgets every session, so no client can resume.
    pub fn forget_sessions(&self) {
        self.state().gateway.sessions.clear();
    }

    /// Sends an event to every session, connected or not.
    pub fn dispatch(&self, event: &str, body: Value) {
        self.state().gateway.dispatch(event, &body);
    }
}

impl State {
    pub fn own_member(&mut self, community: &str) -> Option<&mut Value> {
        let guild = self.guilds.iter_mut().find(|g| g["id"] == community)?;
        let mut members = guild["members"].as_array_mut()?.iter_mut();
        members.find(|member| member["user"]["id"] == "1")
    }

    pub fn dispatch(&mut self, event: &str, body: &Value) {
        if event == "MESSAGE_CREATE" {
            self.count(body);
        }
        let community = self.large_community_of(event, body);
        for session in self.sessions.values_mut() {
            if community
                .as_ref()
                .is_none_or(|id| session.active.contains(id))
            {
                session.push(event, body.clone());
            } else if event == "MESSAGE_CREATE"
                && let (Some(community), Some(channel)) = (&community, body["channel_id"].as_str())
            {
                // The real one waits up to 30 seconds and sends several channels at once.
                let news = json!({ "guild_id": community, "channels": { channel: body["id"] } });
                session.push("PASSIVE_UPDATES", news);
            }
        }
    }

    /// Keeps the state that a new session starts with.
    fn count(&mut self, message: &Value) {
        let (channel, id) = (&message["channel_id"], &message["id"]);
        let guilds = self.guilds.iter_mut();
        let lists = guilds.filter_map(|guild| guild["channels"].as_array_mut());
        for place in lists.flatten().chain(&mut self.direct) {
            if place["id"] == *channel {
                place["last_message_id"] = id.clone();
            }
        }
        let me = &crate::user()["id"];
        let mine = message["author"]["id"] == *me;
        let direct = self.direct.iter().any(|place| place["id"] == *channel);
        let mut named = message["mentions"].as_array().into_iter().flatten();
        let named = named.any(|person| person["id"] == *me);
        let (Some(channel), Some(id)) = (channel.as_str(), id.as_str()) else {
            return;
        };
        if mine {
            self.reads.insert(channel.into(), (id.into(), 0));
        } else if (direct || named)
            && let Some((_, mentions)) = self.reads.get_mut(channel)
        {
            *mentions += 1;
        }
    }

    pub fn mark_read(&mut self, channel: &str, id: &str) {
        self.reads.insert(channel.into(), (id.into(), 0));
        let body = json!({ "channel_id": channel, "message_id": id, "mention_count": 0 });
        // Unlike other message events, this one is about the account, so nothing holds it back.
        for session in self.sessions.values_mut() {
            session.push("MESSAGE_ACK", body.clone());
        }
    }

    /// The large community a session has to open to get this event.
    fn large_community_of(&self, event: &str, body: &Value) -> Option<String> {
        let me = &crate::user()["id"];
        if !event.starts_with("MESSAGE_") {
            return None;
        }
        let mine = event == "MESSAGE_CREATE" && body["author"]["id"] == *me;
        let mut mentions = body["mentions"].as_array().into_iter().flatten();
        if mine || mentions.any(|person| person["id"] == *me) {
            return None;
        }
        let guild = self.guilds.iter().find(|guild| {
            let mut channels = guild["channels"].as_array().into_iter().flatten();
            channels.any(|channel| channel["id"] == body["channel_id"])
        })?;
        let id = guild["id"].as_str()?;
        self.large.contains(id).then(|| id.to_owned())
    }

    pub fn set_member(&mut self, id: &str, name: &str, status: &str) {
        self.members.retain(|(old, ..)| old != id);
        self.members.push((id.into(), name.into(), status.into()));
        let update = self
            .sessions
            .values()
            .map(|s| {
                s.list
                    .as_ref()
                    .map(|(channel, ranges)| self.list(channel, ranges))
            })
            .collect::<Vec<_>>();
        for (session, update) in self.sessions.values_mut().zip(update) {
            if let Some(update) = update {
                session.push("GUILD_MEMBER_LIST_UPDATE", update);
            }
        }
    }

    fn list(&self, channel: &str, ranges: &[(usize, usize)]) -> Value {
        let (mut groups, mut rows) = (Vec::new(), Vec::new());
        for group in ["90", "online", "offline"] {
            let place = |id: &str, status: &str| match (id, status) {
                (_, "offline") => "offline",
                ("1", _) => "90",
                _ => "online",
            };
            let mut people: Vec<_> = self
                .members
                .iter()
                .filter(|(id, _, status)| place(id, status) == group)
                .collect();
            people.sort_by_key(|(_, name, _)| name.to_lowercase());
            if people.is_empty() {
                continue;
            }
            let head = json!({ "id": group, "count": people.len() });
            groups.push(head.clone());
            rows.push(json!({ "group": head }));
            rows.extend(people.iter().map(|(id, name, status)| {
                let avatar = match id.as_str() {
                    "1" => Some("ava-marina"),
                    "2" => Some("ava-bia"),
                    _ => None,
                };
                let roles: &[&str] = match id.as_str() {
                    "1" => &["90"],
                    "2" => &["91"],
                    _ => &[],
                };
                json!({ "member": {
                    "user": { "id": id, "username": name, "avatar": avatar },
                    "nick": null,
                    "roles": roles,
                    "presence": { "status": status, "mobile": false, "afk": false },
                } })
            }));
        }
        let ops: Vec<Value> = ranges
            .iter()
            .map(|&(start, end)| {
                let items: Vec<_> = rows.iter().skip(start).take(end - start + 1).collect();
                json!({ "op": "SYNC", "range": [start, end], "items": items })
            })
            .collect();
        let online = self.members.iter().filter(|m| m.2 != "offline").count();
        json!({
            "guild_id": "10", "id": channel, "channel_id": channel,
            "member_count": self.members.len(), "online_count": online,
            "groups": groups, "ops": ops,
        })
    }

    fn subscribe(&mut self, session: &str, body: &Value) {
        let lists = &body["subscriptions"]["10"]["member_list_channels"];
        for (channel, ranges) in lists.as_object().into_iter().flatten() {
            let mut ranges: Vec<(usize, usize)> =
                serde_json::from_value(ranges.clone()).unwrap_or_default();
            ranges.retain(|(start, end)| start <= end && end - start < 100);
            // As if the account can't see who is in this one.
            let open = !ranges.is_empty() && channel != "106";
            // Only what the session doesn't have yet.
            let held = self.sessions.get(session).and_then(|s| s.list.as_ref());
            let held = held.filter(|(id, _)| id == channel).map(|(_, had)| had);
            let mut new = ranges.clone();
            new.retain(|range| !held.is_some_and(|had| had.contains(range)));
            let update = (open && !new.is_empty()).then(|| self.list(channel, &new));
            if let Some(session) = self.sessions.get_mut(session) {
                session.list = open.then(|| (channel.clone(), ranges));
                if let Some(update) = update {
                    session.push("GUILD_MEMBER_LIST_UPDATE", update);
                }
            }
        }
        let Some(session) = self.sessions.get_mut(session) else {
            return;
        };
        for (id, wants) in body["subscriptions"].as_object().into_iter().flatten() {
            match wants["active"].as_bool() {
                Some(true) => drop(session.active.insert(id.clone())),
                Some(false) => drop(session.active.remove(id)),
                None => {}
            }
            if wants["sync"] == true
                && let Some(guild) = self.guilds.iter().find(|guild| guild["id"] == **id)
            {
                session.push("GUILD_SYNC", guild.clone());
            }
        }
    }
}

impl Session {
    fn push(&mut self, event: &str, body: Value) {
        let seq = self.log.len() + 1;
        self.log
            .push(json!({ "op": 0, "s": seq, "t": event, "d": body }));
    }
}

pub(crate) struct Listener {
    address: SocketAddr,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start(state: Arc<Mutex<crate::State>>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("open a port");
        let address = listener.local_addr().expect("the port has an address");
        state.lock().unwrap().gateway.url = format!("ws://{address}");
        let stopped = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let stopped = stopped.clone();
            move || {
                let mut open = Vec::new();
                for stream in listener.incoming().flatten() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let (state, stopped) = (state.clone(), stopped.clone());
                    open.push(thread::spawn(move || {
                        // A client that leaves is not a problem for the server.
                        let _ = serve(stream, &state, &stopped);
                    }));
                }
                for connection in open {
                    let _ = connection.join();
                }
            }
        });
        Self {
            address,
            stopped,
            thread: Some(thread),
        }
    }

    pub fn stop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wakes the listener.
        let _ = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// The size of the error is up to tungstenite.
#[allow(clippy::result_large_err)]
fn serve(
    stream: TcpStream,
    state: &Mutex<crate::State>,
    stopped: &AtomicBool,
) -> Result<(), Error> {
    let mut query = String::new();
    let mut socket = tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
        query = request.uri().query().unwrap_or_default().to_owned();
        Ok(response)
    })
    .map_err(|_| Error::ConnectionClosed)?;
    socket.get_ref().set_read_timeout(Some(TICK))?;
    if !query.split('&').any(|part| part == "v=1") {
        return close(&mut socket, 4012);
    }
    let (number, interval) = {
        let gateway = &mut state.lock().unwrap().gateway;
        gateway.seen.connections += 1;
        (gateway.seen.connections, gateway.interval)
    };
    say(
        &mut socket,
        json!({ "op": 10, "d": { "heartbeat_interval": interval } }),
    )?;

    // The session on this connection and how much of its log was sent.
    let mut session: Option<(String, usize)> = None;
    while !stopped.load(Ordering::Relaxed) {
        let mut out = Vec::new();
        {
            let state = &mut state.lock().unwrap();
            let (last, code) = state.gateway.cut;
            if number <= last {
                drop(out);
                return match code {
                    Some(code) => close(&mut socket, code),
                    None => Ok(()),
                };
            }
            if session.is_some() && std::mem::take(&mut state.gateway.asks_for_heartbeat) {
                out.push(json!({ "op": 1, "d": null }));
            }
            if let Some((id, sent)) = &mut session
                && let Some(session) = state.gateway.sessions.get(id)
            {
                out.extend_from_slice(&session.log[*sent..]);
                *sent = session.log.len();
            }
        }
        for message in out {
            say(&mut socket, message)?;
        }
        let message = match socket.read() {
            Ok(Message::Text(text)) => serde_json::from_str::<Value>(&text).unwrap_or_default(),
            Ok(Message::Close(frame)) => {
                if frame.is_some_and(|f| f.code == CloseCode::Normal) {
                    state.lock().unwrap().gateway.seen.goodbyes += 1;
                }
                continue;
            }
            Ok(_) => continue,
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        match hear(&message, &mut state.lock().unwrap(), &mut session) {
            Heard::Nothing => {}
            Heard::Say(answer) => say(&mut socket, answer)?,
            Heard::Close(code) => return close(&mut socket, code),
        }
    }
    Ok(())
}

enum Heard {
    Nothing,
    Say(Value),
    Close(u16),
}

fn hear(message: &Value, state: &mut crate::State, session: &mut Option<(String, usize)>) -> Heard {
    let body = &message["d"];
    let token = body["token"].as_str().unwrap_or_default().to_owned();
    let gateway = &mut state.gateway;
    match message["op"].as_u64() {
        Some(1) => {
            gateway.seen.heartbeats += 1;
            if gateway.ignores_heartbeats {
                return Heard::Nothing;
            }
            Heard::Say(json!({ "op": 11 }))
        }
        Some(2 | 6) if session.is_some() => Heard::Close(4005),
        Some(2) => {
            gateway.seen.identifies += 1;
            if !state.sessions.contains(&token) || !body["properties"].is_object() {
                return Heard::Close(4004);
            }
            gateway.sessions_made += 1;
            let id = format!("session-{}", gateway.sessions_made);
            let mut new = Session {
                token,
                log: Vec::new(),
                active: HashSet::new(),
                list: None,
            };
            new.push(
                "READY",
                json!({
                    "session_id": id,
                    "version": 1,
                    "user": gateway.user,
                    "user_settings": gateway.user_settings,
                    "guilds": gateway.guilds,
                    "private_channels": gateway.direct,
                    "read_states": gateway.reads.iter().map(|(id, (last, mentions))| json!({
                        "id": id, "last_message_id": last, "mention_count": mentions, "version": "0",
                    })).collect::<Vec<_>>(),
                    "user_guild_settings": gateway.settings,
                }),
            );
            gateway.sessions.insert(id.clone(), new);
            *session = Some((id, 0));
            Heard::Nothing
        }
        Some(6) => {
            gateway.seen.resumes += 1;
            if !state.sessions.contains(&token) {
                return Heard::Close(4004);
            }
            let id = body["session_id"].as_str().unwrap_or_default();
            let Some(old) = gateway.sessions.get_mut(id) else {
                return Heard::Say(json!({ "op": 9, "d": false }));
            };
            let seq = body["seq"].as_u64().unwrap_or(u64::MAX) as usize;
            if old.token != token {
                return Heard::Close(4004);
            }
            if seq > old.log.len() {
                return Heard::Close(4007);
            }
            old.push("RESUMED", Value::Null);
            *session = Some((id.to_owned(), seq));
            Heard::Nothing
        }
        Some(3) => {
            gateway.shown_status = body["status"].as_str().map(str::to_owned);
            Heard::Nothing
        }
        Some(14) => {
            let Some((id, _)) = session else {
                return Heard::Close(4003);
            };
            gateway.subscribe(id, body);
            Heard::Nothing
        }
        _ => Heard::Close(4001),
    }
}

#[allow(clippy::result_large_err)]
fn say(socket: &mut WebSocket<TcpStream>, message: Value) -> Result<(), Error> {
    socket.send(Message::text(message.to_string()))
}

#[allow(clippy::result_large_err)]
fn close(socket: &mut WebSocket<TcpStream>, code: u16) -> Result<(), Error> {
    socket.close(Some(CloseFrame {
        code: code.into(),
        reason: "mock".into(),
    }))?;
    // Reads until the client says goodbye too, or doesn't.
    for _ in 0..200 {
        match socket.read() {
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}

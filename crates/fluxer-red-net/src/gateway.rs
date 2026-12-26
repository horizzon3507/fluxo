//! The live connection to the instance. The rules of the protocol are in `fluxer_red_core::Gateway`;
//! this has the socket, the clock and the retries.

use std::{
    hash::{BuildHasher, RandomState},
    io::{self, ErrorKind},
    net::{TcpStream, ToSocketAddrs},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    time::{Duration, Instant},
};

use fluxer_red_core::{Close, CoreError, Directory, Focus, Gateway, Members, Notice, Own, Step};
use tungstenite::{
    Error, HandshakeError, Message, WebSocket,
    client::IntoClientRequest,
    http::{Uri, header::USER_AGENT},
    protocol::{CloseFrame, frame::coding::CloseCode},
    stream::MaybeTlsStream,
};

use crate::{Instance, Secret, http::user_agent};

/// For connecting, for the server's Hello and for a write to go through.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long a read can hold back a stop.
const TICK: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// A connection that lasted this long was a good one, so the next wait is short again.
const GOOD: Duration = Duration::from_secs(60);
const RATE_LIMITED: u16 = 4008;

/// What changed on the live connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// Connected, with every place as it is now.
    Live(Directory),
    /// The connection is up, for the first time or again. Events may have been missed.
    Up,
    /// A frame with an event, for whoever follows a channel.
    Event(String),
    /// A new message the account wants to hear about.
    Notice(Notice),
    /// The account itself, at the start and when it changes.
    Own(Box<Own>),
    /// The member list that is open, or one that was open just before.
    Members(Members),
    /// The connection dropped, and another one is on the way.
    Down,
}

/// Why `Instance::follow` came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Stopped,
    /// The server doesn't take the token.
    SignedOut,
    /// This version of the app can't talk to the server.
    Outdated,
}

/// The first wait before connecting again. Each failure doubles it.
#[derive(Debug, Clone, Copy)]
pub struct Pace(pub Duration);

impl Default for Pace {
    fn default() -> Self {
        Self(Duration::from_secs(1))
    }
}

/// What is open in the app. The other end changes it, and dropping that end stops the connection.
#[derive(Debug)]
pub struct Watch {
    changes: Receiver<Focus>,
    open: Focus,
    /// The one the session knows of. A Resume keeps it.
    told: Focus,
    /// The list changed since the session was told. It can be back to the same one.
    moved: bool,
}

impl Watch {
    pub fn new() -> (Sender<Focus>, Self) {
        let (send, changes) = mpsc::channel();
        let watch = Self {
            changes,
            open: Focus::default(),
            told: Focus::default(),
            moved: false,
        };
        (send, watch)
    }

    fn take(&mut self, open: Focus) {
        self.moved |= open.list != self.open.list;
        self.open = open;
    }

    /// What to tell the session now. The server doesn't send again a list that it thinks is open,
    /// so one that was closed in between has to be closed there first.
    fn next(&mut self) -> Focus {
        let mut next = self.open.clone();
        if std::mem::take(&mut self.moved) && next.list == self.told.list {
            next.list.clear();
            next.pages = 0;
        }
        next
    }

    /// Takes in what changed. False means stop.
    fn catch_up(&mut self) -> bool {
        loop {
            match self.changes.try_recv() {
                Ok(open) => self.take(open),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    /// Waits this long, whatever changes. False means stop.
    pub fn pause(&mut self, wait: Duration) -> bool {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.changes.recv_timeout(left) {
                Ok(open) => self.take(open),
                Err(RecvTimeoutError::Timeout) => return true,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }
}

enum Outcome {
    Stopped,
    Dropped { code: Option<u16>, why: String },
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

impl Instance {
    /// Stays connected and reports to `tell`, until `watch` says to stop or the server refuses
    /// for good. It blocks, so give it a thread.
    pub fn follow(
        &self,
        token: &Secret,
        pace: Pace,
        watch: &mut Watch,
        tell: &mut dyn FnMut(News),
    ) -> Result<End, CoreError> {
        let mut gateway = Gateway::new()?;
        let mut wait = pace.0;
        let mut address = self.gateway().to_owned();
        loop {
            let start = Instant::now();
            let (code, why) = match connection(&address, &mut gateway, token, watch, tell)? {
                Outcome::Stopped => return Ok(End::Stopped),
                Outcome::Dropped { code, why } => (code, why),
            };
            eprintln!("fluxer-red: the live connection dropped: {why}");
            match gateway.close(code)? {
                Close::Retry => {}
                Close::SignedOut => return Ok(End::SignedOut),
                Close::Outdated => return Ok(End::Outdated),
            }
            tell(News::Down);
            if start.elapsed() >= GOOD {
                wait = pace.0;
            }
            let now = if code == Some(RATE_LIMITED) {
                LONGEST_WAIT
            } else {
                spread(wait)
            };
            if !watch.pause(now) {
                return Ok(End::Stopped);
            }
            wait = (wait * 2).min(LONGEST_WAIT);
            // The gateway may have moved. If the instance can't say, the last address stays.
            if let Ok(now) = self.rediscover() {
                address = now.gateway().to_owned();
            }
        }
    }
}

/// One connection, from start to end. Only a bug in the core is an error.
fn connection(
    address: &str,
    gateway: &mut Gateway,
    token: &Secret,
    watch: &mut Watch,
    tell: &mut dyn FnMut(News),
) -> Result<Outcome, CoreError> {
    let dropped = |error: Error| Outcome::Dropped {
        code: None,
        why: error.to_string(),
    };
    let mut socket = match open(address) {
        Ok(open) => open,
        Err(error) => return Ok(dropped(error)),
    };
    let mut interval = None;
    // Until Hello, this is when to give up. After it, when to send a heartbeat.
    let mut due = Instant::now() + PATIENCE;
    let mut up = false;
    // The last message about the open community may have gone down with the old connection.
    let mut tell_again = false;
    let mut own = None;
    loop {
        if !watch.catch_up() {
            goodbye(&mut socket);
            return Ok(Outcome::Stopped);
        }
        while up && (tell_again || watch.moved || watch.told != watch.open) {
            let sync = tell_again || watch.told.community != watch.open.community;
            let next = watch.next();
            let message = Gateway::subscribe(&watch.told, &next, sync)?;
            watch.told = next;
            tell_again = false;
            if let Some(message) = message
                && let Err(error) = socket.send(Message::text(message))
            {
                return Ok(dropped(error));
            }
        }
        let mut out = None;
        let left = due.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let Some(every) = interval else {
                return Ok(Outcome::Dropped {
                    code: None,
                    why: "the server never said hello".into(),
                });
            };
            let Some(beat) = gateway.beat(false)? else {
                return Ok(Outcome::Dropped {
                    code: None,
                    why: "the server stopped answering heartbeats".into(),
                });
            };
            due = Instant::now() + every;
            out = Some(beat);
        } else {
            if let Err(error) = wait_at_most(&socket, left.min(TICK)) {
                return Ok(dropped(error.into()));
            }
            let frame = match socket.read() {
                Ok(Message::Text(text)) => text,
                Ok(Message::Close(frame)) => {
                    // Sends our side of the goodbye.
                    let _ = socket.flush();
                    let code = frame.as_ref().map(|f| f.code.into());
                    let why = frame.map_or("closed".into(), |f| {
                        format!("closed with {} {}", u16::from(f.code), f.reason)
                    });
                    return Ok(Outcome::Dropped { code, why });
                }
                Ok(_) => continue,
                Err(Error::Io(error)) if is_timeout(&error) => continue,
                Err(error) => return Ok(dropped(error)),
            };
            match gateway.receive(frame.as_bytes()) {
                Ok(Step::Idle) => {}
                Ok(Step::Event) => {
                    tell(News::Event(frame.to_string()));
                    if let Some(notice) = gateway.notice()? {
                        tell(News::Notice(notice));
                    }
                }
                Ok(Step::Hello(every)) => {
                    // Zero would never stop sending.
                    let every = every.max(Duration::from_millis(20));
                    interval = Some(every);
                    due = Instant::now() + every;
                    out = Some(gateway.hail(token.expose(), os())?);
                }
                Ok(Step::Lost) => {
                    up = false;
                    out = Some(gateway.hail(token.expose(), os())?);
                }
                Ok(Step::Beat) => {
                    out = gateway.beat(true)?;
                    if let Some(every) = interval {
                        due = Instant::now() + every;
                    }
                }
                Ok(step @ (Step::Ready | Step::Resumed | Step::Synced)) => {
                    if step == Step::Ready {
                        watch.told = Focus::default();
                    }
                    if step != Step::Synced {
                        (up, tell_again) = (true, true);
                    }
                    tell_own(gateway, &mut own, tell)?;
                    tell(News::Live(gateway.directory()?));
                    tell(News::Up);
                    out = gateway.presence()?;
                }
                Ok(Step::Directory) => {
                    tell_own(gateway, &mut own, tell)?;
                    out = gateway.presence()?;
                    tell(News::Live(gateway.directory()?));
                    // A new message can also move its conversation up.
                    tell(News::Event(frame.to_string()));
                    if let Some(notice) = gateway.notice()? {
                        tell(News::Notice(notice));
                    }
                }
                Ok(Step::Members) => tell(News::Members(gateway.members()?)),
                Ok(Step::Reconnect) => {
                    return Ok(Outcome::Dropped {
                        code: None,
                        why: "the server asked for a new connection".into(),
                    });
                }
                Err(trap @ CoreError::Trap { .. }) => return Err(trap),
                Err(error) => {
                    // A new session, since a Resume would bring the same frame back.
                    return Ok(Outcome::Dropped {
                        code: Some(1000),
                        why: error.to_string(),
                    });
                }
            }
        }
        if let Some(message) = out
            && let Err(error) = socket.send(Message::text(message))
        {
            return Ok(dropped(error));
        }
    }
}

/// Reports the account if it isn't the `last` one.
fn tell_own(
    gateway: &mut Gateway,
    last: &mut Option<Own>,
    tell: &mut dyn FnMut(News),
) -> Result<(), CoreError> {
    let own = gateway.own()?;
    if last.as_ref() != Some(&own) {
        *last = Some(own.clone());
        tell(News::Own(Box::new(own)));
    }
    Ok(())
}

/// Also returns a second handle to the socket, to set how long a read waits.
// The size of the error is up to tungstenite.
#[allow(clippy::result_large_err)]
fn open(address: &str) -> Result<Socket, Error> {
    let mut request = with_version(address).into_client_request()?;
    if let Ok(agent) = user_agent().parse() {
        request.headers_mut().insert(USER_AGENT, agent);
    }
    let stream = dial(request.uri())?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    match tungstenite::client_tls(request, stream) {
        Ok((socket, _)) => Ok(socket),
        Err(HandshakeError::Failure(error)) => Err(error),
        Err(HandshakeError::Interrupted(_)) => Err(io::Error::from(ErrorKind::TimedOut).into()),
    }
}

/// Takes the stream of the socket itself: on Windows a clone keeps its own timeout.
fn wait_at_most(socket: &Socket, time: Duration) -> io::Result<()> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::Rustls(stream) => &stream.sock,
        _ => return Err(ErrorKind::Unsupported.into()),
    }
    .set_read_timeout(Some(time))
}

fn dial(uri: &Uri) -> io::Result<TcpStream> {
    let host = uri.host().unwrap_or_default();
    let port = uri.port_u16().unwrap_or(match uri.scheme_str() {
        Some("ws") => 80,
        _ => 443,
    });
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let mut last = io::Error::from(ErrorKind::NotFound);
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Adds the connection's parameters and keeps the ones the address already has. An address with no
/// path gets one, because the request line needs it.
fn with_version(address: &str) -> String {
    let (base, query) = address.split_once('?').unwrap_or((address, ""));
    let has_path = base
        .split_once("://")
        .is_some_and(|(_, rest)| rest.contains('/'));
    let slash = if has_path { "" } else { "/" };
    let joint = if query.is_empty() { "" } else { "&" };
    format!("{base}{slash}?{query}{joint}v=1&encoding=json")
}

/// Ends the session on the server too, so the account doesn't look online.
fn goodbye(socket: &mut Socket) {
    let _ = socket.close(Some(CloseFrame {
        code: CloseCode::Normal,
        reason: "".into(),
    }));
    let _ = socket.flush();
}

/// Moves the wait by up to a quarter, so clients don't all come back at once.
fn spread(wait: Duration) -> Duration {
    let random = RandomState::new().hash_one(0) % 1000;
    wait.mul_f64(0.75 + random as f64 / 2000.0)
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

fn os() -> &'static str {
    match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_keeps_its_own_parameters() {
        assert_eq!(
            with_version("wss://a.example"),
            "wss://a.example/?v=1&encoding=json"
        );
        assert_eq!(
            with_version("wss://a.example/g?x=1"),
            "wss://a.example/g?x=1&v=1&encoding=json"
        );
    }

    #[test]
    fn waits_are_spread_but_stay_close() {
        for _ in 0..100 {
            let wait = spread(Duration::from_secs(4));
            assert!(wait >= Duration::from_secs(3) && wait <= Duration::from_secs(5));
        }
    }
}

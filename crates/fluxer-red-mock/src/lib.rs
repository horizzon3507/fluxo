//! A Fluxer instance on this computer, with one account. It speaks enough of the API to test the
//! app and has a page to approve or deny a login.

mod account;
mod files;
mod gateway;
mod messages;

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard},
    thread::{self, JoinHandle},
};

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

const POLL_SECRET: &str = "mock-poll-secret";

pub struct Mock {
    address: String,
    server: Arc<Server>,
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<()>>,
    gateway: gateway::Listener,
}

#[derive(Default)]
struct State {
    handoffs: Vec<Handoff>,
    codes_made: usize,
    /// Tokens that are signed in.
    sessions: HashSet<String>,
    tokens_made: usize,
    typed: usize,
    refusal: Option<(u16, Value)>,
    refuses_discovery: bool,
    gateway: gateway::State,
    messages: messages::State,
}

struct Handoff {
    code: String,
    status: &'static str,
}

impl Mock {
    pub fn start() -> Self {
        Self::on_port(0)
    }

    pub fn on_port(port: u16) -> Self {
        let server = Arc::new(Server::http(("127.0.0.1", port)).expect("open the port"));
        let address = format!("http://{}", server.server_addr());
        let state = Arc::new(Mutex::new(State {
            messages: messages::State::new(&address),
            ..State::default()
        }));
        let gateway = gateway::Listener::start(state.clone());
        let thread = thread::spawn({
            let (server, state, address) = (server.clone(), state.clone(), address.clone());
            move || {
                for request in server.incoming_requests() {
                    answer(request, &mut state.lock().unwrap(), &address);
                }
            }
        });
        Self {
            address,
            server,
            state,
            thread: Some(thread),
            gateway,
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Does what the person would do in the browser: `completed`, `denied` or `expired`.
    pub fn settle_login(&self, status: &'static str) {
        let mut state = self.state();
        state
            .handoffs
            .last_mut()
            .expect("a login has started")
            .status = status;
    }

    /// Signs in a device and returns its token.
    pub fn sign_in(&self) -> String {
        self.state().new_session()
    }

    pub fn sessions(&self) -> usize {
        self.state().sessions.len()
    }

    /// How many sessions ever started.
    pub fn sessions_made(&self) -> usize {
        self.state().tokens_made
    }

    /// How many times someone said they were writing.
    pub fn typed(&self) -> usize {
        self.state().typed
    }

    /// Ends every session, as "sign out everywhere" does.
    pub fn revoke_all(&self) {
        self.state().sessions.clear();
    }

    /// Codes the server still accepts.
    pub fn open_logins(&self) -> usize {
        let state = self.state();
        state
            .handoffs
            .iter()
            .filter(|h| h.status == "pending")
            .count()
    }

    /// Refuses every API request with this answer, or stops refusing.
    pub fn refuse(&self, refusal: Option<(u16, Value)>) {
        self.state().refusal = refusal;
    }

    /// Answers 401 to discovery, as a proxy with its own login does.
    pub fn refuse_discovery(&self, refuses: bool) {
        self.state().refuses_discovery = refuses;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.gateway.stop();
        self.server.unblock();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl State {
    fn new_session(&mut self) -> String {
        self.tokens_made += 1;
        let token = format!("flx_mock_{}", self.tokens_made);
        self.sessions.insert(token.clone());
        token
    }

    fn find(&mut self, code: &str) -> Option<&mut Handoff> {
        let code = code.replace('-', "");
        self.handoffs.iter_mut().find(|h| h.code == code)
    }
}

fn answer(mut request: Request, state: &mut State, address: &str) {
    let mut body = Vec::new();
    // Whoever was asking gave up halfway.
    if request.as_reader().read_to_end(&mut body).is_err() {
        return;
    }
    let (body, sent) = serde_json::from_slice(&body)
        .ok()
        .map(|body: Value| (body, Vec::new()))
        .or_else(|| files::read_form(&body))
        .unwrap_or_default();
    state.messages.files.sent = sent;
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));

    if path == "/login" {
        let code = query.split("code=").nth(1).unwrap_or_default();
        let page = login_page(state, code, None);
        return send(request, 200, "text/html; charset=utf-8", page);
    }
    if let Some((action, code)) = path
        .strip_prefix("/login/")
        .and_then(|rest| rest.split_once('/'))
    {
        let status = if action == "approve" {
            "completed"
        } else {
            "denied"
        };
        let page = login_page(state, code, Some(status));
        return send(request, 200, "text/html; charset=utf-8", page);
    }
    let token = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Authorization"))
        .map(|h| h.value.to_string());
    if let Some(file) = path.strip_prefix("/files/") {
        // Files are on another server in the real one. It must not see a token.
        let found = state.messages.files.find(file);
        let good = query.split('&').any(|p| p == files::SIGNED) && token.is_none();
        return files::send(request, found.filter(|_| good));
    }
    if let Some(asset) = path.strip_prefix("/media/") {
        // Media CDN assets must not receive an authorization header.
        let known = matches!(
            asset,
            "icons/10/ico-fluxer.png"
                | "avatars/1/ava-marina.png"
                | "avatars/2/ava-bia.png"
                | "guilds/10/users/2/avatars/guild-bia.png"
                | "emojis/9.png"
                | "emojis/10.png"
        );
        return files::send(
            request,
            (known && token.is_none()).then_some(files::PICTURE),
        );
    }
    if let Some((_, file)) = path
        .strip_prefix("/api/v1/channels/")
        .or_else(|| path.strip_prefix("/api/channels/"))
        .and_then(|rest| rest.split_once("/attachments/"))
    {
        let found = state.messages.files.find(file);
        let good = token.is_some_and(|t| state.sessions.contains(&t));
        return files::send(request, found.filter(|_| good));
    }
    if path.contains("/channels/106/messages")
        && !request
            .headers()
            .iter()
            .any(|h| h.field.equiv("X-Fluxer-Features") && h.value.as_str() == "channel_threads")
    {
        return send(request, 404, "application/json", "{}".into());
    }
    let (status, body) = match &state.refusal {
        Some(refusal) if path.starts_with("/api/") => refusal.clone(),
        _ => api(
            request.method(),
            (path, query),
            token,
            &body,
            state,
            address,
        ),
    };
    send(request, status, "application/json", body.to_string());
}

fn api(
    method: &Method,
    (path, query): (&str, &str),
    token: Option<String>,
    body: &Value,
    state: &mut State,
    address: &str,
) -> (u16, Value) {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let has_secret = body["poll_secret"] == POLL_SECRET;
    match (method, parts.as_slice()) {
        (_, [".well-known", ..]) if state.refuses_discovery => (401, json!({})),
        (Method::Get, [".well-known", "fluxer"]) => (
            200,
            json!({ "endpoints": {
                "api_public": format!("{address}/api"),
                "gateway": state.gateway.url,
                "webapp": address,
                "media": format!("{address}/media"),
            }}),
        ),
        (Method::Post, ["api", "v1", "auth", "handoff", "initiate"]) => {
            state.codes_made += 1;
            let code = format!("MOCKAB{:06}", state.codes_made);
            state.handoffs.push(Handoff {
                code: code.clone(),
                status: "pending",
            });
            (
                200,
                json!({ "code": code, "poll_secret": POLL_SECRET, "return_method": "code" }),
            )
        }
        (Method::Post, ["api", "v1", "auth", "handoff", code, "status"]) => {
            let status = match state.find(code) {
                Some(_) if !has_secret => "pending",
                Some(handoff) => {
                    let status = handoff.status;
                    if status == "completed" {
                        handoff.status = "expired";
                    }
                    status
                }
                None => "expired",
            };
            if status == "completed" {
                let token = state.new_session();
                (
                    200,
                    json!({ "status": status, "token": token, "user": user() }),
                )
            } else {
                (200, json!({ "status": status }))
            }
        }
        (Method::Delete, ["api", "v1", "auth", "handoff", code]) if has_secret => {
            let code = code.to_string();
            state.handoffs.retain(|h| h.code != code);
            (204, Value::Null)
        }
        (_, ["api", "v1", rest @ ..]) => {
            let Some(token) = token.filter(|t| state.sessions.contains(t)) else {
                return (
                    401,
                    json!({ "code": "UNAUTHORIZED", "message": "Unauthorized" }),
                );
            };
            match (method, rest) {
                (Method::Get, ["users", "@me"]) => (200, state.gateway.user.clone()),
                (Method::Patch, ["users" | "guilds", ..]) => account::patch(rest, body, state),
                (Method::Post, ["users", "@me", "relationships"]) => {
                    let username = body["username"].as_str().unwrap_or_default().to_lowercase();
                    let found = ["2", "3", "4"].into_iter().find_map(|id| {
                        let (status, u) = mock_user(id);
                        (status == 200 && u["username"].as_str() == Some(username.as_str()))
                            .then_some((id, u))
                    });
                    match found {
                        Some((id, u)) => {
                            let event = json!({ "id": id, "type": 4, "user": u });
                            state.gateway.dispatch("RELATIONSHIP_ADD", &event);
                            (204, Value::Null)
                        }
                        None => not_found(),
                    }
                }
                (Method::Put, ["users", "@me", "relationships", id]) => {
                    let (status, u) = mock_user(id);
                    if status != 200 {
                        return (status, u);
                    }
                    let kind = body["type"].as_u64().unwrap_or(1);
                    let event = json!({ "id": id, "type": kind, "user": u });
                    state.gateway.dispatch("RELATIONSHIP_ADD", &event);
                    (204, Value::Null)
                }
                (Method::Delete, ["users", "@me", "relationships", id]) => {
                    let event = json!({ "id": id, "type": 0 });
                    state.gateway.dispatch("RELATIONSHIP_REMOVE", &event);
                    (204, Value::Null)
                }
                (Method::Post, ["users", "@me", "channels"]) => {
                    let recipient = body["recipient_id"].as_str().unwrap_or_default();
                    let (status, u) = mock_user(recipient);
                    if status != 200 {
                        return (status, u);
                    }
                    let channel_id = if recipient == "2" {
                        "200".to_owned()
                    } else {
                        format!("21{recipient}")
                    };
                    let channel = json!({
                        "id": channel_id,
                        "type": 1,
                        "recipients": [u],
                    });
                    state.gateway.dispatch("CHANNEL_CREATE", &channel);
                    (200, channel)
                }
                (Method::Get, ["invites", code]) => mock_invite(code),
                (Method::Post, ["invites", code]) => {
                    let (status, invite) = mock_invite(code);
                    if status != 200 {
                        return (status, invite);
                    }
                    let guild = json!({
                        "id": invite["guild"]["id"],
                        "properties": {
                            "name": invite["guild"]["name"],
                            "icon": invite["guild"]["icon"],
                        },
                        "channels": [{
                            "id": invite["channel"]["id"],
                            "type": 0,
                            "name": invite["channel"]["name"],
                            "position": 0,
                        }],
                        "roles": [],
                        "members": [],
                        "joined_at": "2026-01-01T00:00:00Z",
                    });
                    state.gateway.dispatch("GUILD_CREATE", &guild);
                    (200, invite)
                }
                (Method::Post, ["channels", _channel, "invites"]) => {
                    (200, json!({ "code": "fluxer-mock" }))
                }
                (Method::Get, ["users", id, "profile"]) => mock_profile(id, query),
                (Method::Get, ["users", id]) => mock_user(id),
                (Method::Post, ["search", "messages"]) => state.messages.search(body),
                (_, ["users", "@me", "saved-messages", rest @ ..]) => {
                    state.messages.favorites(method, rest, body, query)
                }
                (Method::Post, ["auth", "logout"]) => {
                    state.sessions.remove(&token);
                    (204, Value::Null)
                }
                (Method::Post, ["attachments", "refresh-urls"]) => {
                    let url = body["attachment_urls"][0].as_str().unwrap_or_default();
                    let path = url.split('?').next().unwrap_or_default();
                    let new = format!("{path}?{}", files::SIGNED);
                    let refreshed = json!([{ "original": url, "refreshed": new }]);
                    (200, json!({ "refreshed_urls": refreshed }))
                }
                (Method::Post, ["users", "@me", "attachment-token"]) => {
                    (200, json!({ "token": "pass" }))
                }
                // Not in the real API. It lets a test add someone or change their status.
                (Method::Put, ["people", id]) => {
                    let text = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
                    let (name, status) = (text("name"), text("status"));
                    state.gateway.set_member(id, &name, &status);
                    (204, Value::Null)
                }
                // `user` isn't in the real API. It lets a test speak for someone else.
                (Method::Post, ["channels", channel, "typing"]) => {
                    let user = match &body["user"] {
                        Value::Null => user(),
                        user => user.clone(),
                    };
                    let typing = json!({
                        "channel_id": channel,
                        "user_id": user["id"],
                        "timestamp": 1,
                        "member": { "user": user },
                    });
                    state.typed += 1;
                    state.gateway.dispatch("TYPING_START", &typing);
                    (204, Value::Null)
                }
                (Method::Get, ["channels", channel, "messages", "pins"]) => {
                    messages::pins_api(method, channel, &[], state)
                }
                (_, ["channels", channel, "pins", rest @ ..]) => {
                    messages::pins_api(method, channel, rest, state)
                }
                (_, ["channels", channel, "messages", rest @ ..]) => {
                    messages::api(method, channel, rest, query, body, state)
                }
                _ => not_found(),
            }
        }
        _ => not_found(),
    }
}

fn user() -> Value {
    json!({ "id": "1", "username": "marina", "global_name": "Marina", "avatar": "ava-marina" })
}

fn mock_user(id: &str) -> (u16, Value) {
    match id {
        "1" => (
            200,
            json!({
                "id": "1",
                "username": "marina",
                "global_name": "Marina",
                "avatar": "ava-marina",
                "accent_color": 0xE06C75,
                "bio": "Construindo comunidades abertas."
            }),
        ),
        "2" => (
            200,
            json!({
                "id": "2",
                "username": "bia",
                "global_name": "Bia",
                "avatar": "ava-bia",
                "accent_color": 0x61AFEF,
                "bio": "Design, café e tipografia."
            }),
        ),
        "3" => (
            200,
            json!({
                "id": "3",
                "username": "caio",
                "global_name": null,
                "avatar": null,
                "bio": "Sempre online de madrugada."
            }),
        ),
        "4" => (
            200,
            json!({
                "id": "4",
                "username": "davi",
                "global_name": "Davi",
                "avatar": null
            }),
        ),
        _ => not_found(),
    }
}

fn mock_profile(id: &str, query: &str) -> (u16, Value) {
    let (status, user) = mock_user(id);
    if status != 200 {
        return (status, user);
    }
    let guild_id = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("guild_id="));
    let guild_member = match (id, guild_id) {
        ("2", Some("10")) => json!({
            "nick": "Bia (Design)",
            "avatar": "guild-bia",
            "roles": ["91"],
            "joined_at": "2025-03-14T12:00:00Z"
        }),
        ("1", Some("10")) => json!({
            "nick": null,
            "avatar": null,
            "roles": ["90"],
            "joined_at": "2024-11-02T09:30:00Z"
        }),
        (_, Some("10")) => json!({
            "nick": null,
            "avatar": null,
            "roles": [],
            "joined_at": "2025-08-20T18:15:00Z"
        }),
        _ => Value::Null,
    };
    let pronouns = match id {
        "1" | "2" => json!("ela/dela"),
        "3" | "4" => json!("ele/dele"),
        _ => Value::Null,
    };
    let mutual = if query
        .split('&')
        .any(|part| part == "with_mutual_guilds=true")
    {
        json!([{ "id": "10", "nick": null }])
    } else {
        json!([])
    };
    let guild_member_profile = if guild_id == Some("10") && id == "2" {
        json!({
            "bio": "Design na comunidade Fluxer.",
            "pronouns": "ela/dela",
            "accent_color": 0xE06C75,
        })
    } else {
        Value::Null
    };
    (
        200,
        json!({
            "user": user,
            "user_profile": {
                "bio": user["bio"],
                "pronouns": pronouns,
                "accent_color": user["accent_color"],
            },
            "guild_member": guild_member,
            "guild_member_profile": guild_member_profile,
            "mutual_guilds": mutual,
        }),
    )
}

fn mock_invite(code: &str) -> (u16, Value) {
    match code {
        "rust-br" => (
            200,
            json!({
                "code": "rust-br",
                "guild": { "id": "30", "name": "Rust Brasil", "icon": null },
                "channel": { "id": "301", "name": "boas-vindas" },
                "approximate_member_count": 420,
                "approximate_presence_count": 58,
            }),
        ),
        "fluxer-pt" => (
            200,
            json!({
                "code": "fluxer-pt",
                "guild": { "id": "10", "name": "Fluxer em Português", "icon": "ico-fluxer" },
                "channel": { "id": "102", "name": "geral" },
                "approximate_member_count": 128,
                "approximate_presence_count": 24,
            }),
        ),
        _ => not_found(),
    }
}

fn not_found() -> (u16, Value) {
    (404, json!({ "code": "NOT_FOUND", "message": "Not found" }))
}

fn login_page(state: &mut State, code: &str, settle: Option<&'static str>) -> String {
    let content = match (state.find(code), settle) {
        (Some(handoff), Some(status)) if handoff.status == "pending" => {
            handoff.status = status;
            if status == "completed" {
                "<h1>Entrada aprovada</h1>".to_owned()
            } else {
                "<h1>Entrada recusada</h1>".to_owned()
            }
        }
        (Some(handoff), None) if handoff.status == "pending" => {
            let code = &handoff.code;
            let (a, b) = code.split_at(code.len() / 2);
            format!(
                "<h1>{a}-{b}</h1><p>Entrar como Marina?</p>\
                 <p><a href=\"/login/approve/{code}\">Aprovar</a> \
                 <a href=\"/login/deny/{code}\">Recusar</a></p>"
            )
        }
        _ => "<h1>Este código não vale mais</h1>".to_owned(),
    };
    format!(
        "<!doctype html><meta charset=utf-8><title>Instância local</title>\
         <body style=\"font:18px sans-serif;max-width:32rem;margin:4rem auto\">{content}"
    )
}

fn send(request: Request, status: u16, kind: &str, body: String) {
    let body = if status == 204 { String::new() } else { body };
    let kind = Header::from_bytes("Content-Type", kind).expect("a valid header");
    let _ = request.respond(
        Response::from_string(body)
            .with_status_code(status)
            .with_header(kind),
    );
}

//! The messages of each channel. Sending, editing and deleting over HTTP also tell the gateway.

use std::collections::HashMap;

use serde_json::{Value, json};
use tiny_http::Method;

use crate::{
    Mock,
    files::{Files, PICTURE, SPOILER},
};

/// 2026-12-20, a bit after 12:00 UTC, in seconds.
const START: u64 = 1_797_768_000;

#[derive(Default)]
pub(crate) struct State {
    pub files: Files,
    /// Oldest first.
    channels: HashMap<String, Vec<Value>>,
    /// Reacting user IDs keyed by `(channel, message_id, emoji_key)`.
    reactors: HashMap<(String, String, String), Vec<String>>,
    /// Pinned message IDs per channel, newest pinned first.
    pins: HashMap<String, Vec<String>>,
    saved: Vec<(String, String)>,
    made: u64,
    /// How many times pages were asked for.
    reads: usize,
}

impl State {
    pub fn favorites(
        &mut self,
        method: &Method,
        rest: &[&str],
        body: &Value,
        query: &str,
    ) -> (u16, Value) {
        match (method, rest) {
            (Method::Post, []) => {
                let (Some(channel), Some(id)) =
                    (body["channel_id"].as_str(), body["message_id"].as_str())
                else {
                    return crate::not_found();
                };
                if !self
                    .channels
                    .get(channel)
                    .is_some_and(|list| list.iter().any(|m| m["id"] == id))
                {
                    return crate::not_found();
                }
                self.saved.retain(|(_, mid)| mid != id);
                self.saved.insert(0, (channel.into(), id.into()));
                (204, Value::Null)
            }
            (Method::Delete, [id]) => {
                self.saved.retain(|(_, mid)| mid != id);
                (204, Value::Null)
            }
            (Method::Get, []) => {
                let start = query
                    .split('&')
                    .find_map(|v| v.strip_prefix("before="))
                    .and_then(|before| self.saved.iter().position(|(_, id)| id == before))
                    .map_or(0, |i| i + 1);
                let entries:Vec<_>=self.saved.iter().skip(start).take(25).map(|(channel,id)|{
                    let message=self.channels.get(channel).and_then(|list|list.iter().find(|m|m["id"]==*id));
                    json!({"id":id,"message_id":id,"channel_id":channel,"status":"available","message":message})
                }).collect();
                (200, json!(entries))
            }
            _ => crate::not_found(),
        }
    }
    pub fn search(&self, body: &Value) -> (u16, Value) {
        let Some(channel) = body["context_channel_id"].as_str() else {
            return crate::not_found();
        };
        let query = body["content"].as_str().unwrap_or_default().to_lowercase();
        let matches: Vec<_> = self
            .channels
            .get(channel)
            .into_iter()
            .flatten()
            .rev()
            .filter(|m| {
                m["content"]
                    .as_str()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(&query)
            })
            .collect();
        let page = body["page"].as_u64().unwrap_or(1).clamp(1, 400) as usize;
        let limit = body["hits_per_page"].as_u64().unwrap_or(25).clamp(1, 25) as usize;
        let messages: Vec<_> = matches
            .iter()
            .skip((page - 1) * limit)
            .take(limit)
            .collect();
        (
            200,
            json!({"messages":messages,"total":matches.len(),"page":page,"hits_per_page":limit}),
        )
    }

    pub fn new(address: &str) -> Self {
        let mut state = Self {
            files: Files::new(address),
            ..Self::default()
        };
        let (bia, caio) = (person("2", "bia", "Bia"), person("3", "caio", "Caio"));
        for i in 0..117 {
            let author = if i % 7 < 4 { &bia } else { &caio };
            let text = match i % 9 {
                4 => format!(
                    "Mensagem {} com um texto bem mais comprido, que passa de uma linha quando a \
                     janela fica estreita, para a lista ter linhas de alturas diferentes.",
                    i + 1
                ),
                _ => format!("Mensagem {}", i + 1),
            };
            state.add("102", author, &text);
        }
        state.add("102", &caio, SAMPLE);
        state.channels.get_mut("102").unwrap()[117]["pinned"] = json!(true);
        let pinned_id = state.channels["102"][117]["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !pinned_id.is_empty() {
            state.pins.insert("102".into(), vec![pinned_id]);
        }
        let last = state.channels["102"][117].clone();
        let mut reply = state.draft("102", &bia, "Ficou *ótimo* 🎉");
        reply["type"] = json!(19);
        reply["referenced_message"] = last;
        reply["attachments"] = json!([
            state.files.add("tela.png", PICTURE, 0),
            state.files.add("surpresa.png", PICTURE, SPOILER),
            state
                .files
                .add("notas da reunião.txt", b"Levar o bolo.\n", 0),
        ]);
        reply["reactions"] = json!([
            { "emoji": { "name": "🎉" }, "count": 2, "me": true },
            { "emoji": { "name": "fluxer", "id": "9" }, "count": 1 },
        ]);
        let reply_id = reply["id"].as_str().unwrap().to_owned();
        state.reactors.insert(
            ("102".into(), reply_id.clone(), "🎉".into()),
            vec!["1".into(), "2".into()],
        );
        state.reactors.insert(
            ("102".into(), reply_id, "fluxer:9".into()),
            vec!["2".into()],
        );
        state.put("102", reply);
        let mut rich = state.draft(
            "102",
            &caio,
            "Encontro marcado para <t:1798212645:F> (<t:1798212645:R>).",
        );
        rich["embeds"] = json!([{
            "title": "Notas da versão 0.4",
            "description": "Embeds, figurinhas e datas formatadas no chat.",
            "url": "https://fluxer.com/releases",
            "color": 0xE06C75,
            "author": { "name": "Equipe Fluxer" },
            "footer": { "text": "fluxer-red" },
            "timestamp": "2026-12-25T15:30:00.000Z",
            "fields": [
                { "name": "Status", "value": "Pronto", "inline": true },
                { "name": "Plataformas", "value": "Linux, macOS, Windows", "inline": true }
            ]
        }]);
        rich["sticker_items"] = json!([
            { "id": "901", "name": "aceno", "format_type": 1 }
        ]);
        state.put("102", rich);
        state.add("200", &bia, "Oi, <@1>! Tudo bem?");
        state.add("200", &crate::user(), "Tudo! E você?");
        let mut join = state.draft("201", &caio, "");
        join["type"] = json!(1);
        join["mentions"] = json!([person("4", "davi", "Davi")]);
        state.put("201", join);
        state.add("201", &caio, "Bem-vindo, Davi");
        state.add(
            "100",
            &bia,
            "Bem-vindos ao canal de avisos. Somente administradores publicam aqui.",
        );
        state.add(
            "100",
            &caio,
            "A versão 1 do fluxer-red já está disponível para testes na instância local.",
        );
        state.add("110", &bia, "Qual livro vamos ler neste mês?");
        state.add("106", &bia, "Já conferiram a nova versão do projeto?");
        state
    }
}

const SAMPLE: &str = "# Novidades da semana\n\
**Negrito**, *itálico*, __sublinhado__, ~~riscado~~ e `código`.\n\
> Uma citação\n\
> de duas linhas\n\
- Primeiro item\n  - Item de dentro\n1. Item numerado\n\
```rust\nfn main() {\n    println!(\"oi\");\n}\n```\n\
Um ||segredo||, o canal <#103>, a <@2> e o emoji <:fluxer:9>.\n\
Veja [o site do **Fluxer**](https://fluxer.com) ou https://fluxer.com/docs.\n\
-# Uma nota pequena";

fn person(id: &str, username: &str, name: &str) -> Value {
    let avatar = match id {
        "1" => Some("ava-marina"),
        "2" => Some("ava-bia"),
        _ => None,
    };
    json!({ "id": id, "username": username, "global_name": name, "avatar": avatar })
}

impl State {
    fn draft(&mut self, channel: &str, author: &Value, content: &str) -> Value {
        self.made += 1;
        let people = [
            crate::user(),
            person("2", "bia", "Bia"),
            person("3", "caio", "Caio"),
        ];
        let named = |p: &Value| content.contains(&format!("<@{}>", p["id"].as_str().unwrap()));
        json!({
            "id": (1000 + self.made).to_string(),
            "channel_id": channel,
            "author": author,
            "type": 0,
            "flags": 0,
            "content": content,
            "timestamp": timestamp(START + self.made * 1500),
            "edited_timestamp": null,
            "mentions": people.iter().filter(|p| named(p)).collect::<Vec<_>>(),
            "attachments": [],
        })
    }

    fn put(&mut self, channel: &str, message: Value) {
        self.channels
            .entry(channel.to_owned())
            .or_default()
            .push(message);
    }

    fn add(&mut self, channel: &str, author: &Value, content: &str) -> Value {
        let message = self.draft(channel, author, content);
        self.put(channel, message.clone());
        message
    }
}

fn timestamp(seconds: u64) -> String {
    let (day, rest) = (20 + (seconds - (START - 43_200)) / 86_400, seconds % 86_400);
    format!(
        "2026-12-{day:02}T{:02}:{:02}:{:02}.000Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

impl Mock {
    /// How many messages a channel has.
    pub fn count(&self, channel: &str) -> usize {
        let state = self.state();
        state.messages.channels.get(channel).map_or(0, Vec::len)
    }

    /// Someone else sends a message. Returns its ID.
    pub fn say(&self, channel: &str, content: &str) -> String {
        let state = &mut *self.state();
        let message = state
            .messages
            .add(channel, &person("2", "bia", "Bia"), content);
        state.gateway.dispatch("MESSAGE_CREATE", &message);
        message["id"].as_str().unwrap().to_owned()
    }

    /// Changes a message and tells the gateway, unless `silent`.
    pub fn edit(&self, channel: &str, id: &str, content: &str, silent: bool) {
        let state = &mut *self.state();
        let list = state.messages.channels.entry(channel.into()).or_default();
        if let Some(message) = list.iter_mut().find(|m| m["id"] == id) {
            message["content"] = json!(content);
            message["edited_timestamp"] = message["timestamp"].clone();
            if !silent {
                state.gateway.dispatch("MESSAGE_UPDATE", message);
            }
        }
    }

    /// Someone else reacts to a message, or takes it back.
    pub fn react(&self, channel: &str, id: &str, emoji: &str, on: bool) {
        let emoji = json!({ "name": emoji });
        react(&mut self.state(), (channel, id), "2", &emoji, on);
    }

    pub fn reactions(&self, channel: &str, id: &str) -> Value {
        let state = self.state();
        let mut list = state.messages.channels[channel].iter();
        let message = list.find(|m| m["id"] == id);
        message.map_or(Value::Null, |m| m["reactions"].clone())
    }

    pub fn delete(&self, channel: &str, id: &str) {
        delete(&mut self.state(), channel, id);
    }

    /// How many pages of messages were asked for.
    pub fn reads(&self) -> usize {
        self.state().messages.reads
    }
}

fn person_by_id(id: &str) -> Value {
    match id {
        "1" => crate::user(),
        "2" => person("2", "bia", "Bia"),
        "3" => person("3", "caio", "Caio"),
        "4" => person("4", "davi", "Davi"),
        other => person(other, other, other),
    }
}

fn emoji_key(emoji: &Value) -> String {
    let name = emoji["name"].as_str().unwrap_or_default();
    match emoji["id"].as_str().filter(|id| !id.is_empty()) {
        Some(id) => format!("{name}:{id}"),
        None => name.to_owned(),
    }
}

/// Adds or takes away one person's reaction. Returns false if there is no such message.
fn react(
    state: &mut crate::State,
    (channel, id): (&str, &str),
    user: &str,
    emoji: &Value,
    on: bool,
) -> bool {
    let list = state.messages.channels.entry(channel.into()).or_default();
    let Some(message) = list.iter_mut().find(|m| m["id"] == id) else {
        return false;
    };
    let key = (channel.to_owned(), id.to_owned(), emoji_key(emoji));
    let users = state.messages.reactors.entry(key.clone()).or_default();
    let had = users.iter().any(|u| u == user);
    if on && !had {
        users.push(user.to_owned());
    } else if !on && had {
        users.retain(|u| u != user);
    } else {
        return true;
    }
    let count = users.len() as u64;
    let mine = users.iter().any(|u| u == "1");
    if count == 0 {
        state.messages.reactors.remove(&key);
    }
    let mut reactions = message["reactions"].as_array().cloned().unwrap_or_default();
    let found = reactions.iter().position(|r| r["emoji"] == *emoji);
    match found {
        Some(i) if count == 0 => {
            reactions.remove(i);
        }
        Some(i) => {
            reactions[i]["count"] = json!(count);
            if mine {
                reactions[i]["me"] = json!(true);
            } else if let Some(obj) = reactions[i].as_object_mut() {
                obj.remove("me");
            }
        }
        None if count > 0 => {
            let mut item = json!({ "emoji": emoji, "count": count });
            if mine {
                item["me"] = json!(true);
            }
            reactions.push(item);
        }
        None => {}
    }
    message["reactions"] = json!(reactions);
    let event = if on {
        "MESSAGE_REACTION_ADD"
    } else {
        "MESSAGE_REACTION_REMOVE"
    };
    let data = json!({ "user_id": user, "channel_id": channel, "message_id": id, "emoji": emoji });
    state.gateway.dispatch(event, &data);
    true
}

/// The emoji in a path: escaped, and as `name:id` for a custom one.
fn read_emoji(part: &str) -> Option<Value> {
    let mut bytes = Vec::new();
    let mut rest = part.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        if *first == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(*first);
        }
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(match text.split_once(':') {
        Some((name, id)) => json!({ "name": name, "id": id }),
        None => json!({ "name": text }),
    })
}

fn delete(state: &mut crate::State, channel: &str, id: &str) {
    let list = state.messages.channels.entry(channel.into()).or_default();
    list.retain(|m| m["id"] != id);
    let gone = json!({ "id": id, "channel_id": channel });
    state.gateway.dispatch("MESSAGE_DELETE", &gone);
}

pub(crate) fn api(
    method: &Method,
    channel: &str,
    rest: &[&str],
    query: &str,
    body: &Value,
    state: &mut crate::State,
) -> (u16, Value) {
    match (method, rest) {
        (Method::Get, []) => {
            state.messages.reads += 1;
            let number = |name: &str| {
                let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
                pairs.find(|(key, _)| *key == name)?.1.parse::<u64>().ok()
            };
            let before = number("before").unwrap_or(u64::MAX);
            let id = |m: &Value| m["id"].as_str().unwrap().parse::<u64>().unwrap();
            let list = state.messages.channels.get(channel);
            let page: Vec<&Value> = list
                .into_iter()
                .flatten()
                .rev()
                .filter(|m| id(m) < before)
                .take(number("limit").unwrap_or(50) as usize)
                .collect();
            (200, json!(page))
        }
        // `author` isn't in the real API. It lets a test speak for someone else.
        (Method::Post, []) => {
            let author = match &body["author"] {
                Value::Null => crate::user(),
                author => author.clone(),
            };
            let list = state.messages.channels.get(channel).into_iter().flatten();
            // The real API keeps it for 5 minutes.
            if let Some(sent) = list
                .clone()
                .find(|m| m["nonce"].is_string() && m["nonce"] == body["nonce"])
            {
                return (200, sent.clone());
            }
            let answered = list
                .clone()
                .find(|m| m["id"] == body["message_reference"]["message_id"])
                .cloned();
            let content = body["content"].as_str().unwrap_or_default();
            let sent = std::mem::take(&mut state.messages.files.sent);
            if content.trim().is_empty() && sent.is_empty() {
                return (400, json!({ "code": "CANNOT_SEND_EMPTY_MESSAGE" }));
            }
            let mut message = state.messages.draft(channel, &author, content);
            message["nonce"] = body["nonce"].clone();
            let files = &mut state.messages.files;
            message["attachments"] = sent
                .iter()
                .enumerate()
                .map(|(i, bytes)| {
                    let name = body["attachments"][i]["filename"]
                        .as_str()
                        .unwrap_or("arquivo");
                    files.add(name, bytes, 0)
                })
                .collect();
            if !body["message_reference"].is_null() {
                message["type"] = json!(19);
                message["referenced_message"] = json!(answered);
            }
            state.messages.put(channel, message.clone());
            state.gateway.dispatch("MESSAGE_CREATE", &message);
            (200, message)
        }
        (Method::Post, [id, "ack"]) => {
            state.gateway.mark_read(channel, id);
            (204, Value::Null)
        }
        (Method::Get, [id, "reactions", emoji]) => {
            let Some(emoji) = read_emoji(emoji) else {
                return (400, json!({ "code": "INVALID_FORM_BODY" }));
            };
            let list = state.messages.channels.get(channel);
            if !list.is_some_and(|list| list.iter().any(|m| m["id"] == *id)) {
                return (404, json!({ "code": "UNKNOWN_MESSAGE" }));
            }
            let after = query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(k, _)| *k == "after")
                .map(|(_, v)| v);
            let limit = query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(k, _)| *k == "limit")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(100)
                .clamp(1, 100);
            let key = (channel.to_owned(), (*id).to_owned(), emoji_key(&emoji));
            let all = state
                .messages
                .reactors
                .get(&key)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let start = after
                .and_then(|id| all.iter().position(|u| u == id).map(|i| i + 1))
                .unwrap_or(0);
            let users: Vec<Value> = all[start..]
                .iter()
                .take(limit)
                .map(|uid| person_by_id(uid))
                .collect();
            (200, json!(users))
        }
        // `user` isn't in the real API. It lets a test speak for someone else.
        (Method::Put | Method::Delete, [id, "reactions", emoji, "@me"]) => {
            let Some(emoji) = read_emoji(emoji) else {
                return (400, json!({ "code": "INVALID_FORM_BODY" }));
            };
            let user = body["user"].as_str().unwrap_or("1");
            if react(state, (channel, id), user, &emoji, *method == Method::Put) {
                (204, Value::Null)
            } else {
                (404, json!({ "code": "UNKNOWN_MESSAGE" }))
            }
        }
        (Method::Delete, [id, "reactions", emoji, user]) => {
            let Some(emoji) = read_emoji(emoji) else {
                return (400, json!({ "code": "INVALID_FORM_BODY" }));
            };
            if react(state, (channel, id), user, &emoji, false) {
                (204, Value::Null)
            } else {
                (404, json!({ "code": "UNKNOWN_MESSAGE" }))
            }
        }
        (Method::Patch, [id]) => {
            let list = state.messages.channels.entry(channel.into()).or_default();
            let Some(message) = list.iter_mut().find(|m| m["id"] == *id) else {
                return crate::not_found();
            };
            message["content"] = body["content"].clone();
            message["edited_timestamp"] = message["timestamp"].clone();
            state.gateway.dispatch("MESSAGE_UPDATE", message);
            (200, message.clone())
        }
        (Method::Delete, [id]) => {
            let list = state.messages.channels.get(channel);
            if !list.is_some_and(|list| list.iter().any(|m| m["id"] == *id)) {
                return (404, json!({ "code": "UNKNOWN_MESSAGE" }));
            }
            delete(state, channel, id);
            (204, Value::Null)
        }
        _ => crate::not_found(),
    }
}

pub(crate) fn pins_api(
    method: &Method,
    channel: &str,
    rest: &[&str],
    state: &mut crate::State,
) -> (u16, Value) {
    match (method, rest) {
        (Method::Get, []) => {
            let ids = state
                .messages
                .pins
                .get(channel)
                .cloned()
                .unwrap_or_default();
            let list = state.messages.channels.get(channel);
            let items: Vec<Value> = ids
                .iter()
                .filter_map(|id| list.and_then(|msgs| msgs.iter().find(|m| m["id"] == *id)))
                .map(|msg| {
                    let mut m = msg.clone();
                    m["pinned"] = json!(true);
                    json!({
                        "message": m,
                        "pinned_at": msg["timestamp"],
                    })
                })
                .collect();
            (200, json!({ "items": items, "has_more": false }))
        }
        (Method::Put, [id]) => {
            let exists = state
                .messages
                .channels
                .get(channel)
                .is_some_and(|list| list.iter().any(|m| m["id"] == *id));
            if !exists {
                return (404, json!({ "code": "UNKNOWN_MESSAGE" }));
            }
            let entry = state.messages.pins.entry(channel.into()).or_default();
            if !entry.iter().any(|existing| existing == id) {
                entry.insert(0, (*id).to_owned());
            }
            (204, Value::Null)
        }
        (Method::Delete, [id]) => {
            if let Some(entry) = state.messages.pins.get_mut(channel) {
                entry.retain(|existing| existing != id);
            }
            (204, Value::Null)
        }
        _ => crate::not_found(),
    }
}

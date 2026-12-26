//! Searches indexed messages across a channel, a community, direct messages, or everywhere.

use std::collections::HashMap;

use serde_json::{Value, json};
use ureq::http::Method;

use crate::{Instance, Message, NetError, Secret};

/// Which channels a message search covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchScope {
    /// Only one channel (guild channel or direct message).
    Channel(String),
    /// Every readable channel in one community.
    Community(String),
    /// All direct message and group direct message channels.
    Direct,
    /// Every community and direct message channel the account can read.
    All,
}

/// Parameters for `POST /v1/search/messages`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub scope: SearchScope,
    /// 1-based page number (1..=400).
    pub page: u32,
    /// Page size (1..=25).
    pub hits_per_page: u32,
}

impl SearchQuery {
    pub fn new(text: impl Into<String>, scope: SearchScope) -> Self {
        Self {
            text: text.into(),
            scope,
            page: 1,
            hits_per_page: 25,
        }
    }
}

/// One matching message paired with the channel it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub channel_id: String,
    pub message: Message,
}

/// One page of matching messages returned by the search backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub total: u64,
    pub page: u32,
    pub hits_per_page: u32,
}

/// Answer from `POST /v1/search/messages`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchOutcome {
    Ready(SearchPage),
    /// At least one channel in scope is still being indexed; retry later.
    Indexing,
}

impl Instance {
    /// Searches indexed messages in `query.scope` for `query.text`.
    pub fn search_messages(
        &self,
        token: &Secret,
        me: &str,
        query: &SearchQuery,
    ) -> Result<SearchOutcome, NetError> {
        let mut body = json!({
            "page": query.page.clamp(1, 400),
            "hits_per_page": query.hits_per_page.clamp(1, 25),
            "sort_by": "timestamp",
            "sort_order": "desc",
        });
        let trimmed = query.text.trim();
        if !trimmed.is_empty() {
            body["content"] = json!(trimmed);
        }
        match &query.scope {
            SearchScope::Channel(id) => {
                body["scope"] = json!("current");
                body["context_channel_id"] = json!(id);
            }
            SearchScope::Community(id) => {
                body["scope"] = json!("current");
                body["context_guild_id"] = json!(id);
            }
            SearchScope::Direct => {
                body["scope"] = json!("all_dms");
            }
            SearchScope::All => {
                body["scope"] = json!("all");
            }
        }
        let url = self.url("/search/messages");
        let answer: Value = self
            .http
            .json(Method::POST, &url, Some(token), Some(&body))?;
        if answer
            .get("indexing")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Ok(SearchOutcome::Indexing);
        }
        let raw_messages = answer
            .get("messages")
            .and_then(Value::as_array)
            .ok_or_else(|| NetError::BadAnswer("missing messages array in search result".into()))?;
        let hits = parse_search_hits(raw_messages, me)?;
        let total = answer
            .get("total")
            .and_then(Value::as_u64)
            .unwrap_or(hits.len() as u64);
        let page = answer
            .get("page")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or_else(|| query.page.clamp(1, 400));
        let hits_per_page = answer
            .get("hits_per_page")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or_else(|| query.hits_per_page.clamp(1, 25));
        Ok(SearchOutcome::Ready(SearchPage {
            hits,
            total,
            page,
            hits_per_page,
        }))
    }
}

/// Parses wire messages via the Blood core `Room` while preserving the server's order and each
/// message's `channel_id`.
pub(crate) fn parse_search_hits(
    raw_messages: &[Value],
    me: &str,
) -> Result<Vec<SearchHit>, NetError> {
    if raw_messages.is_empty() {
        return Ok(Vec::new());
    }
    let order: Vec<(String, String)> = raw_messages
        .iter()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.to_owned();
            let channel_id = m.get("channel_id")?.as_str()?.to_owned();
            Some((id, channel_id))
        })
        .collect();
    let array_json =
        serde_json::to_string(raw_messages).map_err(|e| NetError::BadAnswer(e.to_string()))?;
    let mut room =
        fluxer_red_core::Room::new("", me).map_err(|e| NetError::BadAnswer(e.to_string()))?;
    room.put_newest(&array_json, raw_messages.len().max(1) as u64)
        .map_err(|e| NetError::BadAnswer(e.to_string()))?;
    let parsed = room
        .read()
        .map_err(|e| NetError::BadAnswer(e.to_string()))?
        .messages;
    let mut by_id: HashMap<String, Message> =
        parsed.into_iter().map(|m| (m.id.clone(), m)).collect();
    let mut hits = Vec::with_capacity(order.len());
    for (id, channel_id) in order {
        if let Some(message) = by_id.remove(&id) {
            hits.push(SearchHit {
                channel_id,
                message,
            });
        }
    }
    Ok(hits)
}

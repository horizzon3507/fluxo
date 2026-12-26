use crate::{Instance, NetError, SearchHit, Secret, search::parse_search_hits};
use serde_json::{Value, json};
use ureq::http::Method;

pub struct SavedPage {
    pub entries: Vec<(String, Option<SearchHit>)>,
    pub before: Option<String>,
}

impl Instance {
    pub fn saved_messages(
        &self,
        token: &Secret,
        me: &str,
        before: Option<&str>,
    ) -> Result<SavedPage, NetError> {
        let mut url = self.url("/users/@me/saved-messages?limit=25");
        if let Some(cursor) = before {
            url.push_str("&before=");
            url.push_str(cursor);
        }
        let entries: Vec<Value> = self.http.json(Method::GET, &url, Some(token), None)?;
        let next = if entries.len() == 25 {
            entries
                .last()
                .and_then(|e| e["message_id"].as_str())
                .filter(|id| Some(*id) != before)
                .map(str::to_owned)
        } else {
            None
        };
        let mut messages = Vec::new();
        let mut ids = Vec::new();
        for mut entry in entries {
            let Some(id) = entry["message_id"].as_str() else {
                continue;
            };
            ids.push(id.to_owned());
            if entry["status"] == "available" && entry["message"].is_object() {
                messages.push(entry["message"].take());
            }
        }
        let mut hits: std::collections::HashMap<_, _> = parse_search_hits(&messages, me)?
            .into_iter()
            .map(|hit| (hit.message.id.clone(), hit))
            .collect();
        Ok(SavedPage {
            entries: ids
                .into_iter()
                .map(|id| {
                    let hit = hits.remove(&id);
                    (id, hit)
                })
                .collect(),
            before: next,
        })
    }
    pub fn set_saved(
        &self,
        token: &Secret,
        channel: &str,
        id: &str,
        save: bool,
    ) -> Result<(), NetError> {
        if save {
            self.http.empty(
                Method::POST,
                &self.url("/users/@me/saved-messages"),
                Some(token),
                Some(&json!({"channel_id":channel,"message_id":id})),
            )
        } else {
            self.http.empty(
                Method::DELETE,
                &self.url(&format!("/users/@me/saved-messages/{id}")),
                Some(token),
                None,
            )
        }
    }
}

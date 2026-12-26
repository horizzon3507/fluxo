//! The files of messages: reads images, and puts files in the message that takes them.

use std::{
    fmt,
    io::{Cursor, Read},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;
use serde_json::{Value, json};
use ureq::http::Method;

use crate::{
    Instance, NetError, Secret,
    http::Upload,
    instance::{checked, is_local},
};

/// In seconds, before a signed address ends.
const MARGIN: u64 = 5 * 60;
const MAX_IMAGE: u64 = 8 * 1024 * 1024;

/// A file to send.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub bytes: Arc<[u8]>,
}

impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Attachment({} bytes)", self.bytes.len())
    }
}

impl Instance {
    /// The image at the address of a message's file, still and at most `width` pixels wide.
    pub fn image(&self, token: &Secret, url: &str, width: u32) -> Result<Vec<u8>, NetError> {
        let url = self.signed_again(token, url)?;
        let ours = self.serves(&url);
        // Only the instance's own media proxy understands resize query params; external URLs
        // (such as signed embed images) must keep their exact query string intact.
        let address = if ours {
            with(&url, &format!("width={width}&format=webp"))
        } else {
            url
        };
        // No other server can see the token.
        let token = ours.then_some(token);
        self.http.file(&address, token, MAX_IMAGE)
    }

    /// An address that opens a message's file in a browser, for some minutes at least.
    pub fn link(&self, token: &Secret, url: &str) -> Result<String, NetError> {
        let url = self.signed_again(token, url)?;
        if !self.serves(&url) {
            return Ok(url);
        }
        #[derive(Deserialize)]
        struct Pass {
            token: String,
        }
        let path = self.url("/users/@me/attachment-token");
        let body = json!({ "url": url });
        let pass: Pass = self
            .http
            .json(Method::POST, &path, Some(token), Some(&body))?;
        Ok(with(&url, &format!("mt={}", pass.token)))
    }

    /// Some instances serve files from the API itself, with or without its version in the path.
    fn serves(&self, url: &str) -> bool {
        let api = self.api.trim_end_matches("/v1");
        url.strip_prefix(api).is_some_and(|rest| {
            let rest = rest.strip_prefix("/v1").unwrap_or(rest);
            rest.starts_with("/channels/")
        })
    }

    /// The address of a file works for a day. This gets a new one when that is about to end.
    fn signed_again(&self, token: &Secret, url: &str) -> Result<String, NetError> {
        let local = is_local(&self.address);
        checked(url, "https", local)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        if ends(url).is_none_or(|end| end > now.unwrap_or_default().as_secs() + MARGIN) {
            return Ok(url.to_owned());
        }
        #[derive(Deserialize)]
        struct Answer {
            refreshed_urls: Vec<Signed>,
        }
        #[derive(Deserialize)]
        struct Signed {
            refreshed: String,
        }
        let path = self.url("/attachments/refresh-urls");
        let body = json!({ "attachment_urls": [url] });
        let answer: Answer = self
            .http
            .json(Method::POST, &path, Some(token), Some(&body))?;
        let signed = answer.refreshed_urls.into_iter().next();
        let new = signed.map_or_else(|| url.to_owned(), |signed| signed.refreshed);
        checked(&new, "https", local)?;
        Ok(new)
    }
}

/// When a signed address stops working, in seconds since 1970.
fn ends(url: &str) -> Option<u64> {
    let (_, query) = url.split_once('?')?;
    let end = query.split('&').find_map(|pair| pair.strip_prefix("ex="))?;
    // 0 is for one that never ends.
    u64::from_str_radix(end, 16).ok().filter(|end| *end > 0)
}

fn with(url: &str, query: &str) -> String {
    let mark = if url.contains('?') { '&' } else { '?' };
    format!("{url}{mark}{query}")
}

/// A message with its files after it, as the API takes them.
pub(crate) fn form(message: &Value, files: &[Attachment], boundary: &str) -> Upload {
    let mut parts: Vec<Arc<[u8]>> = Vec::new();
    let mut text = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\
         Content-Type: application/json\r\n\r\n{message}\r\n"
    );
    for (i, file) in files.iter().enumerate() {
        text += &format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files[{i}]\"; filename=\"{}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n",
            quoted(&file.name)
        );
        parts.push(text.into_bytes().into());
        parts.push(file.bytes.clone());
        text = "\r\n".to_owned();
    }
    text += &format!("--{boundary}--\r\n");
    parts.push(text.into_bytes().into());
    let length = parts.iter().map(|part| part.len() as u64).sum();
    let mut bytes: Box<dyn Read> = Box::new(std::io::empty());
    for part in parts {
        bytes = Box::new(bytes.chain(Cursor::new(part)));
    }
    Upload {
        kind: format!("multipart/form-data; boundary={boundary}"),
        length,
        bytes,
    }
}

/// As browsers do it, so a name can't end its header.
fn quoted(name: &str) -> String {
    name.replace('"', "%22")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_form_says_its_length_and_keeps_names_in_their_header() {
        let file = |name: &str, bytes: &[u8]| Attachment {
            name: name.into(),
            bytes: bytes.into(),
        };
        let files = [file("a\"\r\nX: 1.png", b"\0\r\n"), file("b.txt", b"oi")];
        let mut form = form(&json!({ "content": "" }), &files, "xyz");
        let mut all = Vec::new();
        form.bytes.read_to_end(&mut all).unwrap();
        assert_eq!(form.length, all.len() as u64);
        let text = String::from_utf8(all).unwrap();
        assert!(text.starts_with("--xyz\r\n") && text.ends_with("\r\noi\r\n--xyz--\r\n"));
        assert!(text.contains("filename=\"a%22%0D%0AX: 1.png\"\r\n"));
        assert!(text.contains("\r\n\r\n\0\r\n\r\n--xyz\r\n"));
    }
}

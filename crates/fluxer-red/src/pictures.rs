//! The files of messages: the images near the screen, and the addresses that open the rest.

use std::{collections::HashMap, ops::Range};

use fluxer_red_net::{File, Message};
use rune::{
    El, Tx, col, el,
    image::{Image, SurfaceFit},
    row, text,
};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::{
    app::State,
    message::{self, is_revealed},
    service::FileNews,
    session::Session,
};

/// In points.
const WIDEST: f32 = 400.0;
const TALLEST: f32 = 300.0;
/// Pixels asked for each point, for screens with small ones.
const SHARPNESS: f32 = 2.0;
/// How many messages around the ones on the screen have their images ready.
const AROUND: usize = 4;
/// Requests at the same time.
const LINES: usize = 4;
/// What images away from the screen can keep, before they go.
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_COUNT: usize = 64;

/// The images of the open channel, by the ID of their file.
#[derive(Default)]
pub struct Pictures {
    all: HashMap<String, Picture>,
    /// Requests without an answer, even for images nobody waits for now.
    busy: usize,
    /// The last file someone wanted to open didn't have an address.
    unopened: Option<String>,
    /// Bumped each time a decoded image lands, so memos know when a file changed.
    next_rev: u64,
}

enum Picture {
    Waiting,
    Loading,
    Ready(u64, Image),
    Failed,
}

impl Pictures {
    pub fn forget(&mut self) {
        self.all.clear();
        self.unopened = None;
    }

    pub fn image(&self, id: &str) -> Option<&Image> {
        match self.all.get(id) {
            Some(Picture::Ready(_, image)) => Some(image),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "tooling"))]
    pub fn put(&mut self, id: String, image: Image) {
        self.next_rev += 1;
        self.all.insert(id, Picture::Ready(self.next_rev, image));
    }

    /// What a message row needs to know about a file's picture state for memoization.
    pub fn version(&self, id: &str) -> (u8, u64, bool) {
        let state = match self.all.get(id) {
            Some(Picture::Ready(rev, _)) => (2, *rev),
            Some(Picture::Failed) => (1, 0),
            _ => (0, 0),
        };
        (state.0, state.1, self.unopened.as_deref() == Some(id))
    }

    /// Lets the others go when there are too many.
    fn trim(&mut self, near: &[String]) {
        let bytes = self.all.values().map(|picture| match picture {
            Picture::Ready(_, image) => image.decoded_bytes(),
            _ => 0,
        });
        let full = bytes.sum::<usize>() > MAX_BYTES || self.all.len() > MAX_COUNT;
        self.all.retain(|id, picture| {
            let kept = !full && matches!(picture, Picture::Ready(..) | Picture::Failed);
            kept || near.iter().any(|near_id| near_id == id)
        });
    }
}

impl State {
    /// Asks for the images of the messages in these rows, and of some around them.
    pub fn show_pictures(&mut self) {
        let Some(chat) = &self.chat else {
            return;
        };
        let messages = chat.page().map_or(&[][..], |page| &page.messages);
        let window = &messages[around(&chat.rows, messages.len())];
        let mut wants: Vec<(String, String, u32)> = Vec::new();
        for m in window.iter().filter(|message| message::is_normal(message)) {
            for file in &m.files {
                if is_picture(file) && (!file.covered || is_revealed(self, m)) {
                    let width = (size(file)[0] * SHARPNESS).min(file.width as f32).ceil() as u32;
                    wants.push((file.id.clone(), file.url.clone(), width));
                }
            }
            for embed in &m.embeds {
                if let Some(media) = &embed.image
                    && !media.url.is_empty()
                {
                    let [w, _] = crate::embeds::fit_media(media, 400.0, 260.0);
                    let width = if media.width > 0 {
                        (w * SHARPNESS).min(media.width as f32).ceil() as u32
                    } else {
                        (w * SHARPNESS).ceil() as u32
                    };
                    wants.push((
                        crate::embeds::media_key(&media.url),
                        media.url.clone(),
                        width,
                    ));
                }
                if let Some(thumb) = &embed.thumbnail
                    && !thumb.url.is_empty()
                {
                    wants.push((
                        crate::embeds::media_key(&thumb.url),
                        thumb.url.clone(),
                        (72.0 * SHARPNESS) as u32,
                    ));
                }
            }
        }
        let near_ids: Vec<String> = wants.iter().map(|(id, _, _)| id.clone()).collect();
        self.pictures.trim(&near_ids);
        let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session)
        else {
            return;
        };
        for (id, url, width) in wants {
            let picture = self
                .pictures
                .all
                .entry(id.clone())
                .or_insert(Picture::Waiting);
            if matches!(picture, Picture::Waiting) && self.pictures.busy < LINES {
                *picture = Picture::Loading;
                self.pictures.busy += 1;
                service.picture(account.token.clone(), id, url, width);
            }
        }
    }

    pub fn on_file(&mut self, news: FileNews, tx: &mut Tx) {
        match news {
            FileNews::Moved => {}
            FileNews::Picture { id, image } => {
                self.pictures.busy = self.pictures.busy.saturating_sub(1);
                if let Some(picture) = self.pictures.all.get_mut(&id) {
                    *picture = match image {
                        Some(image) => {
                            self.pictures.next_rev += 1;
                            Picture::Ready(self.pictures.next_rev, image)
                        }
                        None => Picture::Failed,
                    };
                }
                self.show_pictures();
            }
            FileNews::Asset { asset, image } => self.on_asset(asset, image),
            FileNews::Read {
                channel,
                files,
                refused,
            } => self.on_files_read(&channel, files, refused),
            FileNews::Address { id, address } => {
                if !matches!(self.session, Session::SignedIn { .. }) {
                    return;
                }
                match address {
                    Some(address) => _ = tx.open_url_redacted(&address),
                    None => self.pictures.unopened = Some(id),
                }
            }
            FileNews::Reactors {
                channel,
                message,
                emoji,
                after,
                people,
            } => self.on_reactors(&channel, &message, &emoji, after.as_deref(), people),
        }
    }

    fn load_again(&mut self, id: &str) {
        self.pictures.all.remove(id);
        self.show_pictures();
    }

    fn open_file(&mut self, id: &str, url: &str) {
        self.pictures.unopened = None;
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.address(account.token.clone(), id.to_owned(), url.to_owned());
        }
    }
}

/// The messages in these rows of the list, whose first row isn't a message.
fn around(rows: &Range<usize>, count: usize) -> Range<usize> {
    let end = (rows.end + AROUND).min(count);
    rows.start.saturating_sub(1 + AROUND).min(end)..end
}

fn is_picture(file: &File) -> bool {
    file.kind.starts_with("image/") && file.width > 0 && file.height > 0 && !file.url.is_empty()
}

/// How big the image shows, in points. It never grows.
fn size(file: &File) -> [f32; 2] {
    let (w, h) = (file.width as f32, file.height as f32);
    let scale = (WIDEST / w).min(TALLEST / h).min(1.0);
    [(w * scale).max(1.0), (h * scale).max(1.0)]
}

pub fn view(s: &State, message: &Message, file: &File, k: &Kit) -> El {
    let shown = if file.covered && !is_revealed(s, message) {
        covered(message, file, k)
    } else if !is_picture(file) {
        other(file, k)
    } else {
        picture(s, file, k)
    };
    let out = col().w_full().gap(4.0).child(shown);
    if s.pictures.unopened.as_deref() == Some(&file.id) {
        return out.child(
            text("Não deu para abrir o arquivo.")
                .key("unopened")
                .role("alert")
                .font(k.ty.small)
                .color(k.c.danger.fg)
                .wrap(),
        );
    }
    out
}

/// Keeps the place of the image, so nothing moves when it comes.
fn frame(file: &File, k: &Kit) -> El {
    let [w, h] = size(file);
    col()
        .key(format!("file-{}", file.id))
        .w(w)
        .max_w_full()
        .aspect_ratio(w / h)
        .center()
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
}

fn picture(s: &State, file: &File, k: &Kit) -> El {
    let frame = frame(file, k);
    match s.pictures.all.get(&file.id) {
        Some(Picture::Ready(_, image)) => {
            let (id, url) = (file.id.clone(), file.url.clone());
            frame
                .role("button")
                .label(format!("Abrir a imagem {}", file.name))
                .focusable(true)
                .focus_ring(2.0, 2.0, k.c.border_focus)
                .child(
                    el().w_full()
                        .h_full()
                        .radius(k.radius.md)
                        .pixels_fit(image.pixels(), SurfaceFit::Fit),
                )
                .on_press(move |s: &mut State, _: &mut Tx| s.open_file(&id, &url))
        }
        Some(Picture::Failed) => {
            // A small image has no room for words.
            let id = file.id.clone();
            let again = Button::new("Tentar de novo")
                .on_press(move |s: &mut State, _: &mut Tx| s.load_again(&id))
                .build(k)
                .key("load-again");
            col()
                .key(format!("file-{}", file.id))
                .w_full()
                .gap(4.0)
                .child(name(&format!("Não deu para carregar {}", file.name), k))
                .child(row().gap(8.0).child(again).child(open(file, k)))
        }
        _ => frame
            .role("img")
            .label(format!("Carregando a imagem {}", file.name)),
    }
}

fn covered(message: &Message, file: &File, k: &Kit) -> El {
    let id = message.id.clone();
    let what = if is_picture(file) {
        "Mostrar imagem com spoiler"
    } else {
        "Mostrar arquivo com spoiler"
    };
    let show = Button::new(what)
        .on_press(move |s: &mut State, _: &mut Tx| s.reveal(&id))
        .build(k)
        .key(format!("file-{}", file.id));
    row().w_full().child(show)
}

fn other(file: &File, k: &Kit) -> El {
    let about = if file.url.is_empty() {
        "expirou".to_owned()
    } else {
        bytes(file.size)
    };
    let mut line = row()
        .key(format!("file-{}", file.id))
        .w_full()
        .max_w(WIDEST)
        .gap(12.0)
        .items_center()
        .padding(10.0)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(1.0, k.c.border_muted)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(name(&file.name, k).color(k.c.text_base))
                .child(text(about).font(k.ty.small).color(k.c.text_muted)),
        );
    if !file.url.is_empty() {
        line = line.child(open(file, k));
    }
    line
}

fn open(file: &File, k: &Kit) -> El {
    let (id, url) = (file.id.clone(), file.url.clone());
    Button::new("Abrir")
        .variant(ButtonVariant::Ghost)
        .on_press(move |s: &mut State, _: &mut Tx| s.open_file(&id, &url))
        .build(k)
        .label(format!("Abrir {}", file.name))
        .key("open")
}

fn name(words: &str, k: &Kit) -> El {
    text(words.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .min_w(0.0)
        .truncate()
}

/// How much that is, in words.
pub fn bytes(count: u64) -> String {
    let count = count as f64;
    let (number, unit) = match count {
        ..1024.0 => return format!("{count} B"),
        ..1_048_576.0 => (count / 1024.0, "KB"),
        ..1_073_741_824.0 => (count / 1_048_576.0, "MB"),
        _ => (count / 1_073_741_824.0, "GB"),
    };
    format!("{number:.1} {unit}").replace('.', ",")
}

/// A message with every kind of file, for scenes.
pub fn sample(s: &mut State) -> Message {
    let file = |id: &str, name: &str, kind: &str, [width, height]: [u64; 2]| File {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        size: 184_320,
        url: "https://media.example.com/file".into(),
        width,
        height,
        covered: false,
    };
    let covered = File {
        covered: true,
        ..file("covered", "surpresa.png", "image/png", [800, 600])
    };
    let expired = File {
        url: String::new(),
        ..file("expired", "antigo.zip", "application/zip", [0, 0])
    };
    let mut message = crate::chat::sample("20", "Olha só");
    message.files = vec![
        file("ready", "praia.png", "image/png", [1600, 1000]),
        file("loading", "banner.png", "image/png", [1600, 200]),
        file("failed", "foto do evento.png", "image/png", [800, 600]),
        covered,
        file(
            "text",
            "notas da reunião de planejamento do mês que vem.txt",
            "text/plain",
            [0, 0],
        ),
        expired,
    ];
    let [w, h] = [320u32, 200];
    let pixels = (0..w * h).flat_map(|i| {
        let (x, y) = (i % w, i / w);
        [(x * 255 / w) as u8, (y * 255 / h) as u8, 150, 255]
    });
    let cache = rune::image::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = cache.rgba(w, h, pixels.collect::<Vec<u8>>());
    let all = &mut s.pictures.all;
    all.insert("ready".into(), Picture::Ready(1, image));
    all.insert("failed".into(), Picture::Failed);
    message
}

#[cfg(test)]
mod tests;

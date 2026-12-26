use crate::{app::State, chat, message, session::Session};
use fluxer_red_net::{SearchHit, SearchOutcome, SearchPage, SearchQuery, SearchScope};
use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, TextArea};

#[derive(Default)]
pub struct Search {
    pub open: bool,
    input: TextEdit,
    pub request: u64,
    status: Option<Result<SearchOutcome, &'static str>>,
}

impl Search {
    pub fn close(&mut self) -> bool {
        let open = self.open;
        *self = Self {
            request: self.request + 1,
            ..Default::default()
        };
        open
    }
    pub fn receive(&mut self, request: u64, result: Option<SearchOutcome>) {
        if self.open && self.request == request {
            self.status = Some(result.ok_or("Não foi possível buscar. Tente de novo."));
        }
    }
}

impl State {
    fn search_page(&mut self, page: u32) {
        let Some(chat) = &self.chat else { return };
        let input = self.search.input.text.trim();
        self.search.request += 1;
        if input.is_empty() {
            self.search.status = None;
            return;
        }
        let mut query = SearchQuery::new(input, SearchScope::Channel(chat.channel.clone()));
        query.page = page;
        query.hits_per_page = 4;
        self.search.status = Some(Err("Buscando…"));
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.search(
                self.search.request,
                account.token.clone(),
                account.user.id.clone(),
                query,
            );
        }
    }
}

pub fn button(k: &Kit) -> El {
    Button::new("Buscar")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut State, _: &mut Tx| s.search.open = true)
        .build(k)
        .key("search-button")
}

fn page_button(k: &Kit, label: &'static str, page: u32) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .on_press(move |s: &mut State, _: &mut Tx| s.search_page(page))
        .build(k)
}

pub fn result_row(k: &Kit, hit: &SearchHit, jump: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let m = &hit.message;
    let preview = if m.source.contains("||") {
        "[spoiler]"
    } else if m.source.is_empty() {
        "[anexo]"
    } else {
        &m.source
    };
    row()
        .w_full()
        .items_center()
        .padding(10.)
        .gap(8.)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(4.)
                .child(
                    text(format!(
                        "{} · {}",
                        message::display_name(&m.author),
                        m.time.get(..10).unwrap_or_default()
                    ))
                    .font(k.ty.body_medium)
                    .color(k.c.text_base)
                    .truncate(),
                )
                .child(
                    text(preview.to_owned())
                        .font(k.ty.ui)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        )
        .child(
            Button::new("Ir")
                .variant(ButtonVariant::Ghost)
                .on_press(jump)
                .build(k)
                .key(format!("search-jump-{}", m.id)),
        )
}

pub fn overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    if !s.search.open {
        return;
    }
    let field = TextArea::new(&s.search.input)
        .label("Buscar neste canal")
        .placeholder("Digite uma palavra ou frase")
        .width(None)
        .auto_grow(1, 1)
        .on_edit(|s: &mut State| &mut s.search.input)
        .on_change(|s: &mut State, _| {
            s.search.request += 1;
            s.search.status = None;
        })
        .on_submit(|s: &mut State, _| s.search_page(1))
        .build(k)
        .grow(1.)
        .min_w(0.);
    let mut body = col().w_full().padding(14.).gap(8.).child(
        row()
            .w_full()
            .gap(8.)
            .items_center()
            .child(field)
            .child(page_button(k, "Buscar", 1)),
    );
    let note = match &s.search.status {
        None => "",
        Some(Err(note)) => note,
        Some(Ok(SearchOutcome::Indexing)) => "Canal em indexação. Tente de novo em instantes.",
        Some(Ok(SearchOutcome::Ready(page))) if page.hits.is_empty() => "Nenhum resultado.",
        Some(Ok(SearchOutcome::Ready(page))) => {
            for hit in &page.hits {
                let id = hit.message.id.clone();
                body = body.child(result_row(k, hit, move |s, tx| {
                    s.search.close();
                    if s.people_cover() {
                        s.toggle_people(true, tx);
                    }
                    s.jump_to_message(&id, tx)
                }));
            }
            let mut nav = row().w_full().items_center().child(
                text(format!(
                    "{} resultado(s) · Página {}",
                    page.total, page.page
                ))
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .grow(1.),
            );
            if page.page > 1 {
                nav = nav.child(page_button(k, "Anterior", page.page - 1));
            }
            if page.page < 400 && u64::from(page.page) * u64::from(page.hits_per_page) < page.total
            {
                nav = nav.child(page_button(k, "Próxima", page.page + 1));
            }
            body = body.child(nav);
            ""
        }
    };
    if !note.is_empty() {
        body = body.child(text(note.to_owned()).font(k.ty.ui).color(k.c.text_muted));
    }
    Dialog::new("search", "Buscar neste canal")
        .width(540.)
        .fit()
        .open(true)
        .on_close(|s: &mut State| {
            s.search.close();
        })
        .child(body)
        .build(k, layer);
}

pub fn sample_results() -> SearchOutcome {
    let hits = [
        ("15", "A prévia do projeto já está disponível."),
        ("12", "Vamos revisar o projeto amanhã?"),
    ]
    .into_iter()
    .map(|(id, words)| SearchHit {
        channel_id: "102".into(),
        message: chat::sample(id, words),
    })
    .collect();
    SearchOutcome::Ready(SearchPage {
        hits,
        total: 2,
        page: 1,
        hits_per_page: 4,
    })
}

pub fn sample_scene(s: &mut State) {
    let results = sample_results();
    if let SearchOutcome::Ready(page) = &results {
        s.chat = Some(crate::app::sample_chat(
            page.hits
                .iter()
                .rev()
                .map(|hit| hit.message.clone())
                .collect(),
        ));
    }
    s.search.open = true;
    s.search.input = TextEdit::new("projeto");
    s.search.receive(s.search.request, Some(results));
}

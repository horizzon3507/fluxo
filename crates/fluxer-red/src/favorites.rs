use crate::{app::State, chat, search, session::Session};
use fluxer_red_net::{SavedPage, SearchHit};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

#[derive(Default)]
pub struct Favorites {
    pub open: bool,
    request: u64,
    page: Option<SavedPage>,
    loading: bool,
    error: Option<&'static str>,
}

impl Favorites {
    pub fn close(&mut self) -> bool {
        let open = self.open;
        *self = Self {
            request: self.request + 1,
            ..Default::default()
        };
        open
    }
    pub fn receive(&mut self, request: u64, page: Option<SavedPage>) {
        if self.open && self.request == request {
            self.loading = false;
            if page.is_none() {
                self.error = Some("Não foi possível atualizar os favoritos.");
            }
            self.page = page;
        }
    }
}

impl State {
    pub fn load_favorites(
        &mut self,
        before: Option<String>,
        change: Option<(String, String, bool)>,
    ) {
        self.favorites.close();
        self.favorites.open = true;
        self.favorites.loading = true;
        if let (Some(service), Session::SignedIn { account, .. }) = (&self.service, &self.session) {
            service.favorites(
                self.favorites.request,
                account.token.clone(),
                account.user.id.clone(),
                before,
                change,
            );
        }
    }
    fn visit_favorite(&mut self, channel: &str, id: &str, tx: &mut Tx) {
        if self
            .directory()
            .and_then(|d| chat::find_channel(d, channel))
            .is_none()
        {
            self.favorites.error = Some("O canal não está disponível.");
            return;
        }
        self.favorites.close();
        self.go_to_channel(channel, tx);
        self.reveal_chat_for_jump(tx);
        self.jump_to_message(id, tx);
    }
}

pub fn button(k: &Kit) -> El {
    Button::new("Favoritos")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut State| s.load_favorites(None, None))
        .build(k)
        .key("favorites-button")
}

pub fn overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let f = &s.favorites;
    if !f.open {
        return;
    }
    let mut body = col().w_full().padding(12.).gap(8.);
    let status = |note: &str| text(note.to_owned()).font(k.ty.ui).color(k.c.text_muted);
    if f.loading {
        body = body.child(status("Carregando…"));
    }
    if let Some(error) = f.error {
        body = body.child(status(error)).child(
            Button::new("Recarregar")
                .on_press(|s: &mut State| s.load_favorites(None, None))
                .build(k),
        );
    }
    if let Some(page) = &f.page {
        let mut list = col()
            .w_full()
            .max_h(290.)
            .scroll(ScrollSpec::default())
            .gap(8.);
        if page.hits.is_empty() && page.unavailable.is_empty() {
            list = list.child(status("Nenhuma mensagem disponível nesta página."));
        }
        let available = page.hits.iter().map(|hit| {
            let channel = hit.channel_id.clone();
            let id = hit.message.id.clone();
            let item = search::result_row(k, hit, move |s, tx| s.visit_favorite(&channel, &id, tx));
            (&hit.message.id, item)
        });
        let unavailable = page
            .unavailable
            .iter()
            .map(|id| (id, status(&format!("Mensagem indisponível · {id}"))));
        for (id, item) in available.chain(unavailable) {
            let remove = (String::new(), id.clone(), false);
            let remove_button = Button::new("Remover")
                .variant(ButtonVariant::Ghost)
                .on_press(move |s: &mut State| s.load_favorites(None, Some(remove.clone())))
                .build(k)
                .key(format!("remove-{id}"));
            list = list.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(4.)
                    .child(item.grow(1.).min_w(0.))
                    .child(remove_button),
            );
        }
        body = body.child(list);
        let mut nav = row().w_full().justify_end().gap(6.).child(
            Button::new("Início")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut State| s.load_favorites(None, None))
                .build(k),
        );
        if let Some(cursor) = page.before.clone() {
            nav = nav.child(
                Button::new("Mais antigas")
                    .on_press(move |s: &mut State| s.load_favorites(Some(cursor.clone()), None))
                    .build(k),
            );
        }
        body = body.child(nav);
    }
    Dialog::new("favorites", "Favoritos")
        .width(580.)
        .fit()
        .open(true)
        .on_close(|s: &mut State| {
            s.favorites.close();
        })
        .child(body)
        .build(k, layer);
}

pub fn sample_scene(s: &mut State) {
    s.favorites.open = true;
    s.favorites.page = Some(SavedPage {
        hits: vec![
            SearchHit {
                channel_id: "106".into(),
                message: chat::sample("903", "Já conferiram a nova versão do projeto?"),
            },
            SearchHit {
                channel_id: "102".into(),
                message: chat::samples()[0].clone(),
            },
        ],
        unavailable: vec![],
        before: None,
    });
}

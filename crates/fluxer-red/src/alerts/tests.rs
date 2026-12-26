use fluxer_red_net::{Page, RoomNews};
use rune::{Env, Runtime};

use super::*;
use crate::{
    app::spec,
    chat,
    session::{Answer, Event},
};

fn channel(id: &str, last: &str, seen: &str) -> Channel {
    Channel {
        id: id.into(),
        kind: 1,
        name: "Bia".into(),
        parent: String::new(),
        url: String::new(),
        people: Vec::new(),
        last: last.into(),
        seen: seen.into(),
        unread: compare(last, seen).is_gt(),
        mentions: 0,
        can_write: true,
        can_delete: false,
        can_pin: false,
    }
}

fn page(ids: &[&str]) -> RoomNews {
    RoomNews::Page(Page {
        messages: ids.iter().map(|id| chat::sample(id, "Oi")).collect(),
        more: false,
    })
}

/// Signed in with a direct message on the screen.
fn reading(last: &str, seen: &str) -> Runtime<State> {
    let mut state = State::new();
    let set = spec().scenes.iter().find(|(name, _)| *name == "chat");
    set.unwrap().1(&mut state);
    let mut rt = Runtime::new(state, spec().view, (1080.0, 720.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let (last, seen) = (last.to_owned(), seen.to_owned());
    rt.update(move |s, tx| {
        live(s, vec![channel("200", &last, &seen)]);
        s.go_to_channel("200", tx);
        s.set_focused(true);
    });
    rt
}

fn live(s: &mut State, direct: Vec<Channel>) {
    if let Session::SignedIn { link, .. } = &mut s.session {
        *link = Link::Live(fluxer_red_net::Directory {
            communities: Vec::new(),
            direct,
            relationships: Vec::new(),
        });
    }
}

fn tell(rt: &mut Runtime<State>, news: RoomNews) {
    rt.update(move |s, tx| {
        let attempt = s.chat.as_ref().unwrap().attempt;
        s.on_room(attempt, news, tx);
    });
}

fn marked(rt: &Runtime<State>) -> Option<&str> {
    rt.state.alerts.marked.get("200").map(String::as_str)
}

#[test]
fn what_is_on_the_screen_is_read() {
    let mut rt = reading("99", "98");
    assert_eq!(marked(&rt), None);
    tell(&mut rt, page(&["98", "99"]));
    assert_eq!(marked(&rt), Some("99"));
    // The message can come before the channel knows of it.
    tell(&mut rt, page(&["98", "99", "100"]));
    assert_eq!(marked(&rt), Some("100"));
}

#[test]
fn a_deleted_message_does_not_keep_the_channel_unread() {
    let mut rt = reading("99", "98");
    tell(&mut rt, page(&["98"]));
    assert_eq!(marked(&rt), Some("99"));
}

#[test]
fn nothing_is_told_when_nothing_is_new() {
    let mut rt = reading("99", "99");
    tell(&mut rt, page(&["99"]));
    rt.update(|s, _| {
        s.alerts.reopen("200");
        assert_eq!(s.take_read(), None);
    });
}

#[test]
fn a_message_the_page_does_not_have_yet_is_not_read() {
    let mut rt = reading("98", "97");
    rt.update(|s, _| live(s, vec![channel("200", "99", "97")]));
    tell(&mut rt, page(&["98"]));
    assert_eq!(marked(&rt), None);
    tell(&mut rt, page(&["98", "99"]));
    assert_eq!(marked(&rt), Some("99"));
}

#[test]
fn a_message_deleted_out_of_sight_does_not_keep_the_channel_unread() {
    let mut rt = reading("98", "98");
    tell(&mut rt, page(&["98"]));
    rt.update(|s, _| {
        s.set_focused(false);
        live(s, vec![channel("200", "99", "98")]);
    });
    tell(&mut rt, page(&["98", "99"]));
    tell(&mut rt, page(&["98"]));
    assert_eq!(marked(&rt), Some("98"));
    rt.update(|s, _| s.set_focused(true));
    assert_eq!(marked(&rt), Some("99"));
}

#[test]
fn a_channel_made_unread_elsewhere_is_read_again_when_it_reopens() {
    let mut rt = reading("99", "98");
    tell(&mut rt, page(&["98", "99"]));
    rt.update(|s, tx| {
        let places = || vec![channel("200", "99", "98"), channel("201", "", "")];
        live(s, places());
        assert_eq!(s.take_read(), None);
        s.go_to_channel("201", tx);
        s.go_to_channel("200", tx);
    });
    assert_eq!(marked(&rt), None);
    tell(&mut rt, page(&["98", "99"]));
    assert_eq!(marked(&rt), Some("99"));
}

#[test]
fn a_message_out_of_sight_stays_unread() {
    let mut rt = reading("99", "98");
    rt.update(|s, _| s.set_focused(false));
    tell(&mut rt, page(&["99"]));
    assert_eq!(marked(&rt), None);
    assert!(rt.state.unread(&rt.state.directory().unwrap().direct).0);

    rt.update(|s, _| {
        s.chat.as_mut().unwrap().at_end = false;
        s.set_focused(true);
    });
    assert_eq!(marked(&rt), None);
    rt.update(|s, _| {
        s.chat.as_mut().unwrap().at_end = true;
        s.mark_read();
    });
    assert_eq!(marked(&rt), Some("99"));
    assert!(!rt.state.unread(&rt.state.directory().unwrap().direct).0);
}

#[test]
fn after_a_drop_the_page_has_to_come_again() {
    let mut rt = reading("98", "98");
    tell(&mut rt, page(&["98"]));
    rt.update(|s, tx| {
        let Session::SignedIn { attempt, .. } = &s.session else {
            panic!("signed in");
        };
        let attempt = *attempt;
        s.on(Event::Answer(attempt, Answer::Down), tx);
        live(s, vec![channel("200", "99", "98")]);
        s.note_covered();
        s.mark_read();
    });
    assert_eq!(marked(&rt), Some("98"));
    tell(&mut rt, page(&["98", "99"]));
    assert_eq!(marked(&rt), Some("99"));
}

#[test]
fn a_notice_says_who_and_where() {
    let mut s = State::new();
    let set = spec().scenes.iter().find(|(name, _)| *name == "community");
    set.unwrap().1(&mut s);
    let words = |channel: &str, text: &str| {
        s.notice_words(&Notice {
            id: "1".into(),
            channel: channel.into(),
            author: "Bia".into(),
            text: text.into(),
        })
    };
    let (title, text) = words("102", "Oi").unwrap();
    assert_eq!(title, "Bia em # geral, Fluxer em Português");
    assert_eq!(text, "Oi");
    assert_eq!(
        words("200", " ").unwrap(),
        ("Bia".into(), "Nova mensagem".into())
    );
    assert_eq!(words("201", "Oi").unwrap().0, "Bia em caio, Davi");
    let long = words("200", &"é".repeat(300)).unwrap().1;
    assert_eq!(long.chars().count(), TEXT_LIMIT + 1);
    assert_eq!(words("999", "Oi"), None);
}

#[test]
fn numbers_of_mentions_stay_short() {
    assert_eq!((count(99), count(100)), ("99".into(), "99+".into()));
}

#[test]
fn the_preferences_hide_the_text_or_the_whole_notice() {
    let mut s = State::new();
    let set = spec().scenes.iter().find(|(name, _)| *name == "community");
    set.unwrap().1(&mut s);
    let words = |s: &State| {
        s.notice_words(&Notice {
            id: "1".into(),
            channel: "102".into(),
            author: "Bia".into(),
            text: "segredo".into(),
        })
    };
    assert_eq!(words(&s).unwrap().1, "segredo");
    s.prefs.change(|p| p.preview = false);
    let (title, text) = words(&s).unwrap();
    assert!(
        title.contains("Bia") && text == "Nova mensagem",
        "{title}: {text}"
    );
    s.prefs.change(|p| p.notify = false);
    assert_eq!(words(&s), None);
}

#[test]
fn what_comes_behind_the_settings_is_not_read_until_they_close() {
    let mut rt = reading("98", "98");
    tell(&mut rt, page(&["98"]));
    rt.update(|s, _| {
        s.open_settings();
        live(s, vec![channel("200", "99", "98")]);
    });
    tell(&mut rt, page(&["98", "99"]));
    assert_ne!(marked(&rt), Some("99"));
    rt.update(|s, _| s.close_settings());
    assert_eq!(marked(&rt), Some("99"));
}

#[test]
fn a_clicked_notice_closes_the_settings() {
    let mut rt = reading("98", "98");
    rt.update(|s, tx| {
        s.open_settings();
        s.open_notice("200", tx);
    });
    assert_eq!(rt.state.settings.open, None);
}

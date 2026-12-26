use fluxer_red_net::{Change, NetError, Notice, Own};
use rune::{Env, Key, Runtime};

use super::*;
use crate::{app::spec, session::Session};

fn scene(name: &str, size: (f32, f32)) -> Runtime<State> {
    let mut state = State::new();
    let scenes = spec().scenes;
    scenes.iter().find(|(n, _)| *n == name).unwrap().1(&mut state);
    let mut rt = Runtime::new(state, spec().view, size, Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is drawn"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn every_choice_applies_from_the_window() {
    let mut rt = scene("chat", (1080.0, 720.0));
    press(&mut rt, BUTTON);
    assert_eq!(rt.state.settings.open, Some(Tab::Look));
    press(&mut rt, "theme-1");
    press(&mut rt, "font-2");
    press(&mut rt, "density-1");
    let prefs = rt.state.prefs.now;
    assert_eq!(prefs.theme, Theme::Light);
    assert_eq!(prefs.font, FontSize::Large);
    assert_eq!(prefs.density, Density::Compact);
    press(&mut rt, "settings-tabs-1");
    press(&mut rt, "preview");
    press(&mut rt, "notify");
    assert!(!rt.state.prefs.now.preview && !rt.state.prefs.now.notify);
    assert!(rt.find("preview").is_none());
    rt.key(KeyEvent::from(Key::Escape));
    settle(&mut rt);
    assert_eq!(rt.state.settings.open, None);
}

#[test]
fn a_new_look_draws_the_messages_already_on_the_screen_again() {
    let mut rt = scene("chat", (1080.0, 720.0));
    let height = |rt: &Runtime<State>| rt.presented("2").unwrap().0[3];
    let before = height(&rt);
    rt.update(|s, tx| s.change_prefs(|p| p.density = Density::Compact, tx));
    settle(&mut rt);
    let compact = height(&rt);
    assert!(compact < before, "{compact} {before}");
    rt.update(|s, tx| s.change_prefs(|p| p.font = FontSize::Huge, tx));
    settle(&mut rt);
    assert!(height(&rt) > compact);
}

#[test]
fn the_window_fits_the_smallest_app() {
    for name in [
        "settings",
        "settings-notices",
        "settings-profile",
        "settings-community",
    ] {
        let rt = scene(name, (360.0, 480.0));
        let ([x, y, w, h], _) = rt.presented("settings-panel").unwrap();
        assert!(
            x >= 0.0 && y >= 0.0 && x + w <= 360.0 && y + h <= 480.0,
            "{name}: {x} {y} {w} {h}"
        );
    }
}

fn write(rt: &mut Runtime<State>, words: &str) {
    rt.paste(words);
    settle(rt);
}

fn save(rt: &mut Runtime<State>) -> Vec<Change> {
    press(rt, "save");
    rt.state.settings.form.sent().to_vec()
}

fn answer(rt: &mut Runtime<State>, change: &Change, result: Result<(), NetError>) {
    rt.update(|s, _| s.on_changed(change, result));
    settle(rt);
}

#[test]
fn a_status_shows_at_once_and_goes_back_if_refused() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    assert_eq!(rt.state.status(), Some("dnd"));
    press(&mut rt, "status-1");
    assert_eq!(rt.state.status(), Some("idle"));
    let change = Change::Status("idle".into());
    assert_eq!(rt.state.settings.form.sent(), std::slice::from_ref(&change));
    answer(&mut rt, &change, Err(NetError::Unreachable("x".into())));
    assert_eq!(rt.state.status(), Some("dnd"));
    assert!(rt.find("trouble").is_some());
}

#[test]
fn saving_sends_only_what_changed_and_keeps_the_rest_of_it() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    assert_eq!(save(&mut rt), []);
    press(&mut rt, "pronouns");
    rt.key(KeyEvent::from(Key::End));
    write(&mut rt, "/elas");
    settle(&mut rt);
    let sent = save(&mut rt);
    let change = Change::Profile {
        name: "Marina".into(),
        pronouns: "ela/dela/elas".into(),
        bio: "Leio de tudo.\nModero o Fluxer em Português.".into(),
    };
    assert_eq!(sent, std::slice::from_ref(&change));
    // Nothing goes twice.
    assert_eq!(save(&mut rt), std::slice::from_ref(&change));
    answer(&mut rt, &change, Ok(()));
    rt.update(|s, _| {
        let own = Own {
            pronouns: "ela/dela/elas".into(),
            name: "Marina S.".into(),
            ..profile::sample()
        };
        s.on_own(own);
    });
    settle(&mut rt);
    assert_eq!(save(&mut rt), []);
    let Session::SignedIn { account, .. } = &rt.state.session else {
        panic!("signed in");
    };
    assert_eq!(account.user.display_name(), "Marina S.");
}

#[test]
fn a_change_from_another_client_does_not_lose_what_is_being_written() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    press(&mut rt, "pronouns");
    rt.key(KeyEvent::from(Key::End));
    write(&mut rt, "!");
    rt.update(|s, _| {
        let mut own = profile::sample();
        own.pronouns = "elu".into();
        own.name = "Outra".into();
        s.on_own(own);
    });
    settle(&mut rt);
    let sent = save(&mut rt);
    assert!(
        matches!(&sent[..], [Change::Profile { name, pronouns, .. }]
            if name == "Outra" && pronouns == "ela/dela!"),
        "{sent:?}"
    );
}

#[test]
fn a_nickname_is_for_the_chosen_community() {
    let mut rt = scene("settings-community", (1080.0, 720.0));
    press(&mut rt, "nick");
    rt.key(KeyEvent::from(Key::End));
    write(&mut rt, "zinha");
    settle(&mut rt);
    let nick = |community: &str, nick: &str| Change::Nick {
        community: community.into(),
        nick: nick.into(),
    };
    assert_eq!(save(&mut rt), [nick("10", "Marizinha")]);
    rt.update(|s, _| s.choose_place("11"));
    settle(&mut rt);
    assert!(rt.find("nick").is_none(), "this one doesn't allow it");
}

#[test]
fn do_not_disturb_holds_notices() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    let notice = Notice {
        id: "1".into(),
        channel: "102".into(),
        author: "Bia".into(),
        text: "Oi".into(),
    };
    assert_eq!(rt.state.notice_words(&notice), None);
    rt.update(|s, _| {
        let mut own = profile::sample();
        own.status = "online".into();
        s.on_own(own);
    });
    assert!(rt.state.notice_words(&notice).is_some());
}

#[test]
fn a_saved_name_takes_in_what_comes_next() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    press(&mut rt, "display-name");
    rt.key(KeyEvent::from(Key::End));
    write(&mut rt, " S. ");
    settle(&mut rt);
    let sent = save(&mut rt);
    assert!(matches!(&sent[..], [Change::Profile { name, .. }] if name == "Marina S."));
    answer(&mut rt, &sent[0], Ok(()));
    for name in ["Marina S.", "Nina"] {
        rt.update(|s, _| {
            s.on_own(Own {
                name: name.into(),
                ..profile::sample()
            });
        });
        settle(&mut rt);
    }
    press(&mut rt, "pronouns");
    rt.key(KeyEvent::from(Key::End));
    write(&mut rt, "/elas");
    settle(&mut rt);
    let sent = save(&mut rt);
    assert!(matches!(&sent[..], [Change::Profile { name, .. }] if name == "Nina"));
}

#[test]
fn the_last_status_chosen_goes_last() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    press(&mut rt, "status-1");
    press(&mut rt, "status-0");
    let first = Change::Status("idle".into());
    assert_eq!(rt.state.settings.form.sent(), std::slice::from_ref(&first));
    rt.update(|s, _| {
        s.on_own(Own {
            status: "idle".into(),
            ..profile::sample()
        });
    });
    assert_eq!(rt.state.status(), Some("online"));
    answer(&mut rt, &first, Ok(()));
    let last = Change::Status("online".into());
    assert_eq!(rt.state.settings.form.sent(), std::slice::from_ref(&last));
    answer(&mut rt, &last, Ok(()));
    assert_eq!(rt.state.status(), Some("online"));
}

#[test]
fn a_status_ends_at_its_time() {
    let mut rt = scene("settings-profile", (1080.0, 720.0));
    for (until, after, now) in [
        ("2090-01-01T00:00:00Z", "idle", "dnd"),
        ("2020-01-01T00:00:00Z", "idle", "idle"),
        ("2020-01-01T00:00:00Z", "", "online"),
    ] {
        rt.update(|s, _| {
            s.on_own(Own {
                status: "dnd".into(),
                status_until: until.into(),
                status_after: after.into(),
                ..profile::sample()
            });
        });
        assert_eq!(rt.state.status(), Some(now));
    }
}

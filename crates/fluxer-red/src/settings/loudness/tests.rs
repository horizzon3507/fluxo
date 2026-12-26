use fluxer_red_net::NetError;
use rune::{Env, Runtime};

use super::*;
use crate::{app::spec, settings::profile};

fn community() -> Runtime<State> {
    let mut state = State::new();
    let scenes = spec().scenes;
    let set = scenes.iter().find(|(n, _)| *n == "settings-community");
    set.unwrap().1(&mut state);
    let mut rt = Runtime::new(state, spec().view, (1080.0, 900.0), Env::new(true, 2.0));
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

fn sent(rt: &Runtime<State>) -> &[Change] {
    rt.state.settings.form.sent()
}

#[test]
fn muting_a_channel_sends_the_others_too() {
    let mut rt = community();
    rt.update(|s, _| {
        s.open_loudness("10", Some("102".into()));
        s.mute("60");
    });
    let [
        Change::Channels {
            community,
            channels,
        },
    ] = sent(&rt)
    else {
        panic!("{:?}", sent(&rt));
    };
    assert_eq!(community, "10");
    assert!(channels["100"].muted, "it was muted before");
    let muted = &channels["102"];
    let end = muted.until.parse::<Timestamp>().unwrap();
    let left = end.duration_since(Timestamp::now()).as_secs();
    assert!(muted.muted && muted.window == 3_600_000);
    assert!((3_540..=3_600).contains(&left), "{left}");
}

#[test]
fn the_next_change_waits_for_the_last_one() {
    let mut rt = community();
    press(&mut rt, "level-2");
    assert!(
        matches!(sent(&rt), [Change::Volume { community, volume }]
            if community == "10" && volume.level == 1 && !volume.muted),
        "{:?}",
        sent(&rt)
    );
    let first = sent(&rt)[0].clone();
    press(&mut rt, "level-3");
    assert_eq!(sent(&rt).len(), 1);
    rt.update(|s, _| {
        s.on_changed(&first, Ok(()));
        let mut own = profile::sample();
        let rules = own.rules.get_mut("10").unwrap();
        (rules.version, rules.volume.level) = (2, 1);
        s.on_own(own);
    });
    press(&mut rt, "level-3");
    assert!(matches!(sent(&rt), [Change::Volume { volume, .. }] if volume.level == 2));
    let second = sent(&rt)[0].clone();
    rt.update(|s, _| s.on_changed(&second, Err(NetError::Unreachable("x".into()))));
    settle(&mut rt);
    assert!(rt.find("trouble").is_some());
    press(&mut rt, "level-1");
    assert_eq!(sent(&rt).len(), 1, "it can be tried again");
}

#[test]
fn a_mute_ends_by_itself() {
    let mut volume = Volume {
        muted: true,
        until: "2020-01-01T00:00:00Z".into(),
        ..Volume::default()
    };
    assert!(!is_muted(&volume));
    volume.until = "2090-01-01T00:00:00Z".into();
    assert!(is_muted(&volume));
    volume.until.clear();
    assert!(is_muted(&volume));
}

#[test]
fn a_channel_opens_its_own_settings() {
    let mut rt = community();
    rt.update(|s, _| s.close_settings());
    settle(&mut rt);
    press(&mut rt, "loudness-open");
    assert_eq!(rt.state.settings.open, Some(Tab::Community));
    assert_eq!(rt.state.settings.form.place.as_deref(), Some("10"));
    assert_eq!(
        rt.state.settings.form.loudness.channel.as_deref(),
        Some("102")
    );
}

#[test]
fn direct_messages_can_be_muted() {
    let mut rt = community();
    rt.update(|s, _| {
        s.open_loudness("", None);
        s.mute(FOREVER);
    });
    settle(&mut rt);
    assert!(rt.find("nick").is_none());
    assert!(matches!(sent(&rt), [Change::Volume { community, volume }]
            if community.is_empty() && volume.muted && volume.until.is_empty()));
}

#[test]
fn a_channel_that_is_gone_gives_way_to_the_community() {
    let mut rt = community();
    rt.update(|s, _| {
        s.open_loudness("10", Some("gone".into()));
        s.mute(FOREVER);
    });
    assert!(matches!(sent(&rt), [Change::Volume { volume, .. }] if volume.muted));
}

#[test]
fn nothing_changes_while_the_connection_is_down() {
    let mut rt = community();
    rt.update(|s, _| {
        let Session::SignedIn { link, .. } = &mut s.session else {
            panic!("signed in");
        };
        let Link::Live(directory) = link.clone() else {
            panic!("live");
        };
        *link = Link::Lost(directory);
    });
    settle(&mut rt);
    press(&mut rt, "level-2");
    rt.update(|s, _| s.mute(FOREVER));
    assert!(sent(&rt).is_empty());
}

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use fluxer_red_mock::Mock;
use fluxer_red_net::{
    Change, CustomStatus, Directory, End, Focus, Instance, News, Own, Pace, Secret, Volume, Watch,
};
use serde_json::json;

const LIMIT: Duration = Duration::from_secs(10);

struct Bench {
    mock: Mock,
    news: Receiver<News>,
    stop: Option<Sender<Focus>>,
    thread: Option<JoinHandle<End>>,
}

impl Bench {
    fn new(mock: Mock, token: String) -> Self {
        let instance = Instance::discover(mock.address()).unwrap();
        let (stop, mut watch) = Watch::new();
        let (send, news) = channel();
        let thread = thread::spawn(move || {
            let pace = Pace(Duration::from_millis(5));
            let mut tell = |news| drop(send.send(news));
            instance
                .follow(&Secret::new(token), pace, &mut watch, &mut tell)
                .unwrap()
        });
        Self {
            mock,
            news,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    fn live() -> Self {
        let mock = Mock::start();
        let token = mock.sign_in();
        let bench = Self::new(mock, token);
        assert_eq!(bench.names().len(), 3);
        bench
    }

    fn next(&self) -> News {
        loop {
            match self.news.recv_timeout(LIMIT).expect("news") {
                News::Up | News::Event(_) | News::Notice(_) | News::Own(_) => {}
                news => return news,
            }
        }
    }

    /// The names in the next news, which has to be good.
    fn names(&self) -> Vec<String> {
        match self.next() {
            News::Live(list) => list.communities.into_iter().map(|c| c.name).collect(),
            other => panic!("{other:?}"),
        }
    }

    fn end(&mut self) -> End {
        self.thread.take().unwrap().join().unwrap()
    }

    fn wait_for(&self, what: impl Fn(&Mock) -> bool) {
        let start = Instant::now();
        while !what(&self.mock) {
            assert!(start.elapsed() < LIMIT, "{:?}", self.mock.seen());
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn it_connects_follows_events_and_says_goodbye() {
    let mut bench = Bench::live();
    let guild = json!({ "id": "20", "properties": { "name": "Nova" } });
    bench.mock.dispatch("GUILD_CREATE", guild);
    assert_eq!(bench.names()[3], "Nova");
    bench.stop = None;
    assert_eq!(bench.end(), End::Stopped);
    bench.wait_for(|m| m.seen().goodbyes == 1);
}

#[test]
fn a_drop_resumes_without_missing_an_event() {
    let bench = Bench::live();
    bench.mock.cut(None);
    bench.mock.dispatch("GUILD_DELETE", json!({ "id": "10" }));
    // The event can still make it through the old connection.
    let mut names: Vec<String> = Vec::new();
    while names.len() != 2 || bench.mock.seen().resumes == 0 {
        if let News::Live(list) = bench.next() {
            names = list.communities.into_iter().map(|c| c.name).collect();
        }
    }
    let seen = bench.mock.seen();
    assert_eq!((seen.identifies, seen.resumes), (1, 1));
}

#[test]
fn a_session_the_server_forgot_starts_over_on_the_same_connection() {
    let bench = Bench::live();
    bench.mock.forget_sessions();
    bench.mock.cut(Some(4000));
    assert_eq!(bench.next(), News::Down);
    assert_eq!(bench.names().len(), 3);
    let seen = bench.mock.seen();
    assert_eq!((seen.connections, seen.identifies, seen.resumes), (2, 2, 1));
}

#[test]
fn a_gateway_that_moved_is_found_again() {
    let mut bench = Bench::live();
    bench.mock.move_gateway();
    assert_eq!(bench.next(), News::Down);
    bench.wait_for(|m| m.seen().resumes == 1);
    assert_eq!(bench.mock.seen().identifies, 1);
}

#[test]
fn a_connection_that_stops_answering_is_replaced() {
    let mock = Mock::start();
    mock.set_heartbeat_interval(Duration::from_millis(50));
    let token = mock.sign_in();
    let bench = Bench::new(mock, token);
    bench.names();
    bench.wait_for(|m| m.seen().heartbeats >= 3);
    assert_eq!(bench.mock.seen().connections, 1);
    bench.mock.ignore_heartbeats(true);
    assert_eq!(bench.next(), News::Down);
    bench.mock.ignore_heartbeats(false);
    bench.wait_for(|m| m.seen().resumes >= 1);
}

#[test]
fn a_heartbeat_the_server_asks_for_comes_at_once() {
    let bench = Bench::live();
    assert_eq!(bench.mock.seen().heartbeats, 0);
    bench.mock.ask_for_heartbeat();
    bench.wait_for(|m| m.seen().heartbeats == 1);
}

#[test]
fn a_bad_token_or_an_old_version_ends_it() {
    let mut bench = Bench::new(Mock::start(), "wrong".into());
    assert_eq!(bench.end(), End::SignedOut);

    let mut bench = Bench::live();
    bench.mock.cut(Some(4012));
    assert_eq!(bench.end(), End::Outdated);
}

#[test]
fn a_ready_that_makes_no_sense_is_not_resumed() {
    let bench = Bench::live();
    bench.mock.dispatch("READY", json!({ "session_id": 5 }));
    assert_eq!(bench.next(), News::Down);
    assert_eq!(bench.names().len(), 3);
    assert_eq!(bench.mock.seen().resumes, 0);
}

#[test]
fn stopping_works_while_the_server_is_away() {
    let mock = Mock::start();
    let token = mock.sign_in();
    let instance = Instance::discover(mock.address()).unwrap();
    drop(mock);
    let (stop, mut watch) = Watch::new();
    let pace = Pace(Duration::from_secs(60));
    let thread =
        thread::spawn(move || instance.follow(&Secret::new(token), pace, &mut watch, &mut |_| {}));
    thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    drop(stop);
    assert_eq!(thread.join().unwrap().unwrap(), End::Stopped);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_large_community_only_sends_everything_while_it_is_open() {
    let bench = Bench::live();
    let open = |id: Option<&str>| {
        let stop = bench.stop.as_ref().unwrap();
        stop.send(Focus {
            community: id.unwrap_or_default().into(),
            ..Focus::default()
        })
        .unwrap();
    };
    // Every message until this one, which always comes because it isn't in a large community.
    let until = |last: &str| {
        bench.mock.say("200", last);
        let mut said = Vec::new();
        loop {
            if let News::Event(frame) = bench.news.recv_timeout(LIMIT).expect("news") {
                let frame: serde_json::Value = serde_json::from_str(&frame).unwrap();
                if frame["t"] != "MESSAGE_CREATE" {
                    continue;
                }
                let text = frame["d"]["content"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                if text == last {
                    return said;
                }
                said.push(text);
            }
        }
    };
    let synced = || assert_eq!(bench.names().len(), 3);

    bench.mock.say("102", "antes");
    assert!(until("a").is_empty());

    open(Some("10"));
    synced();
    bench.mock.say("102", "aberta");
    assert_eq!(until("b"), ["aberta"]);

    // A new session starts with nothing open.
    bench.mock.forget_sessions();
    bench.mock.cut(Some(4000));
    assert_eq!(bench.next(), News::Down);
    synced();
    synced();
    bench.mock.say("102", "de volta");
    assert_eq!(until("c"), ["de volta"]);

    open(Some("11"));
    synced();
    bench.mock.say("102", "depois");
    assert!(until("d").is_empty());

    // A session that resumes keeps what it had open, even if the app closed it meanwhile.
    open(Some("10"));
    synced();
    bench.mock.cut(None);
    assert_eq!(bench.next(), News::Down);
    open(None);
    synced();
    bench.wait_for(|m| !m.has_open("10"));
}

#[test]
fn what_is_unread_follows_messages_and_reading() {
    let mock = Mock::start();
    let token = mock.sign_in();
    let bench = Bench::new(mock, token.clone());
    let geral = |list: &Directory| {
        let mut channels = list.communities[0].channels.iter();
        let channel = channels.find(|c| c.id == "102").unwrap();
        (channel.unread, channel.mentions, channel.last.clone())
    };
    let changed = || match bench.next() {
        News::Live(list) => geral(&list),
        other => panic!("{other:?}"),
    };
    bench.names();
    // The community is large and closed, so only a mention brings the message itself.
    bench.mock.say("102", "Oi");
    assert!(matches!(changed(), (true, 0, _)));
    bench.mock.say("102", "Oi, <@1>");
    let notice = loop {
        if let News::Notice(notice) = bench.news.recv_timeout(LIMIT).expect("news") {
            break notice;
        }
    };
    assert_eq!(
        (notice.channel.as_str(), notice.text.as_str()),
        ("102", "Oi, @Marina")
    );

    let instance = Instance::discover(bench.mock.address()).unwrap();
    instance
        .mark_read(&Secret::new(token), "102", &notice.id)
        .unwrap();
    let (unread, mentions, last) = changed();
    assert_eq!((unread, mentions), (false, 0));
    assert_eq!(bench.mock.read_up_to("102"), Some(last));
}

#[test]
fn the_member_list_comes_while_it_is_open() {
    let bench = Bench::live();
    let look = |list: &str, pages| {
        let focus = Focus {
            community: "10".into(),
            list: list.into(),
            pages,
        };
        bench.stop.as_ref().unwrap().send(focus).unwrap();
    };
    let members = || loop {
        match bench.next() {
            News::Members(members) => return members,
            News::Live(_) => {}
            news => panic!("{news:?}"),
        }
    };
    for i in 0..150 {
        let id = format!("5{i:03}");
        bench
            .mock
            .set_member(&id, &format!("Pessoa {i:03}"), "offline");
    }
    look("102", 1);
    let first = members();
    assert_eq!((first.channel.as_str(), first.rows.len()), ("102", 100));
    assert_eq!((first.total, first.online, first.size), (154, 2, 157));
    assert_eq!(first.rows[0].name, "Equipe");
    assert_eq!(first.rows[1].status, "online");
    look("102", 2);
    assert_eq!(members().rows.len(), 157);
    // Faster than the connection can tell, it closes and opens again.
    for _ in 0..5 {
        look("103", 1);
        look("102", 1);
        while members().channel != "102" {}
    }
    look("102", 2);
    assert_eq!(members().rows.len(), 157);

    bench.mock.set_member("3", "caio", "dnd");
    assert_eq!(members().online, 3);
    look("", 0);
    while bench.mock.has_list("102") {
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn icons_avatars_and_role_colors_arrive_and_assets_download() {
    let mock = Mock::start();
    let token = mock.sign_in();
    let instance = Instance::discover(mock.address()).unwrap();
    let me = instance.me(&Secret::new(token.clone())).unwrap();
    assert_eq!(me.avatar.as_deref(), Some("ava-marina"));

    let icon = fluxer_red_net::Asset::Icon {
        community: "10".into(),
        hash: "ico-fluxer".into(),
    };
    let avatar = fluxer_red_net::Asset::Avatar {
        user: "2".into(),
        hash: "ava-bia".into(),
    };
    let emoji = fluxer_red_net::Asset::Emoji {
        id: "9".into(),
        animated: false,
    };
    assert!(instance.asset(&icon).unwrap().starts_with(b"\x89PNG"));
    assert!(instance.asset(&avatar).unwrap().starts_with(b"\x89PNG"));
    assert!(instance.asset(&emoji).unwrap().starts_with(b"\x89PNG"));

    let bench = Bench::new(mock, token);
    let list = match bench.next() {
        News::Live(list) => list,
        other => panic!("{other:?}"),
    };
    assert_eq!(list.communities[0].icon, "ico-fluxer");
    assert_eq!(list.communities[1].icon, "");
    assert_eq!(list.communities[0].colors.get("1"), Some(&0xE06C75));
    assert_eq!(list.communities[0].colors.get("2"), Some(&0x61AFEF));
    assert_eq!(list.communities[0].emojis.len(), 2);
    assert_eq!(list.communities[0].emojis[0].id, "9");
    assert_eq!(list.communities[0].emojis[0].name, "fluxer");
    let bia_dm = list.direct.iter().find(|c| c.id == "200").unwrap();
    assert_eq!(bia_dm.people[0].avatar, "ava-bia");

    let focus = Focus {
        community: "10".into(),
        list: "102".into(),
        pages: 1,
    };
    bench.stop.as_ref().unwrap().send(focus).unwrap();
    let members = loop {
        if let News::Members(members) = bench.next() {
            break members;
        }
    };
    let marina = members.rows.iter().find(|r| r.id == "1").unwrap();
    let bia = members.rows.iter().find(|r| r.id == "2").unwrap();
    let caio = members.rows.iter().find(|r| r.id == "3").unwrap();
    assert_eq!(
        (marina.avatar.as_str(), marina.color),
        ("ava-marina", 0xE06C75)
    );
    assert_eq!((bia.avatar.as_str(), bia.color), ("ava-bia", 0x61AFEF));
    assert_eq!((caio.avatar.as_str(), caio.color), ("", 0));
}

/// Waits for the account to look like this.
fn own(bench: &Bench, what: impl Fn(&Own) -> bool) -> Own {
    loop {
        if let News::Own(own) = bench.news.recv_timeout(LIMIT).expect("news")
            && what(&own)
        {
            return *own;
        }
    }
}

#[test]
fn a_change_reaches_the_server_and_comes_back() {
    let mock = Mock::start();
    let token = mock.sign_in();
    let instance = Instance::discover(mock.address()).unwrap();
    let secret = Secret::new(token.clone());
    let bench = Bench::new(mock, token);
    let first = own(&bench, |_| true);
    assert_eq!(
        (first.name.as_str(), first.status.as_str()),
        ("Marina", "online")
    );
    assert_eq!(first.fixed, ["11"]);

    let change = |change| instance.change(&secret, &change).unwrap();
    change(Change::Status("dnd".into()));
    own(&bench, |own| own.status == "dnd");
    // Others only see it if the session says so.
    bench.wait_for(|mock| mock.shown_status().as_deref() == Some("dnd"));
    let custom = CustomStatus {
        text: "Lendo".into(),
        emoji: "📚".into(),
        ..CustomStatus::default()
    };
    change(Change::Custom(custom.clone()));
    assert_eq!(
        own(&bench, |own| !own.custom.text.is_empty()).custom,
        custom
    );
    change(Change::Custom(CustomStatus::default()));
    own(&bench, |own| own.custom == CustomStatus::default());
    assert!(bench.mock.account_settings()["custom_status"].is_null());
    change(Change::Profile {
        name: "Mari".into(),
        pronouns: "ela".into(),
        bio: String::new(),
    });
    own(&bench, |own| own.name == "Mari" && own.pronouns == "ela");
    assert!(bench.mock.account()["bio"].is_null());
    change(Change::Nick {
        community: "10".into(),
        nick: "Nina".into(),
    });
    own(&bench, |own| own.nicks["10"] == "Nina");
    assert_eq!(bench.mock.nick("10").as_deref(), Some("Nina"));
}

#[test]
fn a_change_from_another_client_arrives() {
    let bench = Bench::live();
    bench
        .mock
        .change("users/@me/settings", &json!({ "status": "idle" }));
    own(&bench, |own| own.status == "idle");
    bench.wait_for(|mock| mock.shown_status().as_deref() == Some("idle"));
    bench
        .mock
        .change("users/@me", &json!({ "global_name": "M" }));
    own(&bench, |own| own.name == "M");
}

#[test]
fn a_mute_reaches_the_server_and_keeps_the_other_channels() {
    let mock = Mock::start();
    let token = mock.sign_in();
    let instance = Instance::discover(mock.address()).unwrap();
    let secret = Secret::new(token.clone());
    let old = json!({ "collapsed": true, "message_notifications": 1, "muted": false, "mute_config": null, "unread_badges": null, "flags": 8192 });
    mock.set_notifications(json!({
        "guild_id": "10", "message_notifications": 3, "muted": false, "version": 1,
        "channel_overrides": { "103": old },
    }));
    let bench = Bench::new(mock, token);
    let mut channels = own(&bench, |_| true).rules["10"].channels.clone();
    let muted = Volume {
        muted: true,
        until: "2090-01-01T00:00:00Z".into(),
        window: 3_600_000,
        ..Volume::default()
    };
    channels.insert("102".into(), muted.clone());
    let change = |change| instance.change(&secret, &change).unwrap();
    change(Change::Channels {
        community: "10".into(),
        channels,
    });
    own(&bench, |own| {
        own.rules["10"].channels.get("102") == Some(&muted)
    });
    let server = bench.mock.notifications(Some("10"));
    assert_eq!(server["channel_overrides"]["103"], old);
    assert_eq!(
        server["channel_overrides"]["102"]["mute_config"],
        json!({ "end_time": "2090-01-01T00:00:00Z", "selected_time_window": 3_600_000 })
    );
    change(Change::Volume {
        community: String::new(),
        volume: Volume {
            muted: true,
            ..Volume::default()
        },
    });
    own(&bench, |own| {
        own.rules.get("").is_some_and(|r| r.volume.muted)
    });
    assert_eq!(bench.mock.notifications(None)["muted"], true);
}

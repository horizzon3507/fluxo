use fluxer_red_mock::Mock;
use fluxer_red_net::{Attachment, Draft, Emoji, Instance, NetError, Secret, Transfer};
use serde_json::{Value, json};

fn open() -> (Mock, Instance, Secret) {
    let mock = Mock::start();
    let token = Secret::new(mock.sign_in());
    let instance = Instance::discover(mock.address()).unwrap();
    (mock, instance, token)
}

fn draft(nonce: &str, text: &str, reply: Option<&str>) -> Draft {
    Draft {
        nonce: nonce.into(),
        text: text.into(),
        reply: reply.map(str::to_owned),
        files: vec![],
    }
}

fn send(instance: &Instance, token: &Secret, draft: &Draft) -> Result<String, NetError> {
    instance.send(token, "103", draft, &Transfer::default(), || ())
}

fn read(frame: &str) -> Value {
    serde_json::from_str(frame).unwrap()
}

#[test]
fn a_retry_with_the_same_nonce_sends_one_message() {
    let (_mock, instance, token) = open();
    let first = send(&instance, &token, &draft("a", "Oi 🌱", None));
    let first = first.unwrap();
    assert_eq!(read(&first)["d"]["content"], "Oi 🌱");
    let again = send(&instance, &token, &draft("a", "Oi 🌱", None));
    assert_eq!(again.unwrap(), first);
    let other = send(&instance, &token, &draft("b", "Oi 🌱", None));
    assert_ne!(other.unwrap(), first);
}

#[test]
fn an_answer_an_edit_and_a_deletion_come_back_as_events() {
    let (mock, instance, token) = open();
    let id = mock.say("103", "Vem?");
    let answer = send(&instance, &token, &draft("a", "Vou", Some(&id)));
    let answer = read(&answer.unwrap());
    assert_eq!(answer["t"], "MESSAGE_CREATE");
    assert_eq!(answer["d"]["referenced_message"]["id"], id);
    let mine = answer["d"]["id"].as_str().unwrap();

    let edited = read(&instance.edit(&token, "103", mine, "Não vou").unwrap());
    assert_eq!(edited["t"], "MESSAGE_UPDATE");
    assert_eq!(edited["d"]["content"], "Não vou");

    let gone = instance.delete(&token, "103", mine).unwrap();
    assert_eq!(read(&gone)["t"], "MESSAGE_DELETE");
    // It is as gone as if this request had deleted it.
    assert_eq!(instance.delete(&token, "103", mine).unwrap(), gone);
}

#[test]
fn a_refusal_says_why_and_for_how_long() {
    let (mock, instance, token) = open();
    mock.refuse(Some((
        400,
        json!({ "code": "SLOWMODE_RATE_LIMITED", "retry_after": 3 }),
    )));
    let error = send(&instance, &token, &draft("a", "Oi", None));
    assert!(matches!(
        error.unwrap_err(),
        NetError::Api { status: 400, code, retry_after: Some(wait) }
            if code == "SLOWMODE_RATE_LIMITED" && wait.as_secs() == 3
    ));
}

#[test]
fn a_file_is_sent_and_read_back_without_showing_the_token_to_its_server() {
    let (mock, instance, token) = open();
    let picture = include_bytes!("../../fluxer-red-mock/assets/tela.png");
    let file = |name: &str, bytes: &[u8]| Attachment {
        name: name.into(),
        bytes: bytes.into(),
    };
    let files = vec![file("foto \"1\".png", picture), file("nada.txt", b"")];
    let draft = Draft {
        files,
        ..draft("a", "", None)
    };
    let sent = read(&send(&instance, &token, &draft).unwrap());
    let got = &sent["d"]["attachments"];
    assert_eq!(got[0]["filename"], "foto \"1\".png");
    assert_eq!(
        (&got[0]["width"], &got[1]["size"]),
        (&json!(960), &json!(0))
    );

    // The mock refuses a file request that has the token.
    let url = got[0]["url"].as_str().unwrap();
    assert_eq!(instance.image(&token, url, 100).unwrap(), picture);
    // Files on the API itself need it.
    let id = got[0]["id"].as_str().unwrap();
    let own = format!(
        "{}/api/v1/channels/103/attachments/{id}/a.png",
        mock.address()
    );
    assert_eq!(instance.image(&token, &own, 100).unwrap(), picture);
    assert_eq!(
        instance.link(&token, &own).unwrap(),
        format!("{own}?mt=pass")
    );
    let plain = own.replace("/api/v1/", "/api/");
    assert_eq!(instance.image(&token, &plain, 100).unwrap(), picture);
    assert_eq!(
        instance.link(&token, &plain).unwrap(),
        format!("{plain}?mt=pass")
    );

    assert_eq!(instance.link(&token, url).unwrap(), url);
    let old = url.replace("ex=ffffffff", "ex=1");
    assert_eq!(instance.link(&token, &old).unwrap(), url);
    assert_eq!(instance.image(&token, &old, 100).unwrap(), picture);
    assert!(
        instance
            .image(&token, "http://a.example/a.png", 100)
            .is_err()
    );
}

#[test]
fn a_message_cancelled_halfway_is_never_posted() {
    let (mock, instance, token) = open();
    let file = Attachment {
        name: "filme.mp4".into(),
        bytes: vec![7; 4 << 20].into(),
    };
    let draft = Draft {
        files: vec![file],
        ..draft("a", "Olha", None)
    };
    let transfer = Transfer::default();
    let watched = transfer.clone();
    let halfway = move || {
        if watched.percent() >= Some(50) {
            assert!(watched.cancel());
        }
    };
    let sent = instance.send(&token, "103", &draft, &transfer, halfway);
    assert!(matches!(sent, Err(NetError::Unreachable(_))));
    assert_eq!(mock.count("103"), 0);
    // The same message can still go.
    assert!(send(&instance, &token, &draft).is_ok());
    assert_eq!(mock.count("103"), 1);
}

#[test]
fn a_reaction_comes_back_as_an_event() {
    let (mock, instance, token) = open();
    let id = mock.say("103", "Vem?");
    let mut emoji = Emoji {
        name: "❤️".into(),
        id: String::new(),
    };
    let react = |emoji: &Emoji, id: &str, on| instance.react(&token, "1", "103", id, emoji, on);
    let added = read(&react(&emoji, &id, true).unwrap());
    assert_eq!(added["t"], "MESSAGE_REACTION_ADD");
    assert_eq!(added["d"]["emoji"], json!({ "name": "❤️" }));
    assert_eq!(
        mock.reactions("103", &id),
        json!([{ "emoji": { "name": "❤️" }, "count": 1, "me": true }])
    );
    let gone = read(&react(&emoji, &id, false).unwrap());
    assert_eq!(gone["t"], "MESSAGE_REACTION_REMOVE");

    emoji = Emoji {
        name: "bolo".into(),
        id: "9".into(),
    };
    let added = read(&react(&emoji, &id, true).unwrap());
    assert_eq!(added["d"]["emoji"], json!({ "name": "bolo", "id": "9" }));
    assert!(react(&emoji, "1", true).is_err());

    // Listing who reacted returns the reacting users, and removing another user's reaction works.
    mock.react("103", &id, "❤️", true);
    let heart = Emoji {
        name: "❤️".into(),
        id: String::new(),
    };
    let people = instance
        .reaction_users(&token, "103", &id, &heart, None)
        .unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].id, "2");
    assert_eq!(people[0].name, "Bia");

    // Paging after the last returned user returns an empty second page.
    assert!(
        instance
            .reaction_users(&token, "103", &id, &heart, Some("2"))
            .unwrap()
            .is_empty()
    );

    instance
        .remove_reaction(&token, "103", &id, &heart, "2")
        .unwrap();
    assert!(
        instance
            .reaction_users(&token, "103", &id, &heart, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn writing_is_told_to_the_channel() {
    let (mock, instance, token) = open();
    instance.typing(&token, "103").unwrap();
    assert_eq!(mock.typed(), 1);
}

#[test]
fn thread_accepts_a_reply_with_the_feature_header() {
    let (mock, instance, token) = open();
    let id = mock.say("106", "Tudo bem?");
    let frame = instance
        .send(
            &token,
            "106",
            &draft("a", "Sim", Some(&id)),
            &Transfer::default(),
            || (),
        )
        .unwrap();
    assert_eq!(read(&frame)["d"]["referenced_message"]["id"], id);
}

#[test]
fn favorites_list_messages_across_channels_and_remove_them() {
    let (mock, instance, token) = open();
    let a = mock.say("102", "Primeira");
    let b = mock.say("106", "Resposta no tópico");
    instance.set_saved(&token, "102", &a, true).unwrap();
    instance.set_saved(&token, "106", &b, true).unwrap();
    let page = instance.saved_messages(&token, "1", None).unwrap();
    assert_eq!(page.entries.len(), 2);
    let first = page.entries[0].1.as_ref().unwrap();
    assert_eq!(first.channel_id, "106");
    assert_eq!(first.message.source, "Resposta no tópico");
    instance.set_saved(&token, "106", &b, false).unwrap();
    let page = instance.saved_messages(&token, "1", None).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].0, a);
    mock.refuse(Some((
        200,
        json!([{"message_id":b,"status":"missing_permissions","message":null},
            {"message_id":a,"status":"available","message":{"id":a,"channel_id":"102","author":{"id":"1","username":"ana"},"content":"Primeira","timestamp":"2026-01-01T00:00:00Z","type":0}}]),
    )));
    let page = instance.saved_messages(&token, "1", None).unwrap();
    assert_eq!(page.entries[0].0, b);
    assert!(page.entries[0].1.is_none());
    assert_eq!(page.entries[1].1.as_ref().unwrap().message.id, a);
}

#[test]
fn search_pages_stay_in_channel_and_keep_newest_first() {
    use fluxer_red_net::{SearchOutcome, SearchQuery, SearchScope};
    let (mock, instance, token) = open();
    let old = mock.say("102", "Revisar projeto");
    let new = mock.say("102", "Projeto pronto");
    mock.say("200", "projeto privado");
    let mut query = SearchQuery::new("projeto", SearchScope::Channel("102".into()));
    query.hits_per_page = 1;
    for (page, id) in [(1, new), (2, old)] {
        query.page = page;
        let SearchOutcome::Ready(result) = instance.search_messages(&token, "1", &query).unwrap()
        else {
            panic!()
        };
        assert_eq!(result.total, 2);
        assert_eq!(result.hits[0].message.id, id);
    }
}

#[test]
fn pins_can_be_listed_added_and_removed() {
    let (mock, instance, token) = open();
    let initial = instance.pins(&token, "102").unwrap();
    assert_eq!(initial.len(), 1);

    let id = mock.say("103", "Fixar esta mensagem");
    assert!(instance.pins(&token, "103").unwrap().is_empty());
    instance.pin(&token, "103", &id).unwrap();
    let pinned = instance.pins(&token, "103").unwrap();
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].id, id);

    instance.unpin(&token, "103", &id).unwrap();
    assert!(instance.pins(&token, "103").unwrap().is_empty());
}

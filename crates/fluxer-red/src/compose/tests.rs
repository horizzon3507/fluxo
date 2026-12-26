use rune::{ClipboardContent, Env, KeyEvent, Mods, Runtime};

use super::*;
use crate::app;

fn start(scene: &str) -> Runtime<State> {
    let spec = app::spec();
    let (_, set) = spec.scenes.iter().find(|(name, _)| *name == scene).unwrap();
    let mut state = State::new();
    set(&mut state);
    let mut rt = Runtime::new(state, spec.view, (360.0, 480.0), Env::new(true, 2.0));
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

fn key(rt: &mut Runtime<State>, key: Key, shift: bool) {
    rt.key(KeyEvent {
        key,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    });
    settle(rt);
}

fn write(rt: &mut Runtime<State>, words: &str) {
    press(rt, FIELD);
    rt.paste(words);
    settle(rt);
}

fn compose(rt: &Runtime<State>) -> &Compose {
    &rt.state.desk.channels["102"]
}

fn field(rt: &Runtime<State>) -> &str {
    &compose(rt).text.text
}

fn sent(rt: &Runtime<State>) -> Vec<&str> {
    let queue = compose(rt).queue.iter();
    queue.map(|out| out.draft.text.as_str()).collect()
}

fn finish(rt: &mut Runtime<State>, result: Result<(), NetError>) {
    let draft = compose(rt).queue[0].draft.clone();
    let transfer = compose(rt).sending.clone().unwrap();
    rt.update(move |s, _| s.on_written("102", &Write::Send(draft, transfer), result));
    settle(rt);
}

fn offline() -> NetError {
    NetError::Unreachable(String::new())
}

#[test]
fn return_sends_and_shift_return_starts_a_line() {
    let mut rt = start("chat");
    write(&mut rt, "Oi");
    key(&mut rt, Key::Enter, true);
    rt.paste("gente");
    key(&mut rt, Key::Enter, false);
    assert_eq!(sent(&rt), ["Oi\ngente"]);
    assert_eq!(field(&rt), "");
    // The field is still ready for the next one.
    rt.paste("  ");
    key(&mut rt, Key::Enter, false);
    assert_eq!(sent(&rt).len(), 1);
    finish(&mut rt, Ok(()));
    assert!(sent(&rt).is_empty());
}

#[test]
fn messages_go_one_at_a_time_and_a_retry_is_the_same_message() {
    let mut rt = start("chat");
    for words in ["Um", "Dois"] {
        write(&mut rt, words);
        key(&mut rt, Key::Enter, false);
    }
    assert_eq!(sent(&rt), ["Um", "Dois"]);
    let nonce = compose(&rt).queue[0].draft.nonce.clone();
    assert_ne!(compose(&rt).queue[1].draft.nonce, nonce);
    finish(&mut rt, Err(offline()));
    assert_eq!(compose(&rt).first, Phase::Failed(Refusal::Offline));
    press(&mut rt, "send-again");
    assert_eq!(compose(&rt).first, Phase::Busy);
    assert_eq!(compose(&rt).queue[0].draft.nonce, nonce);
    finish(&mut rt, Ok(()));
    assert_eq!(sent(&rt), ["Dois"]);
    assert_eq!(compose(&rt).first, Phase::Busy);
}

#[test]
fn a_message_that_failed_can_go_back_to_the_field() {
    let mut rt = start("chat-writing");
    press(&mut rt, "step-back");
    press(&mut rt, "take-back");
    assert_eq!(
        field(&rt),
        "Que horas começa?\nCombinado! Levo o bolo\ne o café."
    );
    assert_eq!(sent(&rt), ["Posso levar alguém?"]);
    assert_eq!(compose(&rt).first, Phase::Busy);
}

#[test]
fn thread_reads_and_replies() {
    let mut rt = start("chat-thread");
    assert_eq!(rt.state.chat.as_ref().unwrap().channel, "106");
    press(&mut rt, "more-3");
    press(&mut rt, "answer");
    rt.paste("Sim!");
    key(&mut rt, Key::Enter, false);
    let reply = &rt.state.desk.channels["106"].queue[0].draft;
    assert_eq!(reply.text, "Sim!");
    assert_eq!(reply.reply.as_deref(), Some("3"));
    assert!(rt.state.desk.channels["102"].queue.is_empty());
}

#[test]
fn an_answer_names_its_message() {
    let mut rt = start("chat");
    press(&mut rt, "more-3");
    press(&mut rt, "answer");
    rt.paste("Valeu");
    key(&mut rt, Key::Enter, false);
    assert_eq!(compose(&rt).queue[0].draft.reply.as_deref(), Some("3"));
    assert_eq!(compose(&rt).answer, None);
}

#[test]
fn an_edit_starts_with_the_source_and_gives_the_draft_back() {
    let mut rt = start("chat-mine");
    write(&mut rt, "Rascunho");
    press(&mut rt, "more-5");
    press(&mut rt, "edit");
    assert_eq!(field(&rt), "Minha **mensagem**");
    rt.paste("!");
    key(&mut rt, Key::Enter, false);
    let edit = |result| {
        move |s: &mut State, _: &mut Tx| {
            let write = Write::Edit {
                id: "5".into(),
                text: "Minha **mensagem**!".into(),
            };
            s.on_written("102", &write, result);
        }
    };
    rt.update(edit(Err(offline())));
    settle(&mut rt);
    assert_eq!(field(&rt), "Minha **mensagem**!");
    assert!(rt.find("problem").is_some());
    key(&mut rt, Key::Enter, false);
    rt.update(edit(Ok(())));
    settle(&mut rt);
    assert_eq!(field(&rt), "Rascunho");
}

#[test]
fn up_edits_the_last_message_and_escape_leaves_it() {
    let mut rt = start("chat-mine");
    press(&mut rt, FIELD);
    key(&mut rt, Key::Up, false);
    assert_eq!(field(&rt), "Minha **mensagem**");
    key(&mut rt, Key::Escape, false);
    assert_eq!(field(&rt), "");
    assert!(compose(&rt).edit.is_none());
}

#[test]
fn only_the_author_can_edit_or_delete_and_deleting_asks_first() {
    let mut rt = start("chat-mine");
    press(&mut rt, "more-3");
    assert!(rt.find("answer").is_some());
    assert!(rt.find("delete").is_none());
    key(&mut rt, Key::Escape, false);
    press(&mut rt, "more-5");
    press(&mut rt, "delete");
    press(&mut rt, "keep");
    assert!(rt.state.desk.deletion.is_none());
    press(&mut rt, "more-5");
    press(&mut rt, "delete");
    press(&mut rt, "delete-now");
    assert_eq!(rt.state.desk.deletion.as_ref().unwrap().phase, Phase::Busy);
    rt.update(|s, _| s.on_written("102", &Write::Delete { id: "5".into() }, Ok(())));
    assert!(rt.state.desk.deletion.is_none());
}

#[test]
fn a_draft_waits_for_its_channel_but_not_for_another_account() {
    let mut rt = start("chat");
    write(&mut rt, "Depois eu termino");
    rt.update(|s, tx| s.go_to_channel("200", tx));
    settle(&mut rt);
    assert_eq!(rt.state.desk.channels["200"].text.text, "");
    rt.update(|s, tx| s.go_to_channel("102", tx));
    assert_eq!(field(&rt), "Depois eu termino");
    rt.update(|s, tx| s.on(crate::session::Event::SignOut, tx));
    assert!(rt.state.desk.channels.is_empty());
}

#[test]
fn the_server_says_how_long_to_wait() {
    let error = |code: &str, status, wait: Option<f32>| NetError::Api {
        status,
        code: code.into(),
        retry_after: wait.map(std::time::Duration::from_secs_f32),
    };
    let slow = error("SLOWMODE_RATE_LIMITED", 400, Some(2.4));
    assert_eq!(refusal(&slow), Refusal::Wait(3));
    let gone = error("UNKNOWN_MESSAGE", 404, None);
    assert_eq!(refusal(&gone), Refusal::Gone);
    assert_eq!(refusal(&error("", 403, None)), Refusal::Forbidden);
}

#[test]
fn the_first_line_keeps_its_indentation() {
    assert_eq!(tidy("\n \n  - um\n- dois \n\n"), "  - um\n- dois");
    assert_eq!(tidy(" \n "), "");
    let mut rt = start("chat");
    write(&mut rt, "  - um");
    key(&mut rt, Key::Enter, false);
    assert_eq!(sent(&rt), ["  - um"]);
}

#[test]
fn what_is_typed_while_an_edit_saves_stays() {
    let mut rt = start("chat-mine");
    press(&mut rt, FIELD);
    key(&mut rt, Key::Up, false);
    rt.paste("!");
    key(&mut rt, Key::Enter, false);
    rt.paste("!");
    settle(&mut rt);
    let write = Write::Edit {
        id: "5".into(),
        text: "Minha **mensagem**!".into(),
    };
    rt.update(move |s, _| s.on_written("102", &write, Ok(())));
    settle(&mut rt);
    assert_eq!(field(&rt), "Minha **mensagem**!!");
    assert_eq!(compose(&rt).edit.as_ref().unwrap().phase, Phase::Idle);
}

#[test]
fn a_message_that_failed_waits_for_the_edit_to_end() {
    let mut rt = start("chat-mine");
    write(&mut rt, "Oi");
    key(&mut rt, Key::Enter, false);
    finish(&mut rt, Err(offline()));
    key(&mut rt, Key::Up, false);
    rt.paste("!");
    settle(&mut rt);
    press(&mut rt, "take-back");
    assert_eq!(field(&rt), "Minha **mensagem**!");
    assert_eq!(sent(&rt), ["Oi"]);
    press(&mut rt, "step-back");
    press(&mut rt, "take-back");
    assert_eq!(field(&rt), "Oi");
}

#[test]
fn a_message_that_failed_does_not_join_the_answer_to_another() {
    let mut rt = start("chat-mine");
    press(&mut rt, "more-3");
    press(&mut rt, "answer");
    rt.paste("Valeu");
    key(&mut rt, Key::Enter, false);
    finish(&mut rt, Err(offline()));
    press(&mut rt, "more-5");
    press(&mut rt, "answer");
    rt.paste("Aliás");
    settle(&mut rt);
    press(&mut rt, "take-back");
    assert_eq!(field(&rt), "Aliás");
    press(&mut rt, "step-back");
    press(&mut rt, "take-back");
    assert_eq!(field(&rt), "Valeu\nAliás");
    assert_eq!(compose(&rt).answer.as_ref().unwrap().id, "3");
}

fn file(name: &str) -> Attachment {
    Attachment {
        name: name.into(),
        bytes: vec![1].into(),
    }
}

/// What the service says after reading these files.
fn read(rt: &mut Runtime<State>, files: &[&str], refused: Option<Trouble>) {
    let files = files.iter().map(|name| file(name)).collect();
    rt.update(move |s, _| {
        s.compose().unwrap().reading += 1;
        s.on_files_read("102", files, refused);
    });
    settle(rt);
}

fn names(files: &[Attachment]) -> Vec<&str> {
    files.iter().map(|file| file.name.as_str()).collect()
}

#[test]
fn a_file_goes_without_words_and_comes_back_when_it_fails() {
    let mut rt = start("chat");
    read(&mut rt, &["a.png", "b.txt"], None);
    press(&mut rt, "send");
    assert_eq!(
        names(&compose(&rt).queue[0].draft.files),
        ["a.png", "b.txt"]
    );
    assert!(compose(&rt).files.is_empty());

    finish(&mut rt, Err(offline()));
    read(&mut rt, &["c.txt"], None);
    write(&mut rt, "Oi");
    press(&mut rt, "take-back");
    assert_eq!(names(&compose(&rt).files), ["a.png", "b.txt", "c.txt"]);
    assert_eq!(field(&rt), "Oi");
}

#[test]
fn a_message_waits_for_its_files() {
    let mut rt = start("chat");
    rt.update(|s, _| s.compose().unwrap().reading = 1);
    write(&mut rt, "Olha");
    key(&mut rt, Key::Enter, false);
    assert!(sent(&rt).is_empty());
    rt.update(|s, _| s.on_files_read("102", vec![file("a.png")], None));
    key(&mut rt, Key::Enter, false);
    assert_eq!(sent(&rt), ["Olha"]);
    assert_eq!(names(&compose(&rt).queue[0].draft.files), ["a.png"]);

    // Files nobody waits for, as after signing out, go nowhere.
    rt.update(|s, _| s.on_files_read("102", vec![file("b.png")], None));
    assert!(compose(&rt).files.is_empty());
}

#[test]
fn a_message_has_at_most_ten_files() {
    let mut rt = start("chat");
    read(&mut rt, &["x"; 8], None);
    read(&mut rt, &["a", "b", "c"], None);
    assert_eq!(compose(&rt).files.len(), 10);
    assert_eq!(compose(&rt).trouble, Some(Trouble::TooMany));

    press(&mut rt, "send");
    finish(&mut rt, Err(offline()));
    read(&mut rt, &["d"], None);
    press(&mut rt, "take-back");
    assert_eq!(names(&compose(&rt).files), ["d"]);
}

#[test]
fn an_image_is_pasted_and_an_edit_takes_no_files() {
    let image = rune::ClipboardImage::from_rgba(1, 1, &[255, 0, 0, 255]).unwrap();
    let paste = |words: &str| ClipboardContent::new(words).with_image(image.clone());
    let mut rt = start("chat-mine");
    let (alone, with_words) = (paste(""), paste("tabela"));
    rt.update(move |s, _| {
        assert!(s.paste(&alone));
        assert!(!s.paste(&with_words));
    });
    assert_eq!(names(&compose(&rt).files), ["imagem.png"]);

    write(&mut rt, "");
    key(&mut rt, Key::Up, false);
    assert!(compose(&rt).edit.is_some());
    let alone = paste("");
    rt.update(move |s, _| assert!(s.paste(&alone)));
    assert_eq!(compose(&rt).trouble, Some(Trouble::Editing));
    key(&mut rt, Key::Escape, false);
    assert_eq!(compose(&rt).trouble, None);
    assert_eq!(names(&compose(&rt).files), ["imagem.png"]);
}

#[test]
fn a_cancelled_message_goes_back_to_the_field_and_the_next_one_goes() {
    let mut rt = start("chat");
    write(&mut rt, "Sem anexo");
    key(&mut rt, Key::Enter, false);
    assert!(rt.find("cancel-sending").is_none());
    finish(&mut rt, Ok(()));

    read(&mut rt, &["a.png"], None);
    write(&mut rt, "Olha");
    key(&mut rt, Key::Enter, false);
    write(&mut rt, "Viu?");
    key(&mut rt, Key::Enter, false);
    let draft = compose(&rt).queue[0].draft.clone();
    let transfer = compose(&rt).sending.clone().unwrap();
    press(&mut rt, "cancel-sending");
    assert_eq!(field(&rt), "Olha");
    assert_eq!(names(&compose(&rt).files), ["a.png"]);
    assert_eq!(sent(&rt), ["Viu?"]);

    // What is left of it doesn't touch the next one.
    let late = Write::Send(draft, transfer);
    rt.update(move |s, _| s.on_written("102", &late, Err(offline())));
    assert_eq!(compose(&rt).first, Phase::Busy);
}

#[test]
fn a_message_cancelled_during_an_edit_waits_for_it() {
    let mut rt = start("chat-mine");
    read(&mut rt, &["a.png"], None);
    press(&mut rt, "send");
    press(&mut rt, FIELD);
    key(&mut rt, Key::Up, false);
    let edited = field(&rt).to_owned();
    press(&mut rt, "cancel-sending");
    assert_eq!(compose(&rt).first, Phase::Failed(Refusal::Cancelled));
    assert_eq!(field(&rt), edited);
    key(&mut rt, Key::Escape, false);
    press(&mut rt, "take-back");
    assert_eq!(names(&compose(&rt).files), ["a.png"]);
}

fn reacted(rt: &mut Runtime<State>, name: &str, result: Result<(), NetError>) {
    let write = Write::React {
        me: "1".into(),
        id: "3".into(),
        emoji: fluxer_red_net::Emoji {
            name: name.into(),
            id: String::new(),
        },
        on: true,
    };
    rt.update(move |s, _| s.on_written("102", &write, result));
    settle(rt);
}

fn focused(rt: &Runtime<State>) -> Option<String> {
    let elements = rt.elements();
    let found = elements.iter().find(|e| e.focused)?;
    found.key.as_ref().map(ToString::to_string)
}

#[test]
fn a_reaction_is_chosen_with_the_keyboard() {
    let mut rt = start("chat");
    press(&mut rt, "more-3");
    press(&mut rt, "react");
    assert!(rt.state.desk.reactions.choosing("3"));
    assert_eq!(focused(&rt).as_deref(), Some("react-0"));
    key(&mut rt, Key::Right, false);
    assert_eq!(focused(&rt).as_deref(), Some("react-1"));
    key(&mut rt, Key::Escape, false);
    assert!(!rt.state.desk.reactions.choosing("3"));

    press(&mut rt, "more-3");
    press(&mut rt, "react");
    key(&mut rt, Key::Enter, false);
    assert!(!rt.state.desk.reactions.choosing("3"));
    assert!(rt.state.desk.reactions.is_busy("3", "👍"));
}

#[test]
fn a_refused_reaction_says_why_until_the_next_one() {
    let mut rt = start("chat");
    press(&mut rt, "reaction-3-❤️");
    assert!(rt.state.desk.reactions.is_busy("3", "❤️"));
    let refused = NetError::Api {
        status: 400,
        code: "MAX_REACTIONS".into(),
        retry_after: None,
    };
    reacted(&mut rt, "❤️", Err(refused));
    assert!(!rt.state.desk.reactions.is_busy("3", "❤️"));
    assert!(rt.find("problem").is_some());
    press(&mut rt, "reaction-3-🎉");
    assert!(rt.find("problem").is_none());
}

#[test]
fn others_are_told_only_while_something_new_is_written() {
    let mut rt = start("chat");
    let told = |rt: &mut Runtime<State>, clock| rt.state.started_writing(clock).is_some();
    assert!(!told(&mut rt, 0.0));
    rt.state.compose().unwrap().text = TextEdit::new("O");
    assert!(told(&mut rt, 100.0));
    rt.state.compose().unwrap().text = TextEdit::new("Oi");
    assert!(!told(&mut rt, 101.0));
    // Standing still for longer isn't writing.
    assert!(!told(&mut rt, 120.0));
    rt.state.compose().unwrap().text = TextEdit::new("Oi!");
    assert!(told(&mut rt, 121.0));
    rt.state.compose().unwrap().text.clear();
    assert!(!told(&mut rt, 140.0));
}

#[test]
fn someone_writing_shows_until_their_message_or_ten_seconds() {
    let mut rt = start("chat");
    let bia = fluxer_red_net::Person {
        id: "2".into(),
        name: String::new(),
        avatar: String::new(),
    };
    let one = bia.clone();
    rt.update(|s, tx| s.on_typing(one, tx));
    settle(&mut rt);
    let shown = rt.elements();
    assert!(
        shown
            .iter()
            .any(|e| format!("{e:?}").contains("Bia está digitando…"))
    );
    assert!(!rt.state.poll_typing(5.0));
    assert!(rt.state.poll_typing(60.0));

    rt.update(|s, tx| s.on_typing(bia, tx));
    rt.state.desk.typing.sent("2");
    assert!(!rt.state.poll_typing(120.0));
}

#[test]
fn a_draft_that_comes_back_after_an_edit_is_not_new() {
    let mut rt = start("chat-mine");
    write(&mut rt, "Rascunho");
    rt.state.started_writing(0.0);
    press(&mut rt, "more-5");
    press(&mut rt, "edit");
    assert_eq!(rt.state.started_writing(20.0), None);
    key(&mut rt, Key::Escape, false);
    assert_eq!(field(&rt), "Rascunho");
    assert_eq!(rt.state.started_writing(40.0), None);
    rt.state.compose().unwrap().text = TextEdit::new("Rascunho!");
    assert!(rt.state.started_writing(60.0).is_some());
}

#[test]
fn a_published_message_does_not_stay_as_sending_while_confirmation_waits() {
    let mut rt = start("chat");
    for words in ["Um", "Dois"] {
        write(&mut rt, words);
        key(&mut rt, Key::Enter, false);
    }
    let first = compose(&rt).queue[0].draft.clone();
    let transfer = compose(&rt).sending.clone().unwrap();
    let second_nonce = compose(&rt).queue[1].draft.nonce.clone();

    // The gateway delivers the published message before the HTTP confirmation returns.
    let mut page = rt.state.chat.as_ref().unwrap().page().unwrap().clone();
    let mut published = crate::chat::sample_of("1", "Marina", "5", "Um");
    published.nonce = first.nonce.clone();
    page.messages.push(published);
    let attempt = rt.state.chat.as_ref().unwrap().attempt;
    rt.update(move |s, tx| s.on_room(attempt, fluxer_red_net::RoomNews::Page(page), tx));
    settle(&mut rt);

    // Only the published message is shown; its "Enviando…" copy is gone and the next one goes.
    assert!(rt.find(&format!("out-{}", first.nonce)).is_none());
    assert!(rt.find(&format!("out-{second_nonce}")).is_some());
    assert_eq!(sent(&rt), ["Dois"]);
    assert_eq!(compose(&rt).first, Phase::Busy);

    // A late HTTP answer (success or timeout) for the first one does not disturb the second.
    let late = Write::Send(first, transfer);
    rt.update(move |s, _| s.on_written("102", &late, Err(offline())));
    settle(&mut rt);
    assert_eq!(sent(&rt), ["Dois"]);
    assert_eq!(compose(&rt).first, Phase::Busy);
}

#[test]
fn a_readonly_channel_hides_the_compose_field_and_blocks_writing() {
    let mut rt = start("chat-readonly");
    assert!(rt.find(FIELD).is_none());
    assert!(rt.find("send").is_none());
    assert!(rt.find("attach").is_none());
    assert!(rt.find("read-only").is_some());
    press(&mut rt, "more-3");
    assert!(rt.find("answer").is_none());
    assert!(rt.find("edit").is_none());
    assert!(rt.find("delete").is_none());
    assert!(rt.find("react").is_some());
}

#[test]
fn a_moderator_can_delete_other_peoples_messages_without_editing_them() {
    let mut rt = start("chat-moderator");
    // Menu is open on message "3" (authored by Caio, not Marina).
    assert!(rt.find("edit").is_none());
    assert!(rt.find("delete").is_some());
    press(&mut rt, "delete");
    press(&mut rt, "delete-now");
    assert_eq!(rt.state.desk.deletion.as_ref().unwrap().phase, Phase::Busy);
    rt.update(|s, _| s.on_written("102", &Write::Delete { id: "3".into() }, Ok(())));
    assert!(rt.state.desk.deletion.is_none());
}

#[test]
fn a_moderator_in_a_readonly_channel_cannot_write_but_can_delete() {
    let mut rt = start("chat-readonly");
    rt.update(|s, _| {
        if let crate::session::Session::SignedIn {
            link: crate::session::Link::Live(dir),
            ..
        } = &mut s.session
        {
            dir.communities[0].channels[0].can_delete = true;
        }
    });
    assert!(rt.find(FIELD).is_none());
    assert!(rt.find("read-only").is_some());
    press(&mut rt, "more-3");
    assert!(rt.find("answer").is_none());
    assert!(rt.find("edit").is_none());
    assert!(rt.find("delete").is_some());
    press(&mut rt, "delete");
    assert!(rt.state.desk.deletion.is_some());
}

#[test]
fn the_author_can_still_edit_their_own_message_in_a_readonly_channel() {
    let mut rt = start("chat-mine");
    rt.update(|s, _| {
        if let crate::session::Session::SignedIn {
            link: crate::session::Link::Live(dir),
            ..
        } = &mut s.session
        {
            dir.communities[0].channels[2].can_write = false;
        }
    });
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.find(FIELD).is_none());
    assert!(rt.find("read-only").is_some());
    press(&mut rt, "more-5");
    assert!(rt.find("answer").is_none());
    assert!(rt.find("edit").is_some());
    press(&mut rt, "edit");
    assert!(rt.find(FIELD).is_some());
    assert!(rt.find("attach").is_none());
    press(&mut rt, "step-back");
    assert!(rt.find(FIELD).is_none());
    assert!(rt.find("read-only").is_some());
}

#[test]
fn a_reaction_shows_immediately_and_rolls_back_on_refusal() {
    let mut rt = start("chat");
    let reaction = |rt: &Runtime<State>, name: &str| {
        rt.state
            .message("3")
            .unwrap()
            .reactions
            .iter()
            .find(|r| r.name == name)
            .map(|r| (r.count, r.mine))
    };

    // Adding to an existing reaction updates immediately and rolls back on refusal.
    assert_eq!(reaction(&rt, "❤️"), Some((1, false)));
    press(&mut rt, "reaction-3-❤️");
    assert_eq!(reaction(&rt, "❤️"), Some((2, true)));
    reacted(&mut rt, "❤️", Err(offline()));
    assert_eq!(reaction(&rt, "❤️"), Some((1, false)));
    assert!(rt.find("problem").is_some());

    // Adding a new reaction via picker appears immediately and disappears on refusal.
    assert_eq!(reaction(&rt, "👍"), None);
    press(&mut rt, "more-3");
    press(&mut rt, "react");
    key(&mut rt, Key::Enter, false);
    assert_eq!(reaction(&rt, "👍"), Some((1, true)));
    reacted(&mut rt, "👍", Err(offline()));
    assert_eq!(reaction(&rt, "👍"), None);

    // Removing own reaction decrements immediately and restores on refusal.
    assert_eq!(reaction(&rt, "🎉"), Some((12, true)));
    press(&mut rt, "reaction-3-🎉");
    assert_eq!(reaction(&rt, "🎉"), Some((11, false)));
    reacted(&mut rt, "🎉", Err(offline()));
    assert_eq!(reaction(&rt, "🎉"), Some((12, true)));
}

#[test]
fn an_edit_shows_immediately_and_rolls_back_on_refusal() {
    let mut rt = start("chat-mine");
    let before = rt.state.message("5").unwrap().clone();
    press(&mut rt, "more-5");
    press(&mut rt, "edit");
    rt.paste("!");
    key(&mut rt, Key::Enter, false);

    // Visible immediately before the server answers.
    let updated = rt.state.message("5").unwrap();
    assert_eq!(updated.source, "Minha **mensagem**!");
    assert!(updated.edited);

    // Server refusal restores the previous message and keeps the draft for retry.
    let edit = |result| {
        move |s: &mut State, _: &mut Tx| {
            let write = Write::Edit {
                id: "5".into(),
                text: "Minha **mensagem**!".into(),
            };
            s.on_written("102", &write, result);
        }
    };
    rt.update(edit(Err(offline())));
    settle(&mut rt);
    let reverted = rt.state.message("5").unwrap();
    assert_eq!(reverted.source, before.source);
    assert_eq!(reverted.blocks, before.blocks);
    assert_eq!(reverted.edited, before.edited);
    assert!(rt.find("problem").is_some());

    // Retrying applies immediately again and commits on Ok.
    key(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.message("5").unwrap().source, "Minha **mensagem**!");
    rt.update(edit(Ok(())));
    settle(&mut rt);
    assert_eq!(rt.state.message("5").unwrap().source, "Minha **mensagem**!");
}

#[test]
fn a_deletion_hides_immediately_and_rolls_back_on_refusal() {
    let mut rt = start("chat-mine");
    assert!(rt.state.message("5").is_some());
    press(&mut rt, "more-5");
    press(&mut rt, "delete");
    press(&mut rt, "delete-now");

    // Gone from the list and dialog closed immediately before the server answers.
    assert!(rt.state.message("5").is_none());
    assert!(rt.find("delete-now").is_none());

    // Refusal brings the message back and shows the error in the dialog.
    rt.update(|s, _| s.on_written("102", &Write::Delete { id: "5".into() }, Err(offline())));
    settle(&mut rt);
    assert!(rt.state.message("5").is_some());
    assert!(rt.find("delete-now").is_some());
    assert!(rt.find("problem").is_some());
}

#[test]
fn cancelling_edit_while_saving_still_rolls_back_on_refusal() {
    let mut rt = start("chat-mine");
    let before = rt.state.message("5").unwrap().clone();
    press(&mut rt, "more-5");
    press(&mut rt, "edit");
    rt.paste("!");
    key(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.message("5").unwrap().source, "Minha **mensagem**!");

    // User cancels the editor while the save is still in flight.
    key(&mut rt, Key::Escape, false);
    assert!(compose(&rt).edit.is_none());

    // Server refuses: the message still rolls back to its original content.
    rt.update(|s, _| {
        let write = Write::Edit {
            id: "5".into(),
            text: "Minha **mensagem**!".into(),
        };
        s.on_written("102", &write, Err(offline()));
    });
    settle(&mut rt);
    let reverted = rt.state.message("5").unwrap();
    assert_eq!(reverted.source, before.source);
    assert_eq!(reverted.blocks, before.blocks);
    assert_eq!(reverted.edited, before.edited);
}

#[test]
fn custom_server_emojis_render_as_images_in_messages_and_reactions() {
    let mut rt = start("chat");
    assert!(rt.find("emoji-3-9-1").is_some());
    assert!(rt.find("reaction-emoji-3-9").is_some());

    // When the image is not cached yet, both fall back gracefully to text.
    rt.update(|s, _| s.avatars.forget());
    settle(&mut rt);
    assert!(rt.find("emoji-3-9-1").is_none());
    assert!(rt.find("reaction-emoji-3-9").is_none());
    assert!(rt.find("reaction-3-fluxer9").is_some());

    // Loading the asset brings both images back.
    rt.update(|s, _| {
        s.avatars.put(
            fluxer_red_net::Asset::Emoji {
                id: "9".into(),
                animated: false,
            },
            crate::avatars::sample_image([0xE5, 0xC0, 0x7B], [0xD1, 0x9A, 0x66]),
        );
    });
    settle(&mut rt);
    assert!(rt.find("emoji-3-9-1").is_some());
    assert!(rt.find("reaction-emoji-3-9").is_some());
}

#[test]
fn picker_searches_standard_and_server_emojis_and_accepts_any_unicode() {
    let mut rt = start("chat");
    press(&mut rt, "more-3");
    press(&mut rt, "react");
    assert!(rt.find("reaction-search").is_some());
    assert!(rt.find("react-server-9").is_some());
    assert!(rt.find("react-server-10").is_some());

    // Searching filters both server and standard emojis.
    rt.update(|s, _| super::reactions::open_picker_with_query(s, "3", "bolo"));
    settle(&mut rt);
    assert!(rt.find("react-server-10").is_some());
    assert!(rt.find("react-server-9").is_none());
    assert!(rt.find("react-0").is_none());

    // Selecting a server emoji adds it optimistically with its custom ID.
    press(&mut rt, "react-server-10");
    assert!(rt.state.desk.reactions.is_busy("3", "bolo"));
    let msg = rt.state.message("3").unwrap();
    assert!(
        msg.reactions
            .iter()
            .any(|r| r.name == "bolo" && r.id == "10" && r.mine)
    );

    // Any Unicode emoji typed in the search field can be used directly.
    rt.update(|s, _| super::reactions::open_picker_with_query(s, "3", "🦖"));
    settle(&mut rt);
    assert!(rt.find("react-custom-unicode").is_some());
    press(&mut rt, "react-custom-unicode");
    assert!(rt.state.desk.reactions.is_busy("3", "🦖"));
    let msg = rt.state.message("3").unwrap();
    assert!(
        msg.reactions
            .iter()
            .any(|r| r.name == "🦖" && r.id.is_empty() && r.mine)
    );
}

#[test]
fn reactors_dialog_shows_who_reacted_and_gates_removal_by_moderator_permission() {
    let people = || {
        vec![
            fluxer_red_net::Person {
                id: "1".into(),
                name: "Marina".into(),
                avatar: "ava-marina".into(),
            },
            fluxer_red_net::Person {
                id: "2".into(),
                name: "Bia".into(),
                avatar: "ava-bia".into(),
            },
        ]
    };
    let party = fluxer_red_net::Emoji {
        name: "🎉".into(),
        id: String::new(),
    };

    // Regular member: sees who reacted and can remove only their own reaction.
    let mut rt = start("chat");
    press(&mut rt, "reactors-3");
    assert!(rt.state.desk.reactions.is_inspecting("3"));
    rt.update(|s, _| s.on_reactors("102", "3", &party, None, Ok(people())));
    settle(&mut rt);
    assert!(rt.find("reactor-1").is_some());
    assert!(rt.find("reactor-2").is_some());
    assert!(rt.find("remove-reaction-1").is_some());
    assert!(rt.find("remove-reaction-2").is_none());

    // Removing own reaction updates count and removes self from the dialog immediately.
    press(&mut rt, "remove-reaction-1");
    assert!(rt.find("reactor-1").is_none());
    let msg = rt.state.message("3").unwrap();
    let r = msg.reactions.iter().find(|r| r.name == "🎉").unwrap();
    assert_eq!(r.count, 11);
    assert!(!r.mine);

    // Moderator: can remove both own and another user's reaction, rolling back on refusal.
    let mut rt = start("chat-moderator");
    // Close the pre-opened action menu first, then open "Quem reagiu".
    rt.update(|s, _| s.desk.menu = None);
    settle(&mut rt);
    press(&mut rt, "reactors-3");
    rt.update(|s, _| s.on_reactors("102", "3", &party, None, Ok(people())));
    settle(&mut rt);
    assert!(rt.find("remove-reaction-1").is_some());
    assert!(rt.find("remove-reaction-2").is_some());

    press(&mut rt, "remove-reaction-2");
    assert!(rt.find("reactor-2").is_none());
    let msg = rt.state.message("3").unwrap();
    assert_eq!(
        msg.reactions.iter().find(|r| r.name == "🎉").unwrap().count,
        11
    );

    // Refusal rolls back both the reaction count and Bia's entry.
    let write = Write::RemoveReaction {
        id: "3".into(),
        emoji: party.clone(),
        user: "2".into(),
    };
    let forbidden = NetError::Api {
        status: 403,
        code: "MISSING_PERMISSIONS".into(),
        retry_after: None,
    };
    rt.update(|s, _| s.on_written("102", &write, Err(forbidden)));
    settle(&mut rt);
    assert!(rt.find("reactor-2").is_some());
    let msg = rt.state.message("3").unwrap();
    assert_eq!(
        msg.reactions.iter().find(|r| r.name == "🎉").unwrap().count,
        12
    );
}

use super::*;

#[test]
fn sizes_are_short_and_in_words() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(1023), "1023 B");
    assert_eq!(bytes(1536), "1,5 KB");
    assert_eq!(bytes(26_214_400), "25,0 MB");
}

#[test]
fn an_image_fits_its_place_and_never_grows() {
    let of = |width, height| {
        size(&File {
            width,
            height,
            ..File::default()
        })
    };
    assert_eq!(of(1600, 800), [400.0, 200.0]);
    assert_eq!(of(300, 3000), [30.0, 300.0]);
    assert_eq!(of(20, 10), [20.0, 10.0]);
    assert_eq!(of(80_000, 1), [400.0, 1.0]);
}

#[test]
fn only_messages_near_the_screen_have_their_images() {
    assert_eq!(around(&(0..3), 50), 0..7);
    assert_eq!(around(&(20..25), 50), 15..29);
    assert_eq!(around(&(48..51), 50), 43..50);
    assert_eq!(around(&(48..51), 2), 2..2);
}

#[test]
fn an_image_without_an_answer_is_dropped_when_it_leaves_the_screen() {
    let mut s = State::new();
    let message = sample(&mut s);
    s.pictures.all.insert("loading".into(), Picture::Loading);
    s.pictures.trim(&[message.files[0].id.clone()]);
    assert!(!s.pictures.all.contains_key("loading"));
    assert!(s.pictures.all.contains_key("failed"));

    for i in 0..MAX_COUNT {
        s.pictures.all.insert(i.to_string(), Picture::Failed);
    }
    s.pictures.trim(&[message.files[0].id.clone()]);
    assert_eq!(s.pictures.all.keys().collect::<Vec<_>>(), ["ready"]);
}

#[test]
fn a_spoiler_covers_any_file_until_it_is_opened() {
    let spec = crate::app::spec();
    let (_, set) = spec
        .scenes
        .iter()
        .find(|(name, _)| *name == "chat-files")
        .unwrap();
    let mut state = State::new();
    set(&mut state);
    let mut message = sample(&mut state);
    message.files.retain(|file| file.id == "text");
    message.files[0].covered = true;
    state.chat = Some(crate::app::sample_chat(vec![message]));
    let mut rt = rune::Runtime::new(state, spec.view, (800.0, 600.0), rune::Env::new(true, 1.0));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("open").is_none());
    let (x, y) = rt.find("file-text").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("open").is_some());
}

#[test]
fn an_image_opens_from_the_keyboard() {
    let spec = crate::app::spec();
    let (_, set) = spec
        .scenes
        .iter()
        .find(|(name, _)| *name == "chat-files")
        .unwrap();
    let mut state = State::new();
    set(&mut state);
    let id = state
        .pictures
        .all
        .iter()
        .find(|(_, picture)| matches!(picture, Picture::Ready(..)))
        .map(|(id, _)| format!("file-{id}"))
        .unwrap();
    let mut rt = rune::Runtime::new(state, spec.view, (800.0, 600.0), rune::Env::new(true, 1.0));
    rt.frame(1.0 / 60.0);
    let press = |rt: &mut rune::Runtime<State>, key| {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    };
    let reached = (0..60).any(|_| {
        press(&mut rt, rune::Key::Tab);
        let focused = rt.elements().into_iter().find(|e| e.focused);
        focused.and_then(|e| e.key).is_some_and(|key| key == id)
    });
    assert!(reached);
    // Opening an image shows the in-app lightbox and forgets any unopened error.
    rt.update(|s, _| s.pictures.unopened = Some("other".into()));
    press(&mut rt, rune::Key::Enter);
    assert_eq!(rt.state.pictures.unopened, None);
    assert!(rt.state.pictures.lightbox.is_some());
    assert!(rt.find("lightbox-close").is_some());
    // Clicking Fechar closes the lightbox.
    let (cx, cy) = rt.find("lightbox-close").unwrap();
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.pictures.lightbox.is_none());
    assert!(rt.find("lightbox-close").is_none());
}

#[test]
fn clicking_a_reply_jumps_and_highlights_the_original_message() {
    let spec = crate::app::spec();
    let (_, set) = spec
        .scenes
        .iter()
        .find(|(name, _)| *name == "chat")
        .unwrap();
    let mut state = State::new();
    set(&mut state);
    let mut rt = rune::Runtime::new(state, spec.view, (800.0, 600.0), rune::Env::new(true, 1.0));
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("reply").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(crate::chat::is_highlighted(&rt.state, "2"));
}

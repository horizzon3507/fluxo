use rune::{Env, Key, Runtime};

use super::*;
use crate::app::spec;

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
    for name in ["settings", "settings-notices"] {
        let rt = scene(name, (360.0, 480.0));
        let ([x, y, w, h], _) = rt.presented("settings-panel").unwrap();
        assert!(
            x >= 0.0 && y >= 0.0 && x + w <= 360.0 && y + h <= 480.0,
            "{name}: {x} {y} {w} {h}"
        );
    }
}

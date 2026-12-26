#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod alerts;
mod app;
mod autocomplete;
mod avatars;
mod chat;
mod compose;
mod embeds;
mod favorites;
mod home;
mod login;
mod message;
mod people;
mod pictures;
mod pins;
mod prefs;
mod profile;
mod search;
mod service;
mod session;
mod settings;
mod social;

use std::{sync::Arc, time::Duration};

use rune::credentials::Credentials;
use rune_notify::{Click, Identity};
#[cfg(windows)]
use rune_update::win_install::ProductSpec;

use crate::{prefs::Store, service::Service, session::Event};

const APP_ID: &str = "io.github.horizzon3507.fluxer-red";
const INSTANCE: &str = "https://fluxer.com";
/// How long a logout or a message can hold the app after its windows close. Sending files is what
/// takes the longest, and has its own limit.
const QUIT_LIMIT: Duration = Duration::from_secs(150);

fn main() {
    // The installer is this same program, and so is what uninstalls it.
    #[cfg(windows)]
    rune_update::win_install::run_if_asked_with_product(
        || {
            let version = env!("CARGO_PKG_VERSION");
            Some(ProductSpec::new(
                "fluxer-red",
                APP_ID,
                "fluxer-red.exe",
                version,
            ))
        },
        || None,
    );
    rune::prewarm_gpu();
    // Headless runs take flags, and always draw with the defaults.
    if !std::env::args().skip(1).any(|arg| arg.starts_with("--")) {
        Store::load();
    }
    let app = rune::App::new(app::spec())
        .app_id(APP_ID)
        .color_scheme(Store::loaded().now.theme.scheme());
    let handle = app.handle();
    let focus = handle.clone();
    // Headless runs skip `on_ready`, so they never reach the network or the keychain.
    app.on_window_focus(move |event| {
        let focused = event.focused();
        focus.update(move |s: &mut app::State, _| s.set_focused(focused));
    })
    .on_ready(move |_| {
        if let Err(error) = rune_notify::register(&Identity::new(APP_ID, "fluxer-red")) {
            eprintln!("fluxer-red: can't set up notifications: {error}");
        }
        // On Linux, one posted before this is done is lost.
        rune_notify::prepare();
        let clicks = handle.clone();
        rune_notify::on_click(move |click: Click| {
            match click.activation_token() {
                Some(token) => clicks.activate(token),
                None => clicks.focus(),
            }
            clicks.update(move |s: &mut app::State, tx| s.open_notice(&click.id, tx));
        });
        let (answers, rooms, notices, files, app) = (
            handle.clone(),
            handle.clone(),
            handle.clone(),
            handle.clone(),
            handle.clone(),
        );
        let handle = handle.clone();
        app.update(move |s, tx| {
            let address = std::env::var("FLUXER_RED_INSTANCE")
                .or_else(|_| std::env::var("FLUXO_INSTANCE"))
                .unwrap_or_else(|_| INSTANCE.into());
            let report = Arc::new(move |attempt, answer| {
                answers.update(move |s: &mut app::State, tx| {
                    s.on(Event::Answer(attempt, answer), tx);
                });
            });
            let room_report = Arc::new(move |attempt, news| {
                rooms.update(move |s: &mut app::State, tx| s.on_room(attempt, news, tx));
            });
            let write_report = Arc::new(move |channel: String, write, result| {
                handle.update(move |s: &mut app::State, _| s.on_written(&channel, &write, result));
            });
            let notice_report = Arc::new(move |attempt, notice| {
                notices.update(move |s: &mut app::State, _| s.on_notice(attempt, notice));
            });
            let file_report = Arc::new(move |news| {
                files.update(move |s: &mut app::State, tx| s.on_file(news, tx));
            });
            let service = Service::new(
                address,
                Credentials::system(),
                report,
                room_report,
                write_report,
                notice_report,
                file_report,
            );
            s.connect(service, tx);
        });
    })
    .on_quit_cleanup(QUIT_LIMIT, |s, cleanup, _| s.quit(cleanup))
    .run();
}

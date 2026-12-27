// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! The Suno place in the whole window, on made-up songs. Nothing here starts a worker: the rows
//! are given to the browser, and the one read asked for is refused by a page still pending.
use super::*;
use crate::settings::view_settings::BrowserView;
use egui_kittest::{Harness, kittest::Queryable};
use suhina_session::{Session, blank_project};
use suhina_test_support::{WavFormat, write_wav};

const FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SECOND: &str = "bbbbbbbb-0000-4000-8000-000000000002";

struct Fixture {
    h: Harness<'static, App>,
    dir: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture(name: &str, view: BrowserView, width: u32) -> Fixture {
    let dir = std::env::temp_dir().join(format!("suno-rows-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("local.wav");
    let samples: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.05).sin() * (i % 6000) as f32 / 6000.).collect();
    write_wav(&wav, 48_000, 1, WavFormat::Int16, &samples);
    let mut app = App::new();
    app.engineer.studio_enabled = true;
    app.set_session(Session::new(blank_project()), &[]);
    app.set_file_library(suhina_library::Library::new(Some(dir.clone())));
    app.settings.browser_open = true;
    app.settings.browser_width = width;
    app.settings.preview_autoplay = false;
    app.settings.view.browser_view = view;
    app.browser.view = view;
    app.browser.place = Some(Place::Studio("suno"));
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280., 860.))
        .with_step_dt(0.05)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    crate::kit::theme::install(&h.ctx);
    h.run();
    assert!(h.state().engineer.explorer.awaiting.is_none(), "opening the fixture asks the provider for nothing");
    let app = h.state_mut();
    let e = &mut app.engineer.explorer;
    e.remote.receive(&json!({"ok":true,"songs":[
        {"id":FIRST,"title":"Night Bus","status":"complete","style":"dub techno","created_at":"2026-12-12",
         "duration_seconds":204.2,"group_ids":["split-one","split-two"]},
        {"id":SECOND,"title":"Night Bus","status":"complete","group_ids":[]},
        {"id":"cccccccc-3","title":"Draft","status":"processing"},
        {"id":"dddddddd-4","title":"On Disk","status":"complete","path":wav}]}));
    e.rebuild(&mut app.browser, &app.engineer.studio);
    h.run();
    h.state().browser.sync_visuals();
    h.run();
    Fixture { h, dir }
}

fn chosen(h: &Harness<'_, App>) -> Option<String> {
    let b = &h.state().browser;
    b.selected.first().and_then(|item| b.studio.songs.get(&item.key).cloned())
}

#[test]
fn remote_songs_are_cards_told_apart_in_every_view() {
    for (view, card) in [(BrowserView::List, false), (BrowserView::Detail, true), (BrowserView::Wave, true)] {
        let f = fixture(view.title(), view, 420);
        let first = f.h.get_by_label("Browser Night Bus · aaaaaaaa").rect();
        let second = f.h.get_by_label("Browser Night Bus · bbbbbbbb").rect();
        assert!(first.bottom() <= second.top() + 0.1);
        // A title of its own needs no ID.
        let local = f.h.get_by_label("Browser On Disk").rect();
        assert_eq!(first.height() > 30., card, "{view:?}");
        assert_eq!(first.height(), local.height(), "{view:?}: remote and local songs are the same kind of row");
    }
}

#[test]
fn a_click_selects_and_the_details_open_by_button_double_click_and_enter() {
    let mut f = fixture("open", BrowserView::Wave, 420);
    let h = &mut f.h;
    h.get_by_label("Browser Night Bus · aaaaaaaa").click();
    h.run();
    assert_eq!(chosen(h).as_deref(), Some(FIRST));
    assert!(h.query_by_label("Close details").is_none(), "a click only selects");
    h.get_by_label("Show song details").click();
    h.run();
    h.get_by_label("Close details");
    h.get_by_label("View stems");
    h.get_by_label("View stems 2");
    h.get_by_label("Close details").click();
    h.run();
    assert!(h.query_by_label("Close details").is_none());

    // The keyboard: down to the second song, Enter opens it, Escape closes it.
    h.get_by_label("Browser Night Bus · aaaaaaaa").click();
    h.run();
    h.key_press(egui::Key::ArrowDown);
    h.run();
    assert_eq!(chosen(h).as_deref(), Some(SECOND));
    h.key_press(egui::Key::Enter);
    h.run();
    h.get_by_label("Close details");
    assert!(h.query_by_label("View stems").is_none(), "no split is known for this one");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().browser.studio.details);

    let at = h.get_by_label("Browser Draft").rect().center();
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run();
    assert!(h.state().browser.studio.details);
    assert_eq!(chosen(h).as_deref(), Some("cccccccc-3"));
    assert!(!h.state().session().unwrap().has_unsaved_changes(), "a remote song never enters the project");
}

#[test]
fn stems_are_not_asked_for_while_a_page_is_pending() {
    let mut f = fixture("stems", BrowserView::Detail, 420);
    let app = f.h.state_mut();
    app.engineer.explorer.awaiting = Some(json!({"pending":true}));
    app.browser.studio.action = Some(("stems", format!("{REMOTE_SONG}{FIRST}")));
    app.finish_explorer(&Context::default());
    assert_eq!(app.browser.studio.message, "Wait for the current page");
    assert_eq!(app.engineer.explorer.remote.songs.len(), 4, "the list stays as it was");
}

/// Pictures for a person to look at: `SUNO_ROWS_SHOTS=<folder> cargo test … -- --ignored`.
#[test]
#[ignore = "writes pictures for a visual check"]
fn pictures_of_every_view() {
    let Some(out) = std::env::var_os("SUNO_ROWS_SHOTS").map(std::path::PathBuf::from) else { return };
    for (view, width) in [
        (BrowserView::List, 420),
        (BrowserView::Detail, 420),
        (BrowserView::Wave, 420),
        (BrowserView::Wave, 224),
        (BrowserView::Image, 420),
    ] {
        let mut f = fixture("shots", view, width);
        f.h.get_by_label("Browser Night Bus · aaaaaaaa").click();
        f.h.run();
        f.h.render().unwrap().save(out.join(format!("{}-{width}.png", view.title()))).unwrap();
        f.h.get_by_label("Show song details").click();
        f.h.run();
        f.h.render().unwrap().save(out.join(format!("{}-{width}-details.png", view.title()))).unwrap();
    }
}

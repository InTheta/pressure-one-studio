// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The browser's List, Detail, Wave and Image views in the window (`docs/spec/browser.md` ›
//! Views): switched as a user does, with the same selection, menus, keys and drags in each. The
//! files are made here; no picture or sound of anyone's is in them.
#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside #[test] functions

use std::path::{Path, PathBuf};

use egui::{Key, Modifiers, Pos2, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_library::Library;
use suhina_session::{Category, Session};
use suhina_ui::browser::{Place, ResultsMode};
use suhina_ui::demo::demo_project;
use suhina_ui::settings::view_settings::BrowserView;
use suhina_ui::{App, kit::theme};

const NAMES: [&str; 4] = ["List view", "Detail view", "Wave view", "Image view"];

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-browser-views-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `hits` decaying bursts of a tone over `seconds`.
fn wav(path: &Path, seconds: f32, hits: usize, tone: f32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let rate = 22_050u32;
    let spec =
        hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let frames = (seconds * rate as f32) as usize;
    let each = (frames / hits.max(1)).max(1);
    for i in 0..frames {
        let (hit, into) = (i / each, (i % each) as f32 / each as f32);
        let level = (-into * 5.0).exp() * if hit % 2 == 0 { 0.95 } else { 0.5 };
        writer.write_sample(((i as f32 * tone).sin() * level * 32_000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
}

/// A MIDI file of a rising run of notes.
fn midi(path: &Path) {
    let mut track = Vec::new();
    for key in [48u8, 55, 60, 64, 67, 72, 67, 64] {
        track.extend([0x00, 0x90, key, 100, 0x60, 0x80, key, 0]);
    }
    track.extend([0x00, 0xFF, 0x2F, 0x00]);
    let mut file = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
    file.extend((track.len() as u32).to_be_bytes());
    file.extend(track);
    std::fs::write(path, file).unwrap();
}

/// A cover drawn here: rings over a slope of two colors.
fn cover(path: &Path, from: [f32; 3], to: [f32; 3]) {
    let picture = image::RgbImage::from_fn(240, 240, |x, y| {
        let (dx, dy) = (x as f32 - 150.0, y as f32 - 90.0);
        let ring = ((dx * dx + dy * dy).sqrt() * 0.12).sin() * 0.18;
        let at = (x + y) as f32 / 480.0 + ring;
        image::Rgb([0, 1, 2].map(|c| (from[c] + (to[c] - from[c]) * at).clamp(0.0, 255.0) as u8))
    });
    picture.save(path).unwrap();
}

/// Two packs with covers of their own and loose files with none.
fn library(root: &Path) {
    let dusk = root.join("Dusk Drums");
    wav(&dusk.join("Kick Hard.wav"), 0.6, 1, 0.02);
    wav(&dusk.join("Break 120bpm Am.wav"), 2.0, 8, 0.09);
    wav(&dusk.join("Shaker Loop 96bpm with a long descriptive name.wav"), 2.5, 16, 0.6);
    cover(&dusk.join("cover.png"), [250.0, 120.0, 70.0], [60.0, 20.0, 110.0]);
    let tide = root.join("Tidal Keys");
    wav(&tide.join("Pad Cmin 80bpm.wav"), 3.0, 2, 0.04);
    wav(&tide.join("Pluck.wav"), 0.8, 1, 0.12);
    cover(&tide.join("folder.jpg"), [30.0, 190.0, 180.0], [10.0, 40.0, 90.0]);
    wav(&root.join("Riser.wav"), 1.5, 1, 0.2);
    midi(&root.join("Groove.mid"));
    std::fs::write(root.join("Broken.wav"), b"not audio").unwrap();
}

fn app(settings: &Path, folder: &Path, width: u32) -> App {
    let mut app = App::new();
    let mut library = Library::new(Some(settings.to_path_buf()));
    library.add_folder(folder).unwrap();
    app.set_file_library(library);
    app.set_session(Session::new(demo_project()), &[]);
    let ctx = egui::Context::default();
    let mut chosen = app.settings().clone();
    chosen.browser_width = width;
    chosen.preview_autoplay = false;
    app.set_settings(&ctx, chosen);
    app.browser.place = Some(Place::Folder(folder.to_path_buf()));
    app
}

fn window(settings: &Path, folder: &Path, width: u32) -> Harness<'static, App> {
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .with_step_dt(0.05)
        .with_max_steps(40)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app(settings, folder, width));
    theme::install(&harness.ctx);
    harness.run();
    harness
}

fn choose(harness: &mut Harness<'_, App>, name: &str) {
    harness.get_by_label(name).click();
    harness.run();
}

fn row(name: &str) -> String {
    format!("Browser {name}")
}

fn rect(harness: &Harness<'_, App>, name: &str) -> Rect {
    harness.get_by_label(&row(name)).rect()
}

fn selected(harness: &Harness<'_, App>) -> Vec<String> {
    harness.state().browser.selected().iter().map(|item| item.name.clone()).collect()
}

fn press(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.hover_at(at);
    harness.step();
    harness.drag_at(at);
    harness.step();
    harness.drop_at(at);
    harness.run();
}

#[test]
fn the_four_views_switch_and_the_choice_is_kept_as_a_setting() {
    let (settings, folder) = (temp("switch-settings"), temp("switch"));
    library(&folder);
    let mut harness = window(&settings, &folder, 300);
    let list = rect(&harness, "Riser.wav");
    assert_eq!(list.height(), theme::BROWSER_ROW, "the list is as it was");
    for (view, name) in BrowserView::ALL.into_iter().zip(NAMES).rev() {
        choose(&mut harness, name);
        assert_eq!(harness.state().settings().view.browser_view, view);
        let (sample, sub) = (rect(&harness, "Riser.wav"), rect(&harness, "Dusk Drums"));
        assert!(sample.top() >= sub.bottom() - 0.5, "{name}: folders first");
        match view {
            BrowserView::List => assert_eq!(sample, list),
            BrowserView::Image => assert!(sample.height() > sample.width() && sample.width() >= 60.0, "{sample:?}"),
            _ => assert!(sample.height() >= 40.0, "{name}: {sample:?}"),
        }
    }
    // The key goes round them, and the text of the settings holds the choice.
    for view in [BrowserView::Detail, BrowserView::Wave, BrowserView::Image, BrowserView::List] {
        harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::B);
        harness.run();
        assert_eq!(harness.state().settings().view.browser_view, view);
    }
    choose(&mut harness, "Wave view");
    let text = harness.state().settings().to_text();
    assert!(text.contains("browser_view = wave"), "{text}");
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_view_button_brings_the_files_back_from_the_sample_map() {
    let (settings, folder) = (temp("map-settings"), temp("map"));
    library(&folder);
    let mut harness = window(&settings, &folder, 300);
    choose(&mut harness, "Show the samples laid out by how they sound");
    assert_eq!(harness.state().browser.mode, ResultsMode::Other);
    choose(&mut harness, "Detail view");
    assert_eq!(harness.state().browser.mode, ResultsMode::List);
    assert_eq!(harness.state().settings().view.browser_view, BrowserView::Detail);
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn selecting_searching_the_menu_and_dragging_work_in_every_view() {
    let (settings, folder) = (temp("work-settings"), temp("work"));
    library(&folder);
    let mut harness = window(&settings, &folder, 300);
    for name in NAMES {
        choose(&mut harness, name);
        // A click selects, Ctrl adds.
        let at = rect(&harness, "Riser.wav").left_top() + egui::vec2(40.0, 8.0);
        press(&mut harness, at);
        assert_eq!(selected(&harness), ["Riser.wav"], "{name}");
        assert!(harness.query_by_label("Preview Riser.wav").is_some(), "{name}: its preview button");
        let at = rect(&harness, "Groove.mid").left_top() + egui::vec2(40.0, 8.0);
        harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
        press(&mut harness, at);
        harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
        assert_eq!(selected(&harness), ["Riser.wav", "Groove.mid"], "{name}");
        // A drag of one carries both. Escape and a release over the browser leave it.
        let from = rect(&harness, "Riser.wav").left_top() + egui::vec2(44.0, 8.0);
        harness.hover_at(from);
        harness.step();
        harness.drag_at(from);
        harness.step();
        harness.hover_at(from + egui::vec2(0.0, 30.0));
        harness.step();
        assert_eq!(harness.state().browser.drag.as_ref().map(Vec::len), Some(2), "{name}: carried");
        harness.drop_at(from + egui::vec2(0.0, 30.0));
        harness.run();
        assert!(harness.state().browser.drag.is_none(), "{name}: let go");
        // The row's menu.
        harness.get_by_label(&row("Riser.wav")).click_secondary();
        harness.run();
        assert!(harness.query_by_label("Pin 2 items").is_some(), "{name}: its menu");
        harness.key_press(Key::Escape);
        harness.run();
        // The search narrows what shows.
        harness.state_mut().browser.search = "kick".into();
        harness.run();
        assert!(harness.query_by_label(&row("Kick Hard.wav")).is_some(), "{name}");
        assert!(harness.query_by_label(&row("Riser.wav")).is_none(), "{name}");
        harness.state_mut().browser.search.clear();
        harness.run();
    }
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_arrow_keys_follow_the_tiles_and_keep_the_selection_in_sight() {
    let (settings, folder) = (temp("keys-settings"), temp("keys"));
    for i in 0..60 {
        wav(&folder.join(format!("Hit {i:02}.wav")), 0.02, 1, 0.1);
    }
    let mut harness = window(&settings, &folder, 300);
    choose(&mut harness, "Image view");
    let at = rect(&harness, "Hit 00.wav").center();
    press(&mut harness, at);
    let line = |harness: &Harness<'_, App>, name: &str| rect(harness, name).top();
    assert_eq!(line(&harness, "Hit 00.wav"), line(&harness, "Hit 01.wav"), "two to a line at this width");
    for (key, expected) in [
        (Key::ArrowRight, "Hit 01.wav"),
        (Key::ArrowDown, "Hit 03.wav"),
        (Key::ArrowLeft, "Hit 02.wav"),
        (Key::ArrowUp, "Hit 00.wav"),
    ] {
        harness.key_press(key);
        harness.run();
        assert_eq!(selected(&harness), [expected], "{key:?}");
    }
    for name in ["Image view", "Wave view", "Detail view", "List view"] {
        choose(&mut harness, name);
        // Down past the bottom edge, whose rows are drawn only when they show.
        for _ in 0..22 {
            harness.key_press(Key::ArrowDown);
            harness.run();
        }
        let now = selected(&harness);
        let label = row(&now[0]);
        let shown = harness.query_by_label(&label);
        assert!(shown.is_some_and(|node| node.rect().height() > 15.0), "{name}: {now:?} shows whole");
        for _ in 0..22 {
            harness.key_press(Key::ArrowUp);
            harness.run();
        }
        assert_eq!(selected(&harness), ["Hit 00.wav"], "{name}: back at the top");
        assert!(harness.query_by_label(&row("Hit 00.wav")).is_some(), "{name}");
    }
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn changing_the_view_keeps_what_is_at_the_top() {
    let (settings, folder) = (temp("scroll-settings"), temp("scroll"));
    for i in 0..80 {
        wav(&folder.join(format!("Hit {i:02}.wav")), 0.02, 1, 0.1);
    }
    let mut harness = window(&settings, &folder, 300);
    // What scrolls to a row from outside does so in the list's rows, whatever the view.
    for name in NAMES {
        choose(&mut harness, name);
        harness.state_mut().browser.scroll = 20.0 * theme::BROWSER_ROW;
        harness.run();
        assert!(harness.query_by_label(&row("Hit 20.wav")).is_some(), "{name}");
        assert!(harness.query_by_label(&row("Hit 17.wav")).is_none(), "{name}");
    }
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn narrow_results_keep_accessible_names_and_keyboard_focus_navigates() {
    let (settings, folder) = (temp("narrow-a11y-settings"), temp("narrow-a11y"));
    library(&folder);
    let mut harness = window(&settings, &folder, 200);
    let long = "Shaker Loop 96bpm with a long descriptive name.wav";
    let label = row(long);
    // Open Dusk Drums so nested files appear at narrow width.
    let dusk_rect = rect(&harness, "Dusk Drums");
    press(&mut harness, dusk_rect.center());
    for name in NAMES {
        choose(&mut harness, name);
        let card_rect = harness.get_by_label(&label).rect();
        assert!(card_rect.right() <= 212.0 && card_rect.width() > 30.0, "{name}: {card_rect:?}");
        // Focus the row via screen-reader focus and verify Enter/Arrow keys work.
        harness.get_by_label(&label).focus();
        harness.step();
        assert!(harness.state().browser.focused_row.is_some(), "{name}: focusing a row sets focused_row");
        assert!(harness.state().browser.list_focused, "{name}: focusing a row enables list keys");
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(selected(&harness), [long], "{name}: Enter activates focused row");
        harness.key_press(Key::ArrowDown);
        harness.run();
        assert_ne!(selected(&harness), [long], "{name}: ArrowDown moves past focused row");
    }
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn switching_views_preserves_keyboard_navigation_and_empty_results_clear_focus() {
    let (settings, folder) = (temp("switch-nav-settings"), temp("switch-nav"));
    library(&folder);
    let mut harness = window(&settings, &folder, 300);
    // Focus and select a row in List view, then switch through all four views via button and key.
    let dusk = rect(&harness, "Dusk Drums");
    press(&mut harness, dusk.center());
    let riser = row("Riser.wav");
    harness.get_by_label(&riser).focus();
    harness.step();
    assert!(harness.state().browser.focused_row.is_some());
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(selected(&harness), ["Riser.wav"]);

    for (name, above) in [
        ("Detail view", "Groove.mid"),
        ("Wave view", "Groove.mid"),
        ("Image view", "Broken.wav"),
        ("List view", "Groove.mid"),
    ] {
        choose(&mut harness, name);
        assert!(harness.state().browser.list_focused, "{name}: list_focused stays active");
        harness.key_press(Key::ArrowUp);
        harness.run();
        assert_eq!(selected(&harness), [above], "{name}: ArrowUp moves from Riser.wav");
        harness.key_press(Key::ArrowDown);
        harness.run();
        assert_eq!(selected(&harness), ["Riser.wav"], "{name}: ArrowDown moves back to Riser.wav");
    }

    // Cycle via Ctrl+Alt+B and verify empty results clear stale focus/layout without panicking on keys.
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::B);
    harness.run();
    assert_eq!(harness.state().settings().view.browser_view, BrowserView::Detail);

    for name in NAMES {
        choose(&mut harness, name);
        harness.state_mut().browser.search = "zzz-no-match".into();
        harness.run();
        assert!(harness.state().browser.focused_row.is_none(), "{name}: empty results clear focused_row");
        for key in [Key::ArrowDown, Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight, Key::Enter] {
            harness.key_press(key);
            harness.run();
        }
        harness.state_mut().browser.search.clear();
        harness.run();
    }
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Renders the four views to `target/ui-snapshots/browser-views-*.png`, for looking at:
/// `cargo test -p suhina-ui --test main browser_views -- --ignored`.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_browser_views() {
    let (settings, folder) = (temp("render-settings"), temp("render"));
    library(&folder);
    suhina_ui::kit::native_css::set_user_sheet(Some(include_str!("../themes/pressure-night/theme.css").into()));
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&out).unwrap();
    for (size, width) in [("narrow", 200), ("standard", 300), ("wide", 560)] {
        let mut app = app(&settings.join(size), &folder, width);
        for sub in ["Dusk Drums", "Tidal Keys"] {
            let (root, sub) = (folder.display().to_string(), folder.join(sub).display().to_string());
            app.browser.open.insert(format!("{root}\u{1}{sub}"));
        }
        app.browser.category = Category::All;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size((1280.0, 800.0))
            .with_pixels_per_point(2.0)
            .with_step_dt(0.05)
            .with_max_steps(40)
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
        theme::install(&harness.ctx);
        harness.run();
        for (name, file) in NAMES.into_iter().zip(["list", "detail", "wave", "image"]) {
            choose(&mut harness, name);
            let at = rect(&harness, "Break 120bpm Am.wav").left_top() + egui::vec2(40.0, 8.0);
            press(&mut harness, at);
            // Headers, pictures and waveforms are read off the window's thread.
            for _ in 0..3 {
                harness.state().browser.sync_visuals();
                harness.run_steps(3);
            }
            harness.remove_cursor();
            harness.run();
            let image = harness.render().unwrap_or_else(|e| panic!("render failed: {e}"));
            let part = image::imageops::crop_imm(&image, 0, 0, (width + 60) * 2, 1600).to_image();
            part.save(out.join(format!("browser-views-{size}-{file}.png"))).unwrap();
        }
    }
    suhina_ui::kit::native_css::set_user_sheet(None);
    let _ = std::fs::remove_dir_all(&settings);
    let _ = std::fs::remove_dir_all(&folder);
}

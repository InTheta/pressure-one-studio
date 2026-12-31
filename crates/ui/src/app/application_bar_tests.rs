// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{Harness, kittest::Queryable};

#[test]
fn title_actions_share_vertical_bounds_and_respect_the_clip() {
    for scale in [1., 1.25, 1.5] {
        for clipped in [false, true] {
            let mut h =
                Harness::builder().allow_missing_glyphs().with_pixels_per_point(scale).with_size((360., 48.)).build_ui(
                    move |ui| {
                        if clipped {
                            let mut rect = ui.max_rect();
                            rect.max.x = rect.left() + 24.;
                            ui.set_clip_rect(rect);
                        }
                        let bar = crate::kit::element::APPLICATION_BAR.enter();
                        show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", None);
                    },
                );
            h.run();
            if clipped {
                assert!(h.query_by_label("Open Settings").is_none());
                assert!(h.query_by_label("Toggle Pressure AI").is_none());
            } else {
                let prefs = h.get_by_label("Open Settings").rect();
                let ai = h.get_by_label("Toggle Pressure AI").rect();
                assert_eq!(prefs.y_range(), ai.y_range());
                assert!(prefs.right() < ai.left());
            }
        }
    }
}

/// Settings is a cog, drawn from its artwork, centered in its button; the mix engineer's spark
/// and key are centered in theirs.
#[test]
fn the_title_actions_draw_a_cog_and_a_centered_key() {
    let mut h = Harness::builder().allow_missing_glyphs().with_size((640., 48.)).build_ui(|ui| {
        let bar = crate::kit::element::APPLICATION_BAR.enter();
        show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", None);
    });
    h.run();
    let (prefs, ai) = (h.get_by_label("Open Settings").rect(), h.get_by_label("Toggle Pressure AI").rect());
    let shapes = &h.output().shapes;
    let cog = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Rect(rect) if rect.brush.is_some() && rect.rect != prefs && prefs.contains_rect(rect.rect) => {
            Some(rect.rect)
        }
        _ => None,
    });
    let cog = cog.expect("the cog's artwork");
    assert_eq!(cog.width(), cog.height());
    assert!((cog.center() - prefs.center()).length() < 0.6, "{cog:?} in {prefs:?}");
    // By its points: with no theme in this window, a path in no color has no bounds.
    let spark = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Path(path) => Some(Rect::from_points(&path.points)).filter(|rect| ai.contains_rect(*rect)),
        _ => None,
    });
    let key = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == "F10" => Some(text.galley.rect.translate(text.pos.to_vec2())),
        _ => None,
    });
    let both = spark.expect("the spark").union(key.expect("the key"));
    assert!((both.center().x - ai.center().x).abs() < 2., "{both:?} in {ai:?}");
}

/// The window's buttons are in the bar only where Suhina draws the title bar (Windows); where
/// the system draws one, they are the system's.
#[test]
fn native_decorations_do_not_duplicate_window_buttons() {
    use crate::kit::platform::{self, Platform};
    for system in [Platform::Windows, Platform::MacOs, Platform::Linux] {
        platform::with(system, || {
            let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 28.0)).build_ui(|ui| {
                let bar = crate::kit::element::APPLICATION_BAR.enter();
                show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", None);
            });
            harness.run();
            assert!(harness.query_by_label("Open Settings").is_some());
            assert!(harness.query_by_label("Toggle Pressure AI").is_some());
            for label in ["Window Minimize", "Window Maximize", "Window Close"] {
                assert_eq!(
                    harness.query_by_label(label).is_some(),
                    system == Platform::Windows,
                    "{label} on {system:?}"
                );
            }
        });
    }
}

/// The bar's items lie in one CSS row (#1372): its padding moves them, `display: none` takes
/// one away, and the window's buttons stay whatever the sheet says.
#[test]
fn the_bar_s_items_follow_the_sheet() {
    let painted = |css: &str| {
        crate::kit::native_css::set_user_sheet(Some(css.into()));
        let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 28.0)).build_ui(|ui| {
            let _frame = crate::kit::native_css::frame(ui);
            let bar = crate::kit::element::APPLICATION_BAR.enter();
            let settings = ViewSettings {
                app_name_centered: false,
                bar_project_centered: false,
                bar_project_name: true,
                bar_project_timing: true,
                ..ViewSettings::default()
            };
            show(ui, &bar, settings, "Project", "120 BPM", None);
        });
        harness.run();
        harness.run();
        let texts: Vec<_> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos.x)),
                _ => None,
            })
            .collect();
        let close = harness.query_by_label("Window Close").is_some();
        crate::kit::native_css::set_user_sheet(None);
        (texts, close)
    };
    let x = |texts: &[(String, f32)], text: &str| texts.iter().find(|(t, _)| t.contains(text)).map(|(_, x)| *x);
    let (plain, _) = painted("");
    let (padded, _) = painted("application-bar { padding-left: 30px; }");
    assert_eq!(x(&padded, "Pressure").zip(x(&plain, "Pressure")).map(|(a, b)| a - b), Some(22.0));
    let (spaced, _) = painted("application-bar group { gap: 14px; }");
    // Each item after the first of a group: the project's name, then its timing.
    let gap = |texts: &[(String, f32)]| x(texts, "120 BPM").zip(x(texts, "Project")).map(|(a, b)| a - b);
    assert_eq!(gap(&spaced).zip(gap(&plain)).map(|(a, b)| a - b), Some(10.0));
    let (hidden, close) = painted("#project-name { display: none; } bar-item { display: none; }");
    assert!(x(&plain, "Project").is_some() && x(&hidden, "Project").is_none());
    assert_eq!(
        close,
        crate::kit::platform::current().draws_own_title_bar(),
        "the window's buttons are not the sheet's"
    );
}

/// The color the bar's text containing `text` is painted in, under `css`.
fn ink_of(css: &str, text: &str) -> Option<egui::Color32> {
    crate::kit::native_css::set_user_sheet(Some(css.into()));
    let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 28.0)).build_ui(|ui| {
        let _frame = crate::kit::native_css::frame(ui);
        let bar = crate::kit::element::APPLICATION_BAR.enter();
        let settings = ViewSettings { app_name_centered: false, ..ViewSettings::default() };
        show(ui, &bar, settings, "Project", "120 BPM", None);
    });
    harness.run();
    harness.run();
    let ink = harness.output().shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(shape) if shape.galley.text().contains(text) => {
            shape.galley.job.sections.first().map(|section| section.format.color)
        }
        _ => None,
    });
    crate::kit::native_css::set_user_sheet(None);
    ink
}

/// The items are painted in their group's scope: a rule through the group reaches them, and an
/// item's own `color` wins even when a rule gives the bar the same one.
#[test]
fn a_rule_through_a_group_reaches_its_items() {
    let red = egui::Color32::from_rgb(255, 0, 0);
    let plain = ink_of("", "Pressure").unwrap();
    assert_ne!(plain, red);
    assert_eq!(ink_of("#app-bar-start > bar-item { color: #ff0000; }", "Pressure"), Some(red));
    assert_eq!(ink_of("application-bar, #app-name { color: #ff0000; }", "Pressure"), Some(red));
}

/// The account's state is in words where there is room, in its name where there is not, and takes
/// no room from the buttons beside it.
#[test]
fn the_account_button_says_its_state_at_every_width() {
    use crate::app::start_panel::AccountState;
    for (state, busy, words) in [
        (AccountState::Offline, None, "Sign in"),
        (AccountState::Saved, None, "Saved sign-in"),
        (AccountState::Unverified, None, "Offline"),
        (AccountState::SignedIn, None, "Signed in"),
        (AccountState::SignedIn, Some("Uploading a new copy…"), "Uploading a new copy…"),
    ] {
        for (width, scale) in [(600., 1.), (640., 1.), (777., 1.25), (1440., 1.5)] {
            let pill = Pill { state, busy, hint: state.hint().into() };
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_pixels_per_point(scale)
                .with_size((width, 28.))
                .build_ui_state(
                    move |ui, clicked: &mut Clicked| {
                        let bar = crate::kit::element::APPLICATION_BAR.enter();
                        let now = show(ui, &bar, ViewSettings::default(), "Project", "120 BPM", Some(&pill));
                        clicked.account |= now.account;
                        clicked.settings |= now.settings;
                    },
                    Clicked::default(),
                );
            h.run();
            let name = format!("Pressure One account: {words}");
            let button = h.get_by_label(&name);
            let (account, prefs) = (button.rect(), h.get_by_label("Open Settings").rect());
            let feedback = h.get_by_label("Report a bug or idea").rect();
            assert!(feedback.left() >= 0. && feedback.right() <= account.left());
            assert_eq!(feedback.y_range(), prefs.y_range());
            assert!(account.left() >= 0. && account.right() <= prefs.left(), "{account:?} beside {prefs:?}");
            let text = h.output().shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == words => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            assert_eq!(text.is_some(), width >= PILL_WORDS, "{words} at {width}");
            assert!(text.is_none_or(|text| text.right() <= account.right()), "{words} is not cut at {width}");
            button.click();
            h.run();
            assert_eq!(*h.state(), Clicked { settings: false, account: true, feedback: false });
        }
    }
}

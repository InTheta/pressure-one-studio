// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

type Panel = (StartState, Option<StartChoice>);

fn panel(lists: Lists, size: Vec2) -> Harness<'static, Panel> {
    panel_with(lists, size, None)
}

fn panel_with(lists: Lists, size: Vec2, notice: Option<Notice>) -> Harness<'static, Panel> {
    panel_of(lists, size, notice, Extras::default())
}

fn panel_of(lists: Lists, size: Vec2, notice: Option<Notice>, extras: Extras) -> Harness<'static, Panel> {
    let audio = AudioSummary { device: "Speakers".into(), sample_rate: "48000 Hz".into(), buffer: "256".into() };
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    Harness::builder().allow_missing_glyphs().with_size(size).build_ui_state(
        move |ui, (state, chosen): &mut Panel| {
            let area = ui.max_rect();
            if let Some(choice) = show(ui, area, state, &lists, &audio, "0.26.0", notice.as_ref(), &extras, now) {
                *chosen = Some(choice);
            }
        },
        (StartState::default(), None),
    )
}

fn lists() -> Lists {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    Lists {
        recent: vec![PathBuf::from("songs/Night drive.suhina"), PathBuf::from("songs/Morning.suhina")],
        saved: vec![Some(now - Duration::from_secs(3 * 86_400)), None],
        templates: vec![PathBuf::from("templates/Beat.suhina")],
        templates_folder: "templates".into(),
        new_returns: true,
    }
}

#[test]
fn the_panel_makes_new_projects_and_opens_recent_ones() {
    let mut harness = panel(lists(), Vec2::new(900.0, 600.0));
    harness.run();
    harness.get_by_label("New project").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::NewBlank));
    harness.get_by_label("Open Night drive").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::Open("songs/Night drive.suhina".into())));
    harness.get_by_label("Open a project").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::Browse));
    harness.get_by_label("Audio settings").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::AudioSettings));
    // From a template shows the templates; one of them starts a new project.
    harness.get_by_label("From a template").click();
    harness.run();
    assert_eq!(harness.state().0.tab, Tab::Templates);
    harness.get_by_label("Start from Beat").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::NewFromTemplate("templates/Beat.suhina".into())));
    harness.get_by_label("Recent projects").click();
    harness.run();
    assert_eq!(harness.state().0.tab, Tab::Recent);
}

/// Two recent projects of the same name in different folders, and two templates of the same
/// name: each row opens its own (#1229).
#[test]
fn rows_of_the_same_name_open_their_own_project() {
    let lists = Lists {
        recent: vec![PathBuf::from("a/Song.suhina"), PathBuf::from("b/Song.suhina")],
        saved: vec![None, None],
        templates: vec![PathBuf::from("templates/Song.suhina"), PathBuf::from("templates/Song.als")],
        templates_folder: "templates".into(),
        new_returns: true,
    };
    let mut harness = panel(lists, Vec2::new(900.0, 600.0));
    harness.run();
    for (folder, path) in [("a", "a/Song.suhina"), ("b", "b/Song.suhina")] {
        harness.get_by_label(&format!("Open Song · {folder}")).click();
        harness.run();
        assert_eq!(harness.state().1, Some(StartChoice::Open(path.into())));
    }
    harness.get_by_label("Templates projects").click();
    harness.run();
    for (at, path) in [(0, "templates/Song.suhina"), (1, "templates/Song.als")] {
        let mut rows: Vec<_> = harness.query_all_by_label("Start from Song").collect();
        assert_eq!(rows.len(), 2);
        rows.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        rows[at].click();
        harness.run();
        assert_eq!(harness.state().1, Some(StartChoice::NewFromTemplate(path.into())));
    }
}

#[test]
fn search_finds_a_folder_and_filename_and_enter_opens_only_a_single_match() {
    let mut projects = lists();
    projects.recent = vec!["Sessions/Live/Song.suhina".into(), "Sessions/Demo/Song.suhina".into()];
    let mut h = panel(projects, Vec2::new(420., 520.));
    h.run();
    h.get_by_label("Search projects").click();
    h.run();
    h.get_by_label("Search projects").type_text("Song");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().1.is_none());
    h.get_by_label("Search projects").click();
    h.run();
    h.get_by_label("Search projects").type_text(" DEMO .suhina");
    h.run();
    assert!(h.query_by_label("Open Song · Live").is_none());
    assert!(h.query_by_label("Open Song · Demo").is_some());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().1, Some(StartChoice::Open("Sessions/Demo/Song.suhina".into())));
}

#[test]
fn a_newer_build_is_offered_under_the_actions() {
    let notice = Notice {
        text: "New nightly available: Suhina 0.0.1-nightly.20261018+c176a33".into(),
        button: Some("Download update now"),
        progress: None,
        error: false,
        page: Some("https://example.invalid/nightly".into()),
    };
    let mut harness = panel_with(lists(), Vec2::new(900.0, 600.0), Some(notice));
    harness.run();
    assert!(harness.query_by_label("Open Night drive").is_some());
    harness.get_by_label("Download update now").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::Update));
    harness.get_by_label("What's new in the new version").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::UpdatePage("https://example.invalid/nightly".into())));
}

#[test]
fn the_search_field_filters_the_list_by_name() {
    let mut harness = panel(lists(), Vec2::new(900.0, 600.0));
    harness.run();
    assert!(harness.query_by_label("Open Morning").is_some());
    harness.get_by_label("Search projects").click();
    harness.run();
    harness.get_by_label("Search projects").type_text("NIGHT");
    harness.run();
    assert!(harness.query_by_label("Open Night drive").is_some());
    assert!(harness.query_by_label("Open Morning").is_none());
}

#[test]
fn a_recent_project_is_taken_off_the_list_from_its_menu() {
    let mut harness = panel(lists(), Vec2::new(900.0, 600.0));
    harness.run();
    harness.get_by_label("Open Morning").click_secondary();
    harness.run();
    harness.get_by_label("Remove from list").click();
    harness.run();
    assert_eq!(harness.state().1, Some(StartChoice::Forget("songs/Morning.suhina".into())));
}

#[test]
fn the_panel_fits_a_narrow_window_and_lists_nothing_without_projects() {
    let mut harness = panel(Lists::default(), Vec2::new(420.0, 520.0));
    harness.run();
    assert!(harness.query_by_label("Audio settings").is_some(), "the audio card goes under the list");
    assert!(harness.query_by_label("New project").is_some());
}

#[test]
fn ages_read_in_words() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let before = |s: u64| ago(now, now - Duration::from_secs(s));
    assert_eq!(before(10), "Just now");
    assert_eq!(before(60), "A minute ago");
    assert_eq!(before(5 * 60), "5 minutes ago");
    assert_eq!(before(3600), "An hour ago");
    assert_eq!(before(5 * 3600), "5 hours ago");
    assert_eq!(before(30 * 3600), "Yesterday");
    assert_eq!(before(3 * 86_400), "3 days ago");
    assert_eq!(before(8 * 86_400), "Last week");
    assert_eq!(before(15 * 86_400), "2 weeks ago");
    assert_eq!(before(40 * 86_400), "Last month");
    assert_eq!(before(100 * 86_400), "3 months ago");
    assert_eq!(before(400 * 86_400), "Last year");
    assert_eq!(before(800 * 86_400), "2 years ago");
    // A file saved in the future (a clock set wrong) is just now.
    assert_eq!(ago(now, now + Duration::from_secs(100)), "Just now");
}

fn cloud(state: AccountState, rows: Option<Vec<CloudRow>>) -> Extras {
    let view = CloudView { state, busy: None, message: "", rows, usage: None };
    Extras { connections: true, first_run: false, cloud: Some(view) }
}

fn remote(id: &str, name: &str) -> CloudRow {
    CloudRow {
        key: CloudKey::Copy(id.into()),
        name: name.into(),
        note: "Desktop copy".into(),
        label: format!("Open {name}, desktop cloud copy {id}"),
    }
}

/// Once listed, cloud projects stand beside the local ones and are found by the same search; a
/// local and a cloud project of one name are not a single match for Enter.
#[test]
fn cloud_projects_stand_beside_the_local_ones() {
    let rows = vec![remote("1", "Night drive"), remote("2", "Phone sketch")];
    let mut h = panel_of(lists(), Vec2::new(900.0, 600.0), None, cloud(AccountState::SignedIn, Some(rows)));
    h.run();
    let local = h.get_by_label("Open Night drive").rect();
    let row = h.get_by_label("Open Night drive, desktop cloud copy 1").rect();
    assert_eq!(local.x_range(), row.x_range());
    h.get_by_label("Open Phone sketch, desktop cloud copy 2").click();
    h.run();
    assert_eq!(h.state().1, Some(StartChoice::OpenCloud(CloudKey::Copy("2".into()))));
    h.state_mut().1 = None;
    h.get_by_label("Search projects").click();
    h.run();
    h.get_by_label("Search projects").type_text("night");
    h.run();
    assert!(h.query_by_label("Open Phone sketch, desktop cloud copy 2").is_none());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().1, None);
}

#[test]
fn the_cloud_tab_checks_only_a_saved_sign_in_and_holds_its_rows_while_busy() {
    for (state, choice) in [(AccountState::Offline, None), (AccountState::Saved, Some(StartChoice::CheckCloud))] {
        let mut h = panel_of(lists(), Vec2::new(420.0, 520.0), None, cloud(state, None));
        h.run();
        h.get_by_label("Cloud projects").click();
        h.run();
        assert_eq!((h.state().0.tab, &h.state().1), (Tab::Cloud, &choice));
    }
    let mut extras = cloud(AccountState::SignedIn, Some(vec![remote("1", "Song")]));
    extras.cloud.as_mut().unwrap().busy = Some("Downloading and checking…");
    let mut h = panel_of(lists(), Vec2::new(900.0, 600.0), None, extras);
    h.run_steps(3);
    h.get_by_label("Open Song, desktop cloud copy 1").click();
    h.run_steps(3);
    assert_eq!(h.state().1, None);
}

#[test]
fn connections_are_offered_only_where_there_is_a_guide() {
    let mut h = panel(lists(), Vec2::new(900.0, 600.0));
    h.run();
    assert!(h.query_by_label("Open the setup guide").is_none());
    assert!(h.query_by_label("Cloud projects").is_none(), "no accounts in this build");
    let mut h = panel_of(lists(), Vec2::new(900.0, 600.0), None, cloud(AccountState::Offline, None));
    h.run();
    h.get_by_label("Open the setup guide").click();
    h.run();
    assert_eq!(h.state().1, Some(StartChoice::Connections));
}

/// A fresh install of any package shows the way to the optional stem model.
#[test]
fn stem_splitting_is_offered_on_the_start_page_of_every_build() {
    for extras in [Extras::default(), cloud(AccountState::Offline, None)] {
        let mut h = panel_of(lists(), Vec2::new(900.0, 600.0), None, extras);
        h.run();
        h.get_by_label("Set up stem splitting").click();
        h.run();
        assert_eq!(h.state().1, Some(StartChoice::StemModels));
    }
}

/// At a first start the two ways to begin come before everything else, and everything on the page
/// stays inside it and apart, at each width and scale: narrower than the app allows, and as short
/// as it allows.
#[test]
fn a_first_start_fits_every_width_and_scale() {
    for (width, height) in [(420.0, 640.0), (600.0, 640.0), (640.0, 330.0), (777.0, 640.0), (1440.0, 900.0)] {
        for scale in [1.0, 1.25, 1.5] {
            let mut extras = cloud(AccountState::Offline, None);
            extras.first_run = true;
            let mut h = panel_of(lists(), Vec2::new(width, height) * scale, None, extras);
            h.set_pixels_per_point(scale);
            h.run();
            // A scale set after the size divides it: the page is `width` points again.
            assert!((h.ctx.content_rect().size() - Vec2::new(width, height)).length() < 1.0);
            let at = format!("{width} × {height} pt at {scale}");
            let order = [
                "Hear some music first",
                "Six tracks, made on this computer. No account needed.",
                HEAR,
                OWN,
                "Open a project",
                "Open the setup guide",
                "Set up stem splitting",
                DROP_HINT,
                "Recent projects",
                "Audio settings",
            ];
            let rects: Vec<Rect> = order
                .iter()
                .map(|label| h.query_by_label(label).unwrap_or_else(|| panic!("{label} {at}")).rect())
                .collect();
            for (i, rect) in rects.iter().enumerate() {
                assert!(rect.left() >= 0.0 && rect.right() <= width && rect.bottom() <= height, "{} {at}", order[i]);
                for (j, other) in rects.iter().enumerate().skip(i + 1) {
                    assert!(!rect.shrink(0.5).intersects(other.shrink(0.5)), "{} over {} {at}", order[i], order[j]);
                }
            }
            let (demo, song) = (h.get_by_label(HEAR).rect(), h.get_by_label(OWN).rect());
            assert_eq!(demo.size(), song.size(), "{at}");
            assert!(demo.left() < song.left() || demo.top() < song.top(), "{at}");
            assert!(demo.bottom() <= h.get_by_label("Open a project").rect().top(), "{at}");
            assert!(h.query_by_label("New project").is_none(), "one way to start a song, not two");
            h.get_by_label("Open Night drive");
            for (label, choice) in [(HEAR, StartChoice::Demo), (OWN, StartChoice::FirstSong)] {
                h.get_by_label(label).click();
                h.run();
                assert_eq!(h.state().1, Some(choice), "{at}");
            }
        }
    }
}

/// Both buttons' words fit on the narrowest button the card gives them.
#[test]
fn the_first_start_buttons_words_are_not_cut() {
    let mut h = Harness::builder().build_ui(|ui| {
        for text in [HEAR, OWN] {
            let width = widgets::text_width(ui, text, theme::ui_font(theme::TEXT));
            assert!(width + 2.0 * PAD <= *WELCOME_BUTTON.start(), "{text}: {width}");
        }
    });
    h.run();
}

/// Templates are offered once there is one, and the two ways to begin never stand beside a third.
#[test]
fn templates_are_offered_only_when_there_are_some() {
    for (have, size) in [(false, 420.0), (true, 900.0)] {
        let mut mine = lists();
        if !have {
            mine.templates.clear();
        }
        let mut h = panel(mine, Vec2::new(size, 600.0));
        h.run();
        assert_eq!(h.query_by_label("From a template").is_some(), have);
        assert_eq!(h.query_by_label("Templates projects").is_some(), have);
        h.get_by_label("New project");
    }
}

// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::app::{App, ExportJob, Session};

#[test]
fn local_export_opens_without_identity_and_after_failure() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    assert!(app.account.pending.is_none());
    for reply in [json!({"state":"guest"}), json!({"error":"offline"}), json!({"error":"unverified"})] {
        app.account.apply(&reply);
        app.run_menu_item("menu.export", &egui::Context::default(), &mut vec![]);
        assert!(app.export_dialog.take().is_some());
        assert!(app.account.pending.is_none());
    }
}

#[test]
fn retry_preserves_the_saved_sign_in_and_codes_need_eight_digits() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut account = Account { open: true, ..Default::default() };
    account.apply(&json!({"state":"signed_in","email":"first@example.invalid"}));
    account.apply(&json!({"error":"unverified"}));
    let mut h = Harness::builder().allow_missing_glyphs().with_size((320., 600.)).build_ui_state(
        |ui, state: &mut Account| {
            let _frame = crate::kit::native_css::frame_with_motion(ui, false);
            let _ = state.draw(ui.ctx(), None);
        },
        account,
    );
    crate::kit::theme::install(&h.ctx);
    h.run();
    h.get_by_label("Retry sign-in check");
    h.get_by_label("Sign out");
    assert!(h.query_by_label("Web mixes…").is_none());
    h.state_mut().apply(&json!({"state":"guest"}));
    h.run();
    for label in ["Google (testers only)", "Create account", "Use password", "Forgot password?", "Continue offline"] {
        let rect = h.get_by_label(label).rect();
        assert!(rect.left() >= 0. && rect.right() <= 320. && rect.bottom() <= 600., "{label}: {rect:?}");
    }
    h.get_by_label("Email me a code").click();
    h.run();
    assert!(h.state().pending.is_none());
    h.state_mut().email = "guest@example.invalid".into();
    h.state_mut().apply(&json!({"state":"sent"}));
    for invalid in ["1234", "1234567x", "123456789"] {
        h.state_mut().code = invalid.into();
        h.run();
        h.get_by_label("Verify").click();
        h.run();
        assert!(h.state().pending.is_none());
    }
    h.state_mut().code = " 0000-1234 ".into();
    h.run();
    assert_eq!(h.state().code, "00001234");
    h.get_by_label("Change email or resend").click();
    h.run();
    assert!(h.state().code.is_empty() && !h.state().sent && h.state().pending.is_none());
}

#[test]
fn a_failed_session_check_still_writes_a_wave_file() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.account.apply(&json!({"error":"unverified"}));
    let dir = std::env::temp_dir().join(format!("pressure-offline-export-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("offline.wav");
    app.start_export(ExportJob {
        path: path.clone(),
        format: None,
        sample_rate: 48_000,
        bit_depth: None,
        normalize: false,
        dither: None,
        mp3_rate: None,
        overwrite: false,
    });
    app.export.as_ref().unwrap().recv().unwrap().unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(&bytes[8..12], b"WAVE");
    assert!(bytes.len() > 44);
    assert!(app.account.pending.is_none());
}

use egui_kittest::{Harness, kittest::Queryable};

fn window(app: App, size: (f32, f32)) -> Harness<'static, App> {
    let mut h = Harness::builder().allow_missing_glyphs().with_size(size).build_ui_state(
        |ui, app: &mut App| {
            let _frame = crate::kit::native_css::frame_with_motion(ui, false);
            app.draw_account(ui.ctx());
            if app.start_panel_open() && !app.account.open {
                app.start_panel(ui);
            }
        },
        app,
    );
    crate::kit::theme::install(&h.ctx);
    // A request under way repaints until it is answered.
    h.run_steps(3);
    h
}

/// What the last request asked of the worker, answered with `reply`.
fn answer(h: &mut Harness<'static, App>, reply: Value) -> Value {
    let (request, tx) = h.state_mut().account.wire.take().expect("a request");
    tx.send(reply).unwrap();
    h.run_steps(4);
    request
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(4);
}

fn copies() -> Value {
    json!({"state":"cloud_list","projects":[
            {"id":"a","name":"Switch It","bytes":44040192,"createdAt":"2026-12-29T10:00:00.000Z","sha256":"aa"},
            {"id":"b","name":"Switch It","bytes":2048,"createdAt":"2026-12-28T09:30:00Z","sha256":"bb"}],
            "quota":{"tier":"free","maxCopies":5,"maxBytes":1073741824u64,"maxProjectBytes":104857600,
                "usedBytes":44042240,"pendingBytes":0,"pendingCount":0}})
}

#[test]
fn a_first_start_asks_for_no_account_and_contacts_nothing() {
    for width in [420., 960.] {
        let mut app = App::new();
        app.engineer.studio_enabled = true;
        let mut h = window(app, (width, 640.));
        assert!(h.state().account.wire.is_none(), "no check before the user asks");
        assert_eq!(h.state().account_state(), AccountState::Offline);
        assert!(h.query_by_label("Sign in or create account").is_none(), "music first");
        press(&mut h, "Start my own song");
        assert!(h.state_mut().take_new_request().is_some());
        h.get_by_label("Play the demo song");
        h.state_mut().project_lists.recent.push("Song.p1proj".into());
        h.run_steps(4);
        assert!(h.query_by_label("Start my own song").is_none());
        assert!(h.query_by_label("Play the demo song").is_none());
        assert!(h.state().account.wire.is_none());
        let kept = crate::settings::Settings::from_text(&h.state().settings.to_text()).0;
        assert!(kept.studio_guide_seen && !kept.cloud_signed_in, "it is not asked again");
        // The way to an account stays in sight.
        press(&mut h, "Cloud projects");
        press(&mut h, "Sign in or create account");
        assert!(h.state().account.open);
        assert_eq!(answer(&mut h, json!({"state":"guest"})), json!({"op":"account","action":"status"}));
        h.get_by_label("Email me a code");
    }
}

#[test]
fn a_remembered_sign_in_is_checked_only_on_request_then_lists_and_opens_a_copy_in_a_new_tab() {
    let mut app = App::new();
    app.settings.cloud_signed_in = true;
    app.settings.cloud_choice_made = true;
    let mut h = window(app, (960., 640.));
    assert_eq!(h.state().account_state(), AccountState::Saved);
    assert!(h.state().account.wire.is_none());
    press(&mut h, "Cloud projects");
    let who = json!({"state":"signed_in","email":"test@example.invalid"});
    assert_eq!(answer(&mut h, who)["action"], "status");
    assert_eq!(answer(&mut h, copies())["action"], "cloud_list");
    let mixes = json!({"state":"mix_list","mixes":[{"name":"Phone","slot":2,"revision":"r","tracks":[{"name":"x"}]}]});
    assert_eq!(answer(&mut h, mixes)["action"], "mix_list");
    assert_eq!(h.state().account_state(), AccountState::SignedIn);
    h.get_by_label("Open Phone, web mix in slot 3, 1 track");
    // Copies of one name are told apart by their date.
    press(&mut h, "Open Switch It, desktop cloud copy, 2026-12-28 09:30:00 UTC, 2 KiB");
    assert!(h.state().open_request.is_none(), "not before it is verified");
    h.get_by_label("Free · 2 of 5 copies · 43 MiB of 1 GiB used");
    let path = std::env::temp_dir().join("Restored.p1proj");
    let request = answer(&mut h, json!({"state":"cloud_restored","path":path}));
    assert_eq!((&request["action"], &request["id"]), (&json!("cloud_restore"), &json!("b")));
    assert_eq!((&request["sha256"], &request["bytes"]), (&json!("bb"), &json!(2048)));
    assert!(matches!(&h.state().open_request, Some((file, OpenAs::NewTab)) if *file == path));
}

#[test]
fn a_failed_copy_opens_nothing_and_a_later_download_is_not_opened_for_it() {
    let mut h = window(App::new(), (960., 640.));
    let account = &mut h.state_mut().account;
    account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
    account.apply(&copies());
    account.open_cloud(&CloudKey::Copy("a".into()));
    assert_eq!(answer(&mut h, json!({"error":"digest"}))["id"], "a");
    assert!(h.state().open_request.is_none() && h.state().account.ready.is_none());
    let path = std::env::temp_dir().join("Restored.suhina");
    h.state_mut().account.receive(json!({"state":"cloud_restored","path":path}));
    assert!(h.state().account.ready.is_none());
    // A key the list no longer has asks for nothing.
    h.state_mut().account.open_cloud(&CloudKey::Copy("gone".into()));
    assert!(h.state().account.wire.is_none());
}

#[test]
fn an_opened_copy_waits_for_the_dialog_over_the_active_project() {
    let mut app = App::new();
    app.about_open = true;
    let path = std::env::temp_dir().join("Restored.suhina");
    app.account.ready = Some(path.clone());
    let mut h = window(app, (960., 640.));
    assert!(h.state().open_request.is_none());
    h.state_mut().about_open = false;
    h.run_steps(2);
    assert!(matches!(&h.state().open_request, Some((file, OpenAs::NewTab)) if *file == path));
}

#[test]
fn save_to_cloud_signs_in_saves_here_and_uploads_only_after_review() {
    let dir = std::env::temp_dir().join(format!("pressure-save-cloud-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Song.suhina");
    let mut session = Session::new(crate::demo::demo_project());
    session.save(&file, false).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    app.projects.execute("transport.setTempo", &json!({"bpm":97})).unwrap();
    app.run_menu_item("menu.saveCloud", &egui::Context::default(), &mut vec![]);
    let mut h = window(app, (420., 700.));
    assert!(h.state().account.open);
    assert_eq!(answer(&mut h, json!({"state":"guest"}))["action"], "status");
    h.get_by_label("Email me a code");
    h.state_mut().account.start("verify");
    answer(&mut h, json!({"state":"signed_in","email":"test@example.invalid"}));
    assert_eq!(answer(&mut h, copies())["action"], "cloud_list");
    h.get_by_label("Free · 2 of 5 copies · 43 MiB of 1 GiB used");
    // Unsaved edits: nothing to upload until this computer has them.
    assert!(h.query_by_label("Save to Cloud").is_none());
    press(&mut h, "Save on this computer…");
    assert!(!h.state().projects.get(h.state().projects.active().unwrap()).unwrap().has_unsaved_changes());
    assert!(h.state().account.wire.is_none(), "saving here uploads nothing");
    h.get_by_label("One project can be up to 100 MiB.");
    press(&mut h, "Save to Cloud");
    let request = answer(&mut h, json!({"error":"external_media"}));
    assert_eq!((&request["action"], &request["path"]), (&json!("cloud_save"), &json!(file)));
    h.get_by_label("Collect and save…");
    assert!(h.query_by_label("Save to Cloud").is_none(), "an approval is good for one upload");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_cancelled_local_save_does_not_come_back_to_the_cloud() {
    let mut app = App::new();
    app.set_session(Session::new(crate::demo::demo_project()), &[]);
    app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
    app.save_to_cloud();
    let mut h = window(app, (420., 700.));
    answer(&mut h, json!({"state":"cloud_list","projects":[]}));
    press(&mut h, "Save on this computer…");
    assert!(h.state().save_prompt.is_some() && !h.state().account.open, "the save prompt has the window");
    h.state_mut().save_prompt = None;
    h.run_steps(2);
    assert!(!h.state().account.open && h.state().account.resume.is_none());
    assert!(h.state().account.wire.is_none());
}

#[test]
fn closing_keeps_the_sign_in_and_drops_codes_and_approvals() {
    let mut account = Account { open: true, saving: true, ..Default::default() };
    account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
    account.apply(&copies());
    account.code = "12345678".into();
    account.close();
    assert_eq!(account.state(false), AccountState::SignedIn);
    assert!(account.cloud.rows().is_some_and(|rows| rows.len() == 2));
    assert!(account.code.is_empty() && !account.saving && !account.open);
    account.apply(&json!({"error":"expired"}));
    assert_eq!((account.state(false), account.known), (AccountState::Offline, Some(false)));
    assert!(account.cloud.rows().is_none());
    account.apply(&json!({"error":"unverified"}));
    assert_eq!(account.state(true), AccountState::Unverified);
}

/// Renders the start panel and the account window to `target/ui-snapshots`, with made-up
/// projects and a reserved address.
#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_account_views() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&folder).unwrap();
    let song = std::env::temp_dir().join(format!("pressure-render-{}.p1proj", std::process::id()));
    for (width, height) in [(600., 640.), (1280., 800.)] {
        for view in ["welcome", "recent", "cloud", "save", "sign-in"] {
            let mut app = App::new();
            app.engineer.studio_enabled = true;
            app.set_project_lists(vec!["C:/Music/Projects/Night drive.p1proj".into()], Vec::new());
            if matches!(view, "recent" | "cloud" | "save") {
                app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
                app.account.apply(&copies());
                app.account.apply(&json!({"state":"mix_list","mixes":[
                        {"name":"Phone sketch","slot":2,"revision":"r","tracks":[{"name":"x"},{"name":"y"}]}]}));
            }
            match view {
                "cloud" => app.start.tab = crate::app::start_panel::Tab::Cloud,
                "save" => {
                    let mut session = Session::new(crate::demo::demo_project());
                    session.save(&song, false).unwrap();
                    app.set_session(session, &[]);
                    app.save_to_cloud();
                }
                "sign-in" => {
                    app.account.open = true;
                    app.account.known = Some(false);
                }
                _ => {}
            }
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_size((width, height))
                .with_pixels_per_point(1.25)
                .wgpu()
                .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
            crate::kit::theme::install(&h.ctx);
            h.run_steps(12);
            h.render().unwrap().save(folder.join(format!("account-{view}-{width}.png"))).unwrap();
        }
    }
    std::fs::remove_file(song).unwrap();
}

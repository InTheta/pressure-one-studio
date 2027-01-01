// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn approval_cannot_follow_a_tab_change_or_unsaved_edit() {
    let path = std::env::temp_dir().join("fixture.suhina");
    let mut cloud = Cloud::default();
    for next in [None, Some((ProjectId(2), path.as_path()))] {
        cloud.review = Some((ProjectId(1), path.clone()));
        assert!(cloud.reviewed(Some((ProjectId(1), &path))));
        assert!(!cloud.reviewed(next));
        assert!(cloud.review.is_none());
    }
}

#[test]
fn copies_are_bound_to_the_session_and_cleared_on_expiry() {
    let mut account = Account::default();
    account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
    assert_eq!(
        account.cloud_request("cloud_list"),
        json!({"op":"account","action":"cloud_list","email":"test@example.invalid"})
    );
    account.apply(&json!({"state":"cloud_list","projects":[{"id":"one"}]}));
    assert_eq!(account.cloud.projects.as_ref().unwrap().len(), 1);
    account.apply(&json!({"error":"changed_account"}));
    assert!(account.cloud.projects.is_none() && account.email.is_empty() && !account.session);
}

#[test]
fn download_is_never_automatically_opened() {
    let mut app = App::new();
    for file in ["relative.suhina", "wrong.zip"] {
        app.account.apply(&json!({"state":"cloud_restored","path":file}));
        assert!(app.account.cloud.downloaded.is_none());
    }
    let path = std::env::temp_dir().join("fixture.suhina");
    app.account.apply(&json!({"state":"cloud_restored","path":path}));
    assert_eq!(app.account.cloud.downloaded, Some(path.clone()));
    assert!(app.open_request.is_none());

    use egui_kittest::{Harness, kittest::Queryable};
    for width in [360., 960.] {
        let mut app = App::new();
        app.account.open = true;
        app.account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
        app.account.apply(&json!({"state":"cloud_restored","path":path}));
        let mut h = Harness::builder().allow_missing_glyphs().with_size((width, 600.)).build_ui_state(
            |ui, app: &mut App| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                app.draw_account(ui.ctx());
            },
            app,
        );
        crate::kit::theme::install(&h.ctx);
        h.run();
        assert!(h.state().open_request.is_none());
        h.get_by_label("Open in new tab").click();
        h.run();
        assert!(matches!(&h.state().open_request,Some((file,OpenAs::NewTab)) if file == &path));
        assert!(!h.state().account.open);
    }
}

#[test]
fn a_quota_is_optional_and_a_missing_number_is_never_called_unlimited() {
    let list = |quota: Value| {
        let mut cloud = Cloud::default();
        cloud.apply(&json!({"state":"cloud_list","projects":[{"id":"one"}],"quota":quota}), &mut "");
        cloud
    };
    assert_eq!(list(Value::Null).usage(), None);
    assert!(!list(Value::Null).full());
    for (quota, words, full) in [
        (json!({}), "1 copy", false),
        (json!({"maxCopies":1}), "1 of 1 copies", true),
        (json!({"usedBytes":2048}), "1 copy · 2 KiB used", false),
        (json!({"tier":"pro","usedBytes":1048576,"maxBytes":1048576}), "Pro · 1 copy · 1 MiB of 1 MiB used", true),
        (
            json!({"maxCopies":2,"usedBytes":0,"maxBytes":1610612736u64,"pendingCount":1,"pendingBytes":1024}),
            "1 of 2 copies · 0 KiB of 1.5 GiB used · 1 unfinished (1 KiB held)",
            true,
        ),
        (json!({"maxCopies":"many","usedBytes":-1,"tier":""}), "1 copy", false),
    ] {
        let cloud = list(quota.clone());
        assert_eq!(cloud.usage().as_deref(), Some(words), "{quota}");
        assert_eq!(cloud.full(), full, "{quota}");
    }
}

#[test]
fn both_project_extensions_can_be_copied_and_restored() {
    for (name, ok) in [("a.p1proj", true), ("a.suhina", true), ("a.P1PROJ", true), ("a.p1copy", false), ("a", false)] {
        assert_eq!(native(&std::env::temp_dir().join(name)), ok, "{name}");
    }
}

#[test]
fn deleting_is_separate_from_download_and_bound_to_the_signed_in_list() {
    use egui_kittest::{Harness, kittest::Queryable};
    let id = "1234567890abcdef12345678";
    let list = json!({"state":"cloud_list","quota":{"maxCopies":1},"projects":[
        {"id":id,"name":"Demo","createdAt":"2026-01-01T00:00:00Z","bytes":12,"sha256":"hash"}
    ]});
    let mut account = Account::default();
    account.apply(&json!({"state":"signed_in","email":"test@example.invalid"}));
    account.apply(&list);
    assert!(account.cloud.full());
    let mut h = Harness::builder().allow_missing_glyphs().with_size((390., 850.)).build_ui_state(
        |ui, state: &mut Account| {
            let _frame = crate::kit::native_css::frame_with_motion(ui, false);
            let _ = state.cloud_panel(ui, None);
        },
        account,
    );
    crate::kit::theme::install(&h.ctx);
    let delete = "Delete Demo from 2026-01-01 00:00:00 UTC";
    h.run();
    for action in ["Cancel", "Download first", "Delete permanently"] {
        h.get_by_label(delete).click();
        h.run();
        assert!(h.state().wire.is_none());
        h.get_by_label(action).click();
        h.run();
        if action == "Cancel" {
            assert!(h.state().wire.is_none());
            continue;
        }
        let (request, _) = h.state_mut().wire.take().unwrap();
        assert_eq!(request["email"], "test@example.invalid");
        assert_eq!(request["id"], id);
        if action == "Download first" {
            assert_eq!(request["action"], "cloud_restore");
            assert!(!h.state().open_after);
            h.state_mut().pending = None;
        } else {
            assert_eq!(request["action"], "cloud_delete");
            assert_eq!(request["confirmed"], true);
            assert!(h.state().cloud.projects.is_none());
        }
    }
    let account = h.state_mut();
    account.apply(&json!({"state":"cloud_deleted","projects":[],"quota":{"maxCopies":1}}));
    assert!(!account.cloud.full());
    account.apply(&list);
    account.cloud.deleting = Some(id.into());
    account.apply(&json!({"state":"signed_in","email":"other@example.invalid"}));
    assert!(account.cloud.deleting.is_none());
    assert!(account.cloud.projects.is_none());
}

#[test]
fn missing_plugins_pause_open_and_keep_the_verified_mix_offer() {
    let mut app = App::new();
    let a = &mut app.account;
    a.apply(&json!({"state":"signed_in","email":"me@example.invalid"}));
    a.apply(&json!({"state":"cloud_list","projects":[{"id":"copy","mix":{"sha256":"mix","bytes":42}}]}));
    a.restore("copy", true);
    a.pending = None;
    a.receive(json!({"state":"cloud_restored","path":std::env::temp_dir().join("fixture.p1proj"),"missingPlugins":"Missing plug-ins: Delay"}));
    assert!(a.ready.is_none() && a.open);
    assert!(a.cloud.missing.contains("Delay"));
    assert_eq!(a.cloud.listen.as_ref().unwrap()["mix"]["sha256"], "mix");
    a.apply(&json!({"error":"changed_account"}));
    assert!(a.cloud.listen.is_none() && a.cloud.downloaded.is_none());
}

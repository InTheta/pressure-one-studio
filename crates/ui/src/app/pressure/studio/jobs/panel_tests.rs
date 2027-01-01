// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

fn panel(job: Value) -> Harness<'static, Studio> {
    let mut s = Studio { prompt: "Quiet piano".into(), ..Studio::default() };
    if job["provider"] == "lyria" {
        s.jobs.suno = false;
    }
    s.jobs.current = Some(job);
    Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(246., 1900.))
        .build_ui_state(|ui, studio: &mut Studio| studio.job_panel(ui), s)
}

#[test]
fn composing_skips_request_snapshots_but_edits_still_invalidate_review() {
    let mut studio = Studio::default();
    assert!(studio.reviewed_request().is_none());
    for state in ["complete", "running", "unknown", "cancelled"] {
        studio.jobs.current = Some(json!({"state":state}));
        assert!(studio.reviewed_request().is_none());
    }
    for state in ["draft", "confirmed"] {
        let mut h = panel(json!({"id":"job","state":state,"provider":"lyria","prompt":"Quiet piano"}));
        h.run();
        assert!(h.state().reviewed_request().is_some());
        h.get_by_label("Music prompt").click();
        h.get_by_label("Music prompt").type_text("x");
        h.run();
        assert!(h.state().jobs.current.is_none());
    }
    studio.jobs.current = None;
    studio.confirmed = true;
    assert!(studio.reviewed_request().is_some());
}

/// Opens the menu of `button` and picks `item`.
fn from_menu(h: &mut Harness<'static, Studio>, button: &str, item: &str) {
    h.get_by_label(button).click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn account() -> Value {
    json!({"message":"Pro · 2400 credits · 20 downloads","credits":2400,"downloads":20,
        "features":["generate.simple","generate.custom","generate.extend","controls.advanced","voices"],
        "tools":["audio-create","audio-full-song","audio-listen","audio-listen-wait","audio-analysis",
            "audio-lyrics-alignment","voices-list","workspaces-list","custom-models-list","sounds-create"],
        "allowed_models":["model-a","model-b"]})
}

#[test]
fn narrow_create_panel_uses_native_controls_and_stages_without_a_worker() {
    let mut h = panel(Value::Null);
    assert!(matches!(h.state().page, Page::Agents));
    h.state_mut().jobs.current = None;
    h.state_mut().set_destination(Some((1, 1)), "Project");
    h.state_mut().create_from_browser("song-1", "Same title", "create").unwrap();
    h.run();
    let labels = ["Mode: Simple", "Mode: Advanced", "Audio", "Voice", "Inspo", "Weirdness: Auto", "Select workspace"];
    for label in labels.into_iter().chain(["Save draft", "Save preset", "Create song", "Upload audio…", "Visuals"]) {
        assert!(h.get_by_label(label).rect().right() <= 246., "{label}");
    }
    h.get_by_label("Mode: Advanced").click();
    h.run();
    assert_eq!(h.state().editor_request()["mode"], "custom");
    assert!(h.state().editor_request()["suno"].get("reference_audio_ids").is_none());
    assert!(h.get_by_label("Inspo").accesskit_node().is_disabled());
    h.get_by_label("Mode: Simple").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"]["reference_audio_ids"], json!(["song-1"]));
    assert!(!h.state().jobs.busy());
}

#[test]
fn remix_forms_share_the_reference_but_keep_lyrics_and_media_separate() {
    let mut h = panel(Value::Null);
    h.state_mut()
        .edit_draft(
            &json!({
                "provider":"suno","suno":{"description":"Change the ending","reference_audio_ids":["first","second"]}
            }),
            false,
        )
        .unwrap();
    h.run();
    let simple = h.state().editor_request();
    for (name, op) in [
        ("Mashup", "mashup"),
        ("Cover", "cover"),
        ("Extend", "extend"),
        ("Join full song · free", "full_song"),
        ("Split stems · paid", "split"),
    ] {
        from_menu(&mut h, "Audio", name);
        let p = h.state().editor_request();
        assert_eq!(p["operation"], op);
        assert_eq!(p["audio_id"], "first");
        match op {
            "mashup" => assert_eq!(p["suno"]["additional_audio_id"], "second"),
            "extend" => assert_eq!(p["suno"]["continue_at"], 0.4),
            "split" => assert_eq!(p["suno"], json!({"mode":"two"})),
            _ => assert_eq!(p["suno"], json!({})),
        }
    }
    for (name, op) in [("Speech", "speech"), ("Visuals", "video"), ("Sounds", "sounds")] {
        h.get_by_label(name).click();
        h.run();
        let p = h.state().editor_request();
        assert_eq!(p["operation"], op);
        assert!(p.get("audio_id").is_none());
        assert_eq!(p["suno"], json!({}));
    }
    h.get_by_label("Songs").click();
    h.run();
    from_menu(&mut h, "Audio", "Upload a file…");
    assert_eq!(h.state().editor_request()["operation"], "upload");
    assert!(h.query_by_label("Save draft").is_none());
    h.get_by_label("New song").click();
    h.run();
    assert_eq!(h.state().editor_request(), simple);
    assert!(!h.state().jobs.busy());
}

#[test]
fn sliders_preserve_zero_until_reset_and_respect_the_cached_grant() {
    let mut h = panel(Value::Null);
    h.state_mut()
        .edit_draft(
            &json!({
                "provider":"suno","suno":{"description":"Verse","controls":{"style_influence":0}}
            }),
            false,
        )
        .unwrap();
    h.run();
    assert_eq!(h.state().editor_request()["suno"]["controls"], json!({"style_influence":0}));
    h.get_by_label("Set Style Influence to Auto").click();
    h.run();
    assert!(h.state().editor_request()["suno"].get("controls").is_none());
    h.get_by_label("Weirdness: Auto").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"]["controls"], json!({"weirdness":0.5}));
    h.state_mut().jobs.account = json!({"features":["generate.simple"],"tools":["audio-create"]});
    h.run();
    assert!(h.get_by_label("Style Influence: Auto").accesskit_node().is_disabled());
    assert!(h.state().unsupported().is_some());
    h.get_by_label("Set Weirdness to Auto").click();
    h.run();
    assert!(h.state().unsupported().is_none());
}

#[test]
fn styles_and_lyrics_take_chips_and_project_facts_only_when_clicked() {
    let mut h = panel(Value::Null);
    let mut project = crate::demo::demo_project();
    project.transport.tempo_bpm = 122.;
    h.state_mut().context = Some(Context::read(&project, &[]));
    h.state_mut().edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"lyrics":"One"}}), false).unwrap();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({"lyrics":"One"}), "facts are offered, not added");
    for label in ["From project: 122 BPM", "Style: ambient", "Add Chorus section"] {
        assert!(h.get_by_label(label).rect().right() <= 246., "{label}");
        h.get_by_label(label).click();
        h.run();
    }
    assert_eq!(h.state().editor_request()["suno"], json!({"lyrics":"One\n\n[Chorus]\n","style":"122 BPM, ambient"}));
    h.get_by_label("Style: ambient").click();
    h.run();
    h.get_by_label("Clear lyrics").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({"style":"122 BPM"}));
    h.get_by_label("Styles section").click();
    h.run();
    assert!(h.query_by_label("Style: ambient").is_none(), "a folded card keeps its text");
    assert_eq!(h.state().editor_request()["suno"], json!({"style":"122 BPM"}));
}

#[test]
fn suno_song_version_reaches_the_generation_request() {
    let mut h = panel(Value::Null);
    h.state_mut().edit_draft(&json!({"provider":"suno","suno":{"description":"Rain"}}), false).unwrap();
    h.state_mut().jobs.account = account();
    h.state_mut().jobs.account["allowed_models"] = json!(["v6-mini", "v6", "v6-wild", "v6.1", "v6.1-wild"]);
    h.run();
    from_menu(&mut h, "Model Suno default", "v6.1");
    assert_eq!(h.state().editor_request()["suno"]["model"], "v6.1");
    from_menu(&mut h, "Model v6.1", "Suno default");
    assert!(h.state().editor_request()["suno"].get("model").is_none());
}

#[test]
fn models_come_from_the_account_and_one_replaces_the_other() {
    let mut h = panel(Value::Null);
    h.state_mut().edit_draft(&json!({"provider":"suno","suno":{"description":"Rain"}}), false).unwrap();
    h.run();
    h.get_by_label("Model Suno default").click();
    h.run();
    h.get_by_label("Check Suno for models…");
    assert!(h.query_by_label("model-a").is_none());
    h.key_press(egui::Key::Escape);
    h.state_mut().jobs.account = account();
    h.run();
    from_menu(&mut h, "Model Suno default", "model-b");
    assert_eq!(h.state().editor_request()["suno"]["model"], "model-b");
    h.state_mut().jobs.picker =
        json!({"request":{"action":"models"},"songs":[{"id":"mine","title":"My model","can_use":true}]});
    h.run();
    h.get_by_label("My model").click();
    h.run();
    let p = h.state().editor_request();
    assert_eq!(p["suno"]["custom_model_id"], "mine");
    assert!(p["suno"].get("model").is_none());
    h.get_by_label("Model My model");
    assert!(!h.state().jobs.busy());
}

#[test]
fn a_draft_is_applied_only_by_its_button_and_invalidates_the_review() {
    let mut h = panel(Value::Null);
    h.state_mut().set_destination(Some((1, 1)), "Project");
    h.state_mut().draft_job(&json!({"provider":"suno","mode":"custom","suno":{"style":"folk"}})).unwrap();
    h.run();
    h.get_by_label("Improve style…").click();
    h.run();
    h.get_by_label("Draft with OpenRouter");
    assert!(h.query_by_label("Writing model ID").is_none(), "a worker that lists no models takes none");
    assert!(!h.get_by_label("Draft style with OpenRouter").accesskit_node().is_disabled(), "the form filled the brief");
    h.state_mut().jobs.writing.observe(&json!({"writing":{"providers":["Codex","OpenRouter"],"models":true}}));
    h.run();
    from_menu(&mut h, "Draft with OpenRouter", "Codex");
    assert!(h.query_by_label("Writing model ID").is_none());
    h.get_by_label("Writing brief").click();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.key_press(egui::Key::Backspace);
    h.run();
    assert!(h.get_by_label("Draft style with Codex").accesskit_node().is_disabled());
    h.get_by_label("Fill from the form").click();
    h.run();
    assert!(!h.get_by_label("Draft style with Codex").accesskit_node().is_disabled());
    assert!(h.state().jobs.current.is_some(), "a brief is not part of the song");
    h.state_mut().jobs.writing.receive_for_test("style", "slow folk, nylon guitar");
    h.run();
    assert_eq!(h.state().editor_request()["suno"]["style"], "folk");
    h.get_by_label("Replace style").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"]["style"], "slow folk, nylon guitar");
    assert!(h.state().jobs.current.is_none());
    assert!(!h.state().jobs.busy());
}

#[test]
fn a_question_about_a_song_changes_the_style_only_when_used() {
    let mut h = panel(Value::Null);
    h.state_mut().set_destination(Some((1, 1)), "Project");
    h.state_mut().create_from_browser("song-1", "Night drive", "cover").unwrap();
    h.state_mut().jobs.account = account();
    h.run();
    h.get_by_label("Learn from a Suno song").click();
    h.run();
    h.get_by_label("Song · Night drive");
    for label in ["Read analysis", "Read sung words", "Ask Suno"] {
        assert!(!h.get_by_label(label).accesskit_node().is_disabled(), "{label}");
        assert!(h.get_by_label(label).rect().right() <= 246., "{label}");
    }
    assert!(h.query_by_label("Check for the answer").is_none());
    let s = h.state_mut();
    s.jobs.insight.begin("listen", &json!({"audio_id":"song-1"}));
    s.finish_job("suno_listen", json!({"ok":true,"status":"processing","listen_id":"q1"})).unwrap();
    h.run();
    h.get_by_label("Check for the answer");
    let answer = json!({"ok":true,"status":"complete","listen_id":"q1","answer":"warm house, 124 BPM"});
    h.state_mut().finish_job("suno_listen_wait", answer).unwrap();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({}));
    h.get_by_label("Use answer as style").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({"style":"warm house, 124 BPM"}));
    h.state_mut().jobs.account["tools"] = json!(["audio-covers-create"]);
    h.run();
    assert!(h.get_by_label("Ask Suno").accesskit_node().is_disabled());
    assert!(!h.state().jobs.busy());
}

#[test]
fn a_refused_question_is_not_waited_for() {
    let mut s = Studio::default();
    s.jobs.insight.begin("listen", &json!({"audio_id":"song-1"}));
    s.finish_job("suno_listen", json!({"ok":true,"status":"processing","listen_id":"q1"})).unwrap();
    let refused = json!({"ok":false,"status":"error","message":"Suno could not answer this question."});
    assert!(s.finish_job("suno_listen_wait", refused).is_err());
    assert!(!s.jobs.insight.waiting());
}

#[test]
fn sounds_match_the_project_on_request_and_say_what_they_need() {
    let mut h = panel(Value::Null);
    let mut project = crate::demo::demo_project();
    project.transport.tempo_bpm = 127.6;
    project.default_scale = suhina_engine::model::Scale::new(6, suhina_engine::model::ScaleMode::Minor);
    h.state_mut().context = Some(Context::read(&project, &[]));
    h.state_mut()
        .edit_draft(&json!({"provider":"suno","operation":"sounds","suno":{"description":"Rain loop"}}), false)
        .unwrap();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({"description":"Rain loop"}));
    h.get_by_label("Match project · 128 BPM · F#m").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({"description":"Rain loop","tempo":128,"key":"F#m"}));
    assert!(h.query_by_label("Match project · 128 BPM · F#m").is_none());
    from_menu(&mut h, "Key F#m", "Any key");
    assert!(h.state().editor_request()["suno"].get("key").is_none());
    h.state_mut().jobs.account = json!({"features":["generate.simple"],"tools":["audio-create"]});
    h.run();
    assert!(h.state().unsupported().unwrap().contains("Pro or Premier"));
    assert!(h.get_by_label("Create sound").accesskit_node().is_disabled());
}

#[test]
fn joining_a_full_song_is_free_and_needs_the_extend_grant() {
    let mut s = Studio::default();
    s.set_destination(Some((1, 1)), "Project");
    let p = json!({"provider":"suno","operation":"full_song","mode":"custom","audio_id":"song-1","suno":{}});
    s.edit_draft(&p, false).unwrap();
    assert_eq!(s.editor_request(), p);
    s.jobs.account = account();
    assert!(s.unsupported().is_none());
    s.draft_job(&p).unwrap();
    let mut j = s.jobs.current.clone().unwrap();
    assert_eq!(j["paid"], false);
    j["accept_cost"] = json!(true);
    assert!(s.change_job("studio.generationConfirm", &j).is_err());
    j["accept_cost"] = json!(false);
    s.change_job("studio.generationConfirm", &j).unwrap();
    s.jobs.account["features"] = json!([]);
    assert!(s.unsupported().is_some());
}

#[test]
fn a_wide_panel_puts_the_cards_side_by_side() {
    let mut s = Studio::default();
    s.edit_draft(&json!({"provider":"suno","mode":"custom","suno":{}}), false).unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100., 420.))
        .build_ui_state(|ui, studio: &mut Studio| studio.job_panel(ui), s);
    h.run();
    let cards = ["Lyrics section", "Styles section", "More options section"].map(|name| h.get_by_label(name).rect());
    for pair in cards.windows(2) {
        assert!(pair[0].right() < pair[1].left());
        assert_eq!(pair[0].top(), pair[1].top());
    }
    // The way to the review and the sliders need no scrolling.
    for label in ["Create song", "Weirdness: Auto"] {
        assert!(h.get_by_label(label).rect().bottom() <= 420., "{label}");
    }
}

#[test]
fn video_draft_requires_a_quote_before_showing_cost_consent() {
    let mut h = panel(Value::Null);
    h.state_mut()
        .draft_job(&json!({
            "provider":"suno","operation":"video","mode":"custom","suno":{"prompt":"Rain on glass"}
        }))
        .unwrap();
    h.run();
    assert!(h.query_by_label("Request video quote").is_some());
    assert!(h.query_by_label("Accept one paid request").is_none());
    assert!(h.get_by_label("Confirm draft").accesskit_node().is_disabled());
    assert!(!h.state().jobs.busy());
}

#[test]
fn accepting_cost_unlocks_only_confirmation() {
    let mut h = panel(json!({"id":"test","state":"draft","prompt":"Quiet piano","provider":"lyria",
            "review":"ab1234","paid":true,"credit_impact":"Paid request","destination":"Local takes"}));
    h.run();
    assert!(h.get_by_label("Confirm draft").accesskit_node().is_disabled());
    h.get_by_label("Accept one paid request").click();
    h.run();
    assert!(!h.get_by_label("Confirm draft").accesskit_node().is_disabled());
    assert!(h.query_by_label("Submit paid request").is_none());
    assert!(h.get_by_label("Load latest MCP draft").rect().right() <= 246.);
    assert!(!h.state().jobs.busy());
}

#[test]
fn cancelled_jobs_keep_status_for_sent_or_unclassified_receipts() {
    for (message, status) in [
        ("Cancelled before submission.", false),
        ("Local publication cancelled. Provider charges may still apply.", true),
        ("Cancelled", true),
    ] {
        let mut h = panel(json!({"id":"job","state":"cancelled","provider":"suno","message":message}));
        h.run();
        assert_eq!(h.query_by_label("Check status").is_some(), status, "{message}");
    }
}

#[test]
fn uncertain_requests_never_offer_resubmission() {
    let mut h = panel(json!({"id":"test","state":"unknown","provider":"suno","paid":true}));
    h.run();
    h.get_by_label("Check status");
    assert!(h.query_by_label("Create song").is_none());
    assert!(h.query_by_label("Submit paid request").is_none());
    h.state_mut().jobs.history.push(json!({"id":"test","state":"running"}));
    h.get_by_label("Leave in history").click();
    h.run();
    assert!(h.state().jobs.current.is_none());
    assert!(h.state().prompt.is_empty());
    assert!(!h.state().confirmed);
    assert_eq!(h.state().jobs.history.len(), 1);
    assert_eq!(h.state().jobs.history[0]["state"], "unknown");
    assert!(!h.state().jobs.busy());
}

#[test]
fn preparation_shows_the_source_without_paid_consent() {
    let mut h = panel(
        json!({"id":"test","state":"draft","provider":"suno","paid":false,"audio_id":"song-1","review":"ab1234"}),
    );
    h.run();
    h.get_by_label("Source · song-1");
    assert!(h.query_by_label("Accept one paid request").is_none());
    assert!(!h.get_by_label("Confirm draft").accesskit_node().is_disabled());
}

#[test]
fn visual_forms_use_only_catalog_choices_and_keep_prompts_separate() {
    let mut h = panel(Value::Null);
    h.state_mut().jobs.current = None;
    h.state_mut().edit_draft(&json!({"provider":"suno","operation":"video","suno":{"prompt":"Rain"}}), false).unwrap();
    h.state_mut().jobs.video_models = json!({"defaults":{"text_to_video":"movie","text_to_image":"still"},"models":[
        {"id":"movie","label":"Motion","media_type":"video","tasks":["text_to_video","image_to_video"],
         "durations":[5,10],"resolutions":["low","high"],"default_resolution":"low",
         "max_duration_by_resolution":{"high":5},"audio":"not_supported"},
        {"id":"still","label":"Still","media_type":"image","tasks":["text_to_image"],"aspects":["1:1"]}
    ]});
    h.run();
    assert!(h.query_by_label("Speed · turbo").is_none());
    h.get_by_label("Clip length · 10s").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"]["duration_s"], 10);
    h.get_by_label("Resolution · high").click();
    h.run();
    assert!(h.query_by_label("Clip length · 10s").is_none());
    let video = h.state().editor_request();
    assert_eq!(video["suno"], json!({"prompt":"Rain","resolution":"high"}));
    h.get_by_label("Visuals: Image").click();
    h.run();
    h.get_by_label("Aspect ratio · 1:1").click();
    h.run();
    assert_eq!(h.state().editor_request()["suno"], json!({"aspect":"1:1"}));
    assert!(h.query_by_label("Start frame").is_none());
    h.get_by_label("Visuals: Video").click();
    h.run();
    assert_eq!(h.state().editor_request(), video);
    assert!(!h.state().jobs.busy());
}

#[test]
fn narrow_model_pickers_keep_long_labels_accessible_and_send_the_original_choice() {
    let long = "Coastal light with a very long model name and a distinctive suffix ".repeat(3);
    for scale in [1., 1.25, 1.5] {
        let mut s = Studio::default();
        s.set_destination(Some((1, 1)), "Project");
        s.create_from_browser("song-1", "Same title", "create").unwrap();
        s.jobs.account = account();
        s.jobs.account["allowed_models"] = json!([long]);
        s.jobs.video_models = json!({"models":[{"id":"v1","label":long,"media_type":"video",
            "tasks":["text_to_video"], "audio":"not_supported"}]});
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(222., 1600.))
            .with_pixels_per_point(scale)
            .build_ui_state(|ui, studio: &mut Studio| studio.job_panel(ui), s);
        h.run();
        let mode = h.get_by_label("Mode: Advanced").rect();
        let model = h.get_by_label("Model Suno default").rect();
        assert!(model.top() >= mode.bottom() && model.right() <= 222., "{model:?} {mode:?}");
        for (button, name, expected) in
            [("Model Suno default", "Model", long.as_str()), ("Visual model Choose model", "Visual model", "v1")]
        {
            h.get_by_label(button).click();
            h.run();
            let entry = h.get_by_label(&long);
            let rect = entry.rect();
            assert!(rect.left() >= 0. && rect.right() <= 222., "{rect:?}");
            entry.click();
            h.run();
            assert_eq!(h.state().editor_request()["suno"]["model"], expected);
            assert!(h.get_by_label(&format!("{name} {long}")).rect().right() <= 222.);
            if name == "Model" {
                h.get_by_label("Visuals").click();
                h.run();
            }
        }
        assert!(!h.state().jobs.busy());
    }
}

#[test]
fn mode_switches_keep_words_and_toggles_but_only_review_active_inputs() {
    let mut h = panel(Value::Null);
    let simple = json!({"provider":"suno","mode":"simple","suno":{
        "description":"Quiet intro", "reference_audio_ids":["first"], "duration":60,
        "duration_guidance":false,"duration_strict":true,"max_mode":true,
        "controls":{"audio_influence":0.0,"variety":0}
    }});
    h.state_mut().edit_draft(&simple, false).unwrap();
    h.run();
    let active = h.state().editor_request();
    assert!(active["suno"].get("max_mode").is_none(), "Suno refuses it for a description alone");
    assert_eq!(active["suno"]["controls"], json!({"variety":0}), "Audio Influence needs a voice");
    for label in ["Mode: Advanced", "Add Verse section", "Style: ambient"] {
        h.get_by_label(label).click();
        h.run();
    }
    let advanced = h.state().editor_request();
    let v = &advanced["suno"];
    assert!(v["lyrics"].as_str().unwrap().contains("[Verse]"));
    assert_eq!(v["style"], "ambient");
    assert!(v.get("description").is_none() && v.get("reference_audio_ids").is_none());
    assert_eq!(v["controls"], json!({"variety":0}));
    for key in ["duration", "duration_guidance", "duration_strict", "max_mode"] {
        assert_eq!(v[key], simple["suno"][key]);
    }
    h.get_by_label("Instrumental").click();
    h.run();
    let instrumental = h.state().editor_request();
    assert_eq!(instrumental["suno"]["instrumental"], true);
    assert!(instrumental["suno"].get("lyrics").is_none());
    h.state_mut().edit_draft(&instrumental, false).unwrap();
    h.get_by_label("Instrumental").click();
    h.run();
    assert_eq!(h.state().editor_request(), advanced);
    for (label, expected) in [("Mode: Simple", &active), ("Mode: Advanced", &advanced)] {
        h.get_by_label(label).click();
        h.run();
        assert_eq!(&h.state().editor_request(), expected);
    }
    assert!(!h.state().jobs.busy());
}

fn click(h: &mut Harness<'static, Studio>, label: &str) {
    assert!(h.get_by_label(label).rect().right() <= 246., "{label}");
    h.get_by_label(label).click();
    h.run();
}

#[test]
fn every_advanced_song_option_reaches_the_request_and_can_be_cleared() {
    let mut h = panel(Value::Null);
    h.state_mut().edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"style":"folk"}}), false).unwrap();
    h.run();
    for (field, text) in [("Title", "Harbor"), ("Excluded styles", "brass")] {
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, field).click();
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, field).type_text(text);
        h.run();
    }
    for label in ["Vocal gender: Female", "Duration: Custom", "Max mode: On"] {
        click(&mut h, label);
    }
    assert_eq!(
        h.state().editor_request()["suno"],
        json!({"style":"folk","title":"Harbor","negative_style":"brass","vocal_gender":"female",
            "duration":60,"max_mode":true})
    );
    click(&mut h, "Clear title");
    click(&mut h, "Clear excluded styles");
    assert!(h.query_by_label("Clear title").is_none());
    click(&mut h, "Reset options");
    assert_eq!(h.state().editor_request()["suno"], json!({"style":"folk"}));
    click(&mut h, "Clear style");
    click(&mut h, "Max mode: On");
    assert_eq!(h.state().editor_request()["suno"], json!({}), "Max mode waits for lyrics or a style");
    click(&mut h, "Mode: Simple");
    for label in ["Title", "Max mode: On"] {
        assert!(h.query_by_label(label).is_none(), "{label} is not part of Simple");
    }
    assert!(h.query_by_role_and_label(egui::accesskit::Role::TextInput, "Excluded styles").is_none());
    h.get_by_label("About Excluded styles");
    h.get_by_label("About Max mode");
    assert!(!h.state().jobs.busy());
}

#[test]
fn simple_song_can_start_a_lyric_brief_without_sending_or_losing_the_description() {
    let mut h = panel(Value::Null);
    h.state_mut().edit_draft(&json!({"provider":"suno","suno":{"description":"Rain on glass"}}), false).unwrap();
    h.run();
    click(&mut h, "Write lyrics…");
    assert_eq!(h.get_by_label("Writing brief").accesskit_node().value(), Some("Rain on glass".into()));
    assert!(!h.state().jobs.busy());
    assert!(h.state().editor_request()["suno"].get("description").is_none());
    click(&mut h, "Mode: Simple");
    assert_eq!(h.state().editor_request()["suno"]["description"], "Rain on glass");
}

#[test]
fn writing_follows_the_form_until_the_brief_is_edited() {
    let mut h = panel(Value::Null);
    h.state_mut()
        .edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"title":"Harbor","style":"folk"}}), false)
        .unwrap();
    h.run();
    click(&mut h, "Write lyrics…");
    let brief = |h: &Harness<'static, Studio>| h.get_by_label("Writing brief").accesskit_node().value().unwrap();
    assert!(brief(&h).contains("Title: Harbor") && brief(&h).contains("Style: folk"));
    h.state_mut().jobs.editor.settings_for_test()["style"] = json!("slow waltz");
    h.run();
    assert!(brief(&h).contains("Style: slow waltz"));
    h.get_by_label("Writing brief").click();
    h.get_by_label("Writing brief").type_text(" Winter");
    h.run();
    h.state_mut().jobs.editor.settings_for_test()["style"] = json!("polka");
    h.run();
    assert!(brief(&h).contains("Winter") && !brief(&h).contains("polka"));
    h.state_mut().jobs.writing.receive_for_test("lyrics", "[Verse]\nSalt");
    h.run();
    click(&mut h, "Replace lyrics");
    assert_eq!(h.state().editor_request()["suno"]["lyrics"], "[Verse]\nSalt");
    assert!(!h.state().jobs.busy(), "nothing was sent");
}

#[test]
fn speech_options_are_the_ones_its_tool_takes() {
    let mut h = panel(Value::Null);
    let script = json!({"script":"Welcome.","style":"warm"});
    h.state_mut().edit_draft(&json!({"provider":"suno","operation":"speech","suno":script}), false).unwrap();
    h.run();
    for label in ["Vocal gender: Male", "Background music: On"] {
        click(&mut h, label);
    }
    let v = h.state().editor_request()["suno"].clone();
    assert_eq!(v, json!({"script":"Welcome.","style":"warm","vocal_gender":"male","backing_music":true}));
    // The tool declares no sliders, model or Max mode.
    for label in ["Variety: Auto", "Weirdness: Auto", "Max mode: On", "Model Suno default"] {
        assert!(h.query_by_label(label).is_none(), "{label}");
    }
    h.state_mut().jobs.account = json!({"features":[],"tools":["speech-create"]});
    h.run();
    assert!(h.state().unsupported().is_some(), "a vocal gender needs the advanced controls");
    click(&mut h, "Reset options");
    assert!(h.state().unsupported().is_none());
    click(&mut h, "Clear tone");
    assert_eq!(h.state().editor_request()["suno"], json!({"script":"Welcome."}));
    click(&mut h, "Speech: Simple");
    assert!(h.query_by_label("Clear script").is_none());
    assert!(h.query_by_role_and_label(egui::accesskit::Role::TextInput, "Excluded styles").is_none());
    assert_eq!(h.state().editor_request()["suno"], json!({}));
    click(&mut h, "Speech: Advanced");
    assert_eq!(h.state().editor_request()["suno"], json!({"script":"Welcome."}));
}

#[test]
fn sound_and_visual_options_are_reset_without_losing_the_words() {
    let mut h = panel(Value::Null);
    h.state_mut()
        .edit_draft(&json!({"provider":"suno","operation":"sounds","suno":{"description":"Rain"}}), false)
        .unwrap();
    h.run();
    for label in ["Type: Loop", "BPM: Custom"] {
        click(&mut h, label);
    }
    assert_eq!(h.state().editor_request()["suno"], json!({"description":"Rain","loop":true,"tempo":120}));
    click(&mut h, "Reset options");
    assert_eq!(h.state().editor_request()["suno"], json!({"description":"Rain"}));
    click(&mut h, "Clear sound");
    assert_eq!(h.state().editor_request()["suno"], json!({}));
    h.state_mut().jobs.video_models = json!({"defaults":{"text_to_video":"movie"},"models":[
        {"id":"movie","label":"Motion","media_type":"video","tasks":["text_to_video"],
         "durations":[5,10],"aspects":["9:16"],"audio":"not_supported"}]});
    h.state_mut()
        .edit_draft(
            &json!({"provider":"suno","operation":"video","suno":{"prompt":"Rain","duration_s":10,"aspect":"9:16"}}),
            false,
        )
        .unwrap();
    h.run();
    click(&mut h, "Reset options");
    assert_eq!(h.state().editor_request()["suno"], json!({"prompt":"Rain"}));
    click(&mut h, "Clear prompt");
    assert_eq!(h.state().editor_request()["suno"], json!({}));
}

/// Pictures of the pages for a look by eye: `target/create-*.png`.
#[test]
#[ignore = "writes pictures, needs a graphics adapter"]
fn create_pages_are_drawn_for_review() {
    let catalog = json!({"defaults":{"text_to_video":"movie"},"models":[
        {"id":"movie","label":"Motion","media_type":"video","tasks":["text_to_video","image_to_video"],
         "durations":[5,10,15],"resolutions":["480p","720p"],"default_resolution":"480p",
         "aspects":["9:16","16:9"],"audio":"optional"}]});
    let pages = [
        (
            "songs",
            json!({"provider":"suno","mode":"custom","suno":{"title":"Harbor","style":"slow folk",
            "vocal_gender":"female","duration":90,"max_mode":true,"controls":{"variety":3}}}),
        ),
        ("speech", json!({"provider":"suno","operation":"speech","suno":{"script":"Welcome.","style":"warm"}})),
        ("sounds", json!({"provider":"suno","operation":"sounds","suno":{"description":"Rain","tempo":120}})),
        ("visuals", json!({"provider":"suno","operation":"video","suno":{"prompt":"Rain on glass"}})),
    ];
    for (name, request) in pages {
        for (width, height) in [(246., 1500.), (420., 1300.), (1100., 700.)] {
            let mut s = Studio::default();
            s.jobs.video_models = catalog.clone();
            s.edit_draft(&request, false).unwrap();
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_size(egui::vec2(width, height))
                .with_pixels_per_point(1.25)
                .wgpu()
                .build_ui_state(
                    |ui, studio: &mut Studio| {
                        let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                        studio.job_panel(ui);
                    },
                    s,
                );
            crate::kit::theme::install(&h.ctx);
            h.run_steps(4);
            if name == "songs" && width > 400. {
                h.get_by_label("Write lyrics…").click();
                h.run_steps(4);
            }
            h.render().unwrap().save(format!("../../target/create-{name}-{width}.png")).unwrap();
        }
    }
}

/// The words that show while the pointer rests on `label`.
fn hover(h: &mut Harness<'static, Studio>, label: &str, words: &str) {
    h.get_by_label(label).hover();
    // The tooltip waits for the pointer to rest.
    h.run_steps(60);
    assert!(h.query_by_label_contains(words).is_some(), "{label} does not say {words:?}");
    h.hover_at(egui::pos2(1., 1.));
    h.run_steps(8);
    assert!(h.query_by_label_contains(words).is_none(), "{label} leaves its words up");
}

#[test]
fn max_mode_says_what_it_costs_before_it_is_chosen() {
    let words = "multiple of its normal credits";
    for (operation, id) in [("", None), ("cover", Some("a")), ("extend", Some("a")), ("mashup", Some("a"))] {
        let mut h = panel(Value::Null);
        let mut request = json!({"provider":"suno","mode":"custom","suno":{"style":"folk"}});
        if let Some(id) = id {
            request["operation"] = json!(operation);
            request["audio_id"] = json!(id);
        }
        h.state_mut().edit_draft(&request, false).unwrap();
        h.run();
        for label in ["Max mode: On", "Max mode: Off", "Max mode", "About Max mode"] {
            hover(&mut h, label, words);
        }
        assert!(
            h.state().editor_request()["suno"].get("max_mode").is_none(),
            "{operation:?}: it is never on by itself"
        );
        click(&mut h, "Max mode: On");
        assert_eq!(h.state().editor_request()["suno"]["max_mode"], true, "{operation:?}");
    }
}

#[test]
fn options_that_cannot_be_set_say_why() {
    let mut h = panel(Value::Null);
    let page = |h: &mut Harness<'static, Studio>, request: Value| {
        h.state_mut().edit_draft(&request, false).unwrap();
        h.run();
    };
    page(&mut h, json!({"provider":"suno","suno":{"description":"Rain"}}));
    hover(&mut h, "Max mode", "Choose Advanced");
    hover(&mut h, "About Personalize", "Only on suno.com");
    h.state_mut().jobs.account = json!({"features":["generate.custom"],"tools":["audio-create","speech-create"]});
    page(&mut h, json!({"provider":"suno","mode":"custom","suno":{"style":"folk"}}));
    for label in ["Vocal gender", "Excluded styles"] {
        hover(&mut h, label, "does not list advanced controls");
    }
    assert!(h.query_by_label("Vocal gender: Female").is_none());
    assert!(!h.get_by_label("Variety: Auto").accesskit_node().is_disabled(), "Variety is not a paid feature");
    // A value from another account is still there to be removed.
    page(&mut h, json!({"provider":"suno","mode":"custom","suno":{"style":"folk","vocal_gender":"male"}}));
    click(&mut h, "Vocal gender: Auto");
    assert!(h.query_by_label("Vocal gender: Auto").is_none());
    page(&mut h, json!({"provider":"suno","operation":"speech","suno":{"script":"Welcome."}}));
    hover(&mut h, "Variety", "Only on suno.com");
    hover(&mut h, "Model", "There is none to choose");
}

#[test]
fn a_mark_explains_its_option_to_the_keys_and_to_a_reader() {
    let mut h = panel(Value::Null);
    h.state_mut().edit_draft(&json!({"provider":"suno","operation":"sounds","suno":{}}), false).unwrap();
    h.run();
    for name in ["Describe the sound you want", "Type", "BPM", "Key", "Title", "Model"] {
        let label = format!("About {name}");
        let mark = h.get_by_label(&label);
        assert!(mark.accesskit_node().description().is_some_and(|words| !words.is_empty()), "{name}");
    }
    h.get_by_label("About Type").focus();
    h.run_steps(4);
    assert!(h.query_by_label_contains("repeats without a seam").is_some());
}

#[test]
fn visual_options_follow_the_model_and_explain_the_rest() {
    let mut h = panel(Value::Null);
    h.state_mut().jobs.video_models = json!({"defaults":{"text_to_video":"movie"},"models":[
        {"id":"movie","label":"Motion","media_type":"video","tasks":["text_to_video"],"durations":[5],
         "resolutions":["480p"],"credits_per_second":{"480p":7},"aspects":["9:16"],"audio":"not_supported"},
        {"id":"song","label":"Song","media_type":"video","tasks":["text_to_video"],"durations":[5],
         "standard_discount_percent":30,"audio":"optional"}]});
    let video = |model: &str| json!({"provider":"suno","operation":"video","suno":{"prompt":"Rain","model":model}});
    h.state_mut().edit_draft(&video("movie"), false).unwrap();
    h.run();
    hover(&mut h, "About Resolution", "480p: 7 visual credits a second");
    for (label, words) in [
        ("Speed", "one speed"),
        ("Lip sync", "takes no Suno song"),
        ("Character", "start frame"),
        ("Style guide", "Only on suno.com"),
    ] {
        hover(&mut h, label, words);
    }
    h.state_mut().edit_draft(&video("song"), false).unwrap();
    h.run();
    hover(&mut h, "Lip sync", "Enter a Suno song first");
    h.get_by_label("Speed · standard saves 30% · turbo");
}

#[test]
fn stem_brief_stages_text_only_and_pins_the_original_region_in_this_project() {
    let mut h = panel(Value::Null);
    let mut project = crate::demo::demo_project();
    project.transport.tempo_bpm = 128.;
    project.default_scale = suhina_engine::model::Scale::new(6, suhina_engine::model::ScaleMode::Minor);
    let parts = [("Bass".to_string(), json!({"kind":"time","tracks":[900],"start":8.5,"end":24.5}))];
    let s = h.state_mut();
    s.set_destination(Some((1, 1)), "Project");
    s.context = Some(Context::read(&project, &parts));
    s.jobs.stem_part = "Dry mono bass".into();
    s.jobs.account = json!({"tools":["audio-stems-create"],"features":["generate.stems"]});
    h.run();
    click(&mut h, "New stem brief");
    assert!(h.get_by_label("Use in Suno Sounds").accesskit_node().is_disabled());
    h.state_mut().jobs.account = account();
    h.run();
    click(&mut h, "Use in Suno Sounds");
    let draft = h.state().editor_request();
    assert_eq!(draft["operation"], "sounds");
    assert_eq!(draft["suno"]["tempo"], 128);
    assert_eq!(draft["suno"]["key"], "F#m");
    assert_eq!(draft["suno"]["loop"], true);
    assert!(draft["suno"]["description"].as_str().unwrap().contains("Dry mono bass"));
    assert!(draft.get("audio_id").is_none());
    assert!(!h.state().jobs.busy());
    click(&mut h, "Use in Lyria");
    let next = h.state().editor_request();
    assert_eq!(next["provider"], "lyria");
    assert_eq!(next["prompt"], draft["suno"]["description"]);
    assert!(!h.state().jobs.busy());
    let s = h.state_mut();
    s.context = Some(Context::read(&project, &[]));
    assert_eq!(s.jobs.brief_start, Some(8.5));
    assert_eq!(s.insert_beat, 0.);
    s.set_destination(Some((2, 1)), "Other");
    assert_eq!(s.jobs.brief_start, None);
    assert!(s.jobs.stem_part.is_empty());
}

// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn local_search_text_and_selection_never_become_a_provider_query() {
    let mut b = BrowserState::default();
    let sample = heading("local".into(), "Private");
    b.search = "private folder".into();
    b.selected = vec![sample.clone()];
    b.scroll = 42.;
    b.place = Some(Place::Studio("suno"));
    b.switch_source();
    assert!(b.search.is_empty() && b.selected.is_empty());
    b.search = "provider query".into();
    b.place = None;
    b.switch_source();
    assert_eq!(b.search, "private folder");
    assert_eq!(b.selected, vec![sample]);
    assert_eq!(b.scroll, 42.);
    b.place = Some(Place::Studio("suno"));
    b.switch_source();
    assert_eq!(b.search, "provider query");
}

#[test]
fn pages_deduplicate_ids_and_preserve_duplicate_titles_without_inventing_local_files() {
    let mut remote = Remote::default();
    remote.receive(&json!({"ok":true,"songs":[{"id":"a","title":"Same","group_ids":["group"],"thumbnail_url":"fixture"}],"next_cursor":"next"}));
    let page = remote.request(true);
    assert_eq!(page["cursor"], "next");
    remote.receive(&json!({"ok":true,"request":page,"songs":[{"id":"a","title":"Same"},{"id":"b","title":"Same","path":"relative.wav"}]}));
    let mut view = StudioRows::default();
    remote.render(&mut view);
    assert_eq!(view.songs.len(), 2);
    assert_eq!(view.groups["studio:suno:a"], "group");
    assert_eq!(view.covers["studio:suno:a"], "fixture");
    assert!(view.read_cover.is_some());
    assert!(!view.more);
    assert!(view.entries.iter().all(|r| r.item.path().is_none()));
}

#[test]
fn every_page_is_reached_and_counted_and_no_cursor_repeats() {
    let mut remote = Remote::default();
    let page = |start: usize| {
        let end = (start + 50).min(2114);
        let songs: Vec<_> = (start..end).map(|n| json!({"id":format!("song-{n}"),"title":"Same"})).collect();
        (songs, if end < 2114 { json!(end.to_string()) } else { json!("") })
    };
    let mut request = remote.request(false);
    let mut pages = 0;
    loop {
        let start = request["cursor"].as_str().map_or(0, |c| c.parse().unwrap());
        let (songs, next) = page(start);
        remote.receive(&json!({"ok":true,"request":request,"songs":songs,"next_cursor":next}));
        pages += 1;
        if pages == 1 {
            assert_eq!(remote.message, "50 songs loaded · more available");
        }
        if remote.cursor.is_null() {
            break;
        }
        request = remote.request(true);
    }
    assert_eq!((pages, remote.songs.len()), (43, 2114));
    assert_eq!(remote.message, "2114 songs · all loaded");

    // A provider that goes back to an earlier page does not keep the list open for ever.
    let mut remote = Remote::default();
    for (n, next) in ["a", "b", "a"].into_iter().enumerate() {
        let request = remote.request(n > 0);
        remote.receive(&json!({"ok":true,"request":request,"songs":[{"id":n.to_string()}],"next_cursor":next}));
    }
    assert!(remote.cursor.is_null());
    assert_eq!(remote.songs.len(), 3);
}

#[test]
fn a_failed_page_keeps_the_list_and_its_place_and_an_empty_one_keeps_looking() {
    let mut remote = Remote { location: "liked".into(), query: "rare".into(), ..Default::default() };
    remote.receive(&json!({"ok":true,"request":remote.request(false),"songs":[],"next_cursor":"a"}));
    assert_eq!(remote.message, "No matches so far. Load more to keep looking.");
    let page = remote.request(true);
    remote.receive(&json!({"ok":true,"request":page,"songs":[{"id":"one"}],"next_cursor":"b"}));
    let page = remote.request(true);
    remote.receive(&json!({"ok":false,"request":page,"message":"Sign in to Suno and try again."}));
    assert_eq!((remote.songs.len(), &remote.cursor), (1, &json!("b")));
    assert_eq!(remote.request(true), page, "the same page can be asked for again");
    // A song listed twice takes the file the later page found.
    let local = std::env::temp_dir().join("one.wav");
    remote.receive(&json!({"ok":true,"request":page,"songs":[{"id":"one","path":local}]}));
    assert_eq!(remote.songs.len(), 1);
    assert_eq!(remote.songs[0]["path"], json!(local));
    assert_eq!(remote.message, "1 song · all loaded");
}

#[test]
fn only_sunos_own_answer_says_a_song_needs_a_credit() {
    for (code, status, access) in [
        ("audio_locked", "Needs credit", SongAccess::NeedsCredit),
        ("unavailable", "Unavailable", SongAccess::Unavailable),
        ("access_denied", "No access", SongAccess::Ask),
        ("tool_missing", "No access", SongAccess::Ask),
        ("quota_exhausted", "Limit reached", SongAccess::Ask),
        ("sign_in_required", "Sign in", SongAccess::Ask),
        ("provider_missing", "Not connected", SongAccess::Ask),
        ("check_download", "Check download", SongAccess::Ask),
        ("suno_failed", "Remote", SongAccess::Ask),
    ] {
        let mut remote = Remote::default();
        remote.receive(&json!({"ok":true,"songs":[{"id":"a","title":"One"}]}));
        remote.refused.insert("a".into(), (code.into(), "Why".into()));
        let mut view = StudioRows::default();
        remote.render(&mut view);
        assert_eq!(view.entries[0].context.as_deref(), Some(status));
        let note = &view.notes["studio:suno:a"];
        assert_eq!((note.access, note.why.as_str()), (access, "Why"));
        let actions: Vec<_> = view.listen_actions("studio:suno:a").iter().map(|a| a.0).collect();
        assert_eq!(actions.contains(&"unlock"), code == "audio_locked", "{code}");
        for add in ["add_mp3", "add_wav"] {
            assert_eq!(actions.contains(&add), access == SongAccess::Ask, "{code}");
        }
        assert!(actions.contains(&"local_copy"), "{code}: a file the person has always works");
    }
}

#[test]
fn remote_labels_disambiguate_suffix_collisions_across_pages() {
    let mut remote = Remote::default();
    remote.receive(
        &json!({"ok":true,"songs":[{"id":"a","title":"Twin","display_name":"Twin · #12345678"}],"next_cursor":"next"}),
    );
    let mut view = StudioRows::default();
    remote.render(&mut view);
    assert_eq!(view.entries[0].item.name, "Twin");
    let page = remote.request(true);
    remote.receive(
        &json!({"ok":true,"request":page,"songs":[{"id":"b","title":"Twin","display_name":"Twin · #12345678"}]}),
    );
    let mut view = StudioRows::default();
    remote.render(&mut view);
    assert_eq!(view.title(&view.entries[0].item), "Twin · Version 1");
    assert_eq!(view.title(&view.entries[1].item), "Twin · Version 2");
    assert!(view.notes["studio:suno:b"].metadata.contains("Song ID b"));
    assert_eq!(view.songs["studio:suno:b"], "b");
}

#[test]
fn only_one_take_can_be_dragged_as_a_stem_group() {
    let mut b = BrowserState::default();
    b.place = Some(Place::Studio("takes"));
    b.switch_source();
    let stem = |key: &str| BrowserItem { key: key.into(), name: "Same".into(), kind: ItemKind::Sample, plugin: false };
    let (a, bass, c, mix) = (stem("a"), stem("bass"), stem("c"), stem("mix"));
    b.studio.stems =
        HashMap::from([("a".into(), "one".into()), ("bass".into(), "one".into()), ("c".into(), "two".into())]);
    assert!(b.studio_group(&[a.clone(), bass.clone()]));
    assert!(!b.studio_group(&[a.clone(), c.clone()]));
    b.select(vec![a.clone(), bass, c.clone()]);
    assert_eq!(b.selected, vec![c]);
    b.select(vec![a, mix.clone()]);
    assert_eq!(b.selected, vec![mix]);
    assert!(!b.studio_group(&b.selected));
}

#[test]
fn a_late_reply_belongs_only_to_its_original_search_and_folder() {
    let mut remote = Remote { location: "album".into(), folder: "a".into(), query: "old".into(), ..Default::default() };
    let req = remote.request(false);
    assert!(remote.matches(&req));
    remote.query = "new".into();
    assert!(!remote.matches(&req));
    remote.query = "old".into();
    remote.folder = "b".into();
    assert!(!remote.matches(&req));
}

#[test]
fn split_discovery_uses_both_identifiers_and_stays_read_only() {
    let r = Remote { audio: "song".into(), group: "group".into(), ..Default::default() };
    assert_eq!(r.request(false), json!({"action":"stems","audio_id":"song","group_id":"group"}));
}

#[test]
fn explicit_suno_facts_are_distinct_from_the_generation_prompt() {
    let song = json!({"bpm":127.50,"musical_key":"Dbm","style":"Trance in C at 130 BPM"});
    assert_eq!(facts(&song), "127.5 BPM · Key Dbm · Style · Trance in C at 130 BPM");
    assert_eq!(facts(&json!({"bpm":0,"style":"120 BPM"})), "Style · 120 BPM");
}

#[test]
fn only_explicit_stems_nest_even_when_the_source_arrives_later() {
    let mut remote = Remote::default();
    remote.receive(&json!({"ok":true,"songs":[
        {"id":"kick","title":"Night","part":"Drums","source_id":"original"},
        {"id":"other","title":"Night"},
        {"id":"remix","title":"Night","source_id":"original"},
        {"id":"bass","title":"bass"}
    ],"next_cursor":"next"}));
    let mut view = StudioRows::default();
    remote.render(&mut view);
    assert!(view.entries.iter().all(|r| !r.opens && r.depth == 0));
    assert_eq!(view.entries[0].item.name, "Drums");
    let page = remote.request(true);
    remote.receive(&json!({"ok":true,"request":page,"songs":[
        {"id":"original","title":"Night","model":"v6.1"},
        {"id":"bass","part":"Bass","source_id":"original"}
    ]}));
    let mut view = StudioRows::default();
    remote.render(&mut view);
    let order: Vec<_> = view.entries.iter().map(|r| (view.songs[&r.item.key].as_str(), r.depth)).collect();
    assert_eq!(order, [("other", 0), ("remix", 0), ("original", 0), ("kick", 1), ("bass", 1)]);
    assert_eq!(view.entries.iter().filter(|r| r.opens).count(), 1);
    assert_eq!(view.entries[2].node(), "studio:suno-stems:original");
    assert!(view.notes["studio:suno:original"].metadata.contains("Model v6.1"));
    assert!(view.notes["studio:suno:kick"].metadata.contains("Source ID original"));
    assert!(!view.song_actions("studio:suno:kick").iter().any(|a| a.0 == "split"));
}

#[test]
fn split_search_finds_the_part_and_never_displays_the_worker_id_as_a_name() {
    let mut remote = Remote { group: "split".into(), query: "drum".into(), ..Default::default() };
    remote.receive(&json!({"ok":true,"songs":[
        {"id":"id-1","title":"Take 1 / id-1","part":"Drums","source_id":"source"},
        {"id":"id-2","title":"id-2"},
        {"id":"id-3","title":"Taken","source_id":"id-3","part":"Bass"}
    ]}));
    let mut view = StudioRows::default();
    remote.render(&mut view);
    assert_eq!(view.entries.len(), 1);
    assert_eq!(view.entries[0].item.name, "Drums");
    remote.query.clear();
    let mut view = StudioRows::default();
    remote.render(&mut view);
    assert_eq!(view.entries[1].item.name, "Untitled");
    assert_eq!(view.entries[2].item.name, "Taken");
    assert!(view.entries.iter().all(|row| !row.opens && row.depth == 0));
}

/// Without a connection the list says what it is for and where to go, not that a page failed.
#[test]
fn an_unconnected_suno_list_leads_to_the_connection() {
    let request = json!({"source":"songs","query":""});
    for (code, leads, words) in [
        ("provider_missing", true, "Connect Suno to see your songs here."),
        ("sign_in_required", true, "Connect Suno to see your songs here."),
        ("suno_failed", true, "Could not read"),
        ("quota_exhausted", false, "Suno limit reached"),
    ] {
        let mut remote = Remote::default();
        let message = if code == "quota_exhausted" {
            "Suno limit reached. Try again later."
        } else {
            "Could not read this Suno page."
        };
        remote.receive(&json!({"ok":false,"code":code,"message":message,"request":request}));
        assert_eq!(remote.connect, leads, "{code}");
        assert!(remote.message.starts_with(words), "{code}: {}", remote.message);
        remote.receive(&json!({"ok":true,"songs":[{"id":"a"}],"request":request}));
        assert!(!remote.connect);
    }
}

/// Without Codex the button opens the steps that get it. A check would only send people back here.
#[test]
fn the_suno_button_opens_the_steps_to_get_codex_when_it_is_missing() {
    use egui_kittest::{Harness, kittest::Queryable};
    for (code, steps) in [("provider_missing", true), ("sign_in_required", false)] {
        let mut app = App::new();
        app.engineer.studio_enabled = true;
        app.set_session(suhina_session::Session::new(suhina_session::blank_project()), &[]);
        let remote = &mut app.engineer.explorer.remote;
        remote.receive(&json!({"ok":false,"code":code,"message":"","request":{"source":"songs","query":""}}));
        assert!(remote.connect);
        app.connect_suno();
        let mut h = Harness::builder().allow_missing_glyphs().with_size((900., 600.)).build_ui_state(
            |ui, app: &mut App| {
                app.frame_ctx = Some(ui.ctx().clone());
                app.studio_navigation(ui, "Example", "120 BPM");
            },
            app,
        );
        crate::kit::theme::install(&h.ctx);
        h.run_steps(3);
        assert_eq!(h.query_by_label("1. Install Codex and sign in to it.").is_some(), steps, "{code}");
        assert_eq!(h.query_by_label("Copy Suno command").is_some(), steps, "{code}");
    }
}

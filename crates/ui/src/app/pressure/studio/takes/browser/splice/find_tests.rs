// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::panel::tests::Temp;
use super::*;
use std::fs;

fn roots(os: Os, temp: &Temp) -> Roots {
    Roots {
        os,
        home: Some(temp.0.join("home")),
        synced: None,
        local: Some(temp.0.join("local")),
        programs: Some(temp.0.join("programs")),
        plugins: vec![temp.0.join("plugins")],
        drives: vec![temp.0.join("drive")],
    }
}

#[test]
fn every_system_finds_its_own_default_folder() {
    for (os, default) in [(Os::Windows, "home/Documents/Splice"), (Os::Mac, "home/Splice"), (Os::Linux, "home/Splice")]
    {
        let temp = Temp::new();
        assert!(find(&roots(os, &temp)).samples.is_none(), "{os:?}: nothing there");
        let sample = temp.file(&format!("{default}/Samples/packs/One/kick.wav"));
        let samples = sample.ancestors().nth(3).unwrap().to_path_buf();
        let found = find(&roots(os, &temp));
        assert_eq!((found.samples, found.empty), (Some(samples), false), "{os:?}");
    }
}

#[test]
fn an_empty_default_does_not_hide_the_samples_on_another_drive() {
    for os in [Os::Windows, Os::Mac, Os::Linux] {
        let temp = Temp::new();
        let empty = temp.0.join("home/Splice/Samples");
        fs::create_dir_all(&empty).unwrap();
        let only = find(&roots(os, &temp));
        assert_eq!((only.samples, only.empty), (Some(empty), true), "{os:?}: better than none, and said to be empty");
        temp.file("drive/Production/Splice/sounds/packs/Two/snare.wav");
        assert_eq!(find(&roots(os, &temp)).samples, Some(temp.0.join("drive/Production/Splice/sounds")), "{os:?}");
        temp.file("drive/Splice/Samples/packs/Three/hat.wav");
        assert_eq!(
            find(&roots(os, &temp)).samples,
            Some(temp.0.join("drive/Splice/Samples")),
            "{os:?}: nearer the top"
        );
    }
}

#[test]
fn a_synced_documents_folder_and_lives_downloads_are_found() {
    let temp = Temp::new();
    let mut r = roots(Os::Windows, &temp);
    r.synced = Some(temp.0.join("OneDrive"));
    temp.file("home/Documents/Ableton/User Library/Samples/Splice/loop.wav");
    let live = temp.0.join("home/Documents/Ableton/User Library/Samples/Splice");
    assert_eq!(find(&r).samples, Some(live));
    temp.file("OneDrive/Documents/Splice/Samples/packs/loop.wav");
    assert_eq!(find(&r).samples, Some(temp.0.join("OneDrive/Documents/Splice/Samples")));
}

#[test]
fn the_folder_in_splices_preferences_comes_first_and_is_named_when_it_is_away() {
    for (os, below) in [(Os::Windows, "SpliceSettings"), (Os::Mac, "com.splice.Splice")] {
        let temp = Temp::new();
        temp.file("home/Splice/Samples/packs/kick.wav");
        let moved = temp.0.join("Moved");
        let settings = temp.file(&format!("local/{below}/users/default/user-1/settings.json"));
        fs::write(&settings, json!({"splice_folder": moved.display().to_string()}).to_string()).unwrap();
        let away = find(&roots(os, &temp));
        assert_eq!(away.missing.as_ref(), Some(&moved), "{os:?}: said, not passed over");
        assert_eq!(away.samples, Some(temp.0.join("home/Splice/Samples")));
        fs::create_dir_all(moved.join("Samples")).unwrap();
        let empty = find(&roots(os, &temp));
        assert!(empty.missing.is_none());
        assert_eq!(empty.samples, Some(temp.0.join("home/Splice/Samples")));
        temp.file("Moved/sounds/pack/kick.wav");
        assert_eq!(find(&roots(os, &temp)).samples, Some(moved.join("sounds")));
        temp.file("Moved/Samples/pack/kick.wav");
        let back = find(&roots(os, &temp));
        assert!(back.missing.is_none());
        assert_eq!(back.samples, Some(moved.join("Samples")), "{os:?}");
    }
}

#[test]
fn apps_and_plugins_are_found_where_each_system_keeps_them() {
    let temp = Temp::new();
    let desktop = temp.file("local/Microsoft/WindowsApps/Splice_xpwcknj9p1bc6/splice.exe");
    let create = temp.file("programs/Splice/Create/Create.exe");
    temp.file("plugins/VST3/Splice/Splice INSTRUMENT.vst3/Contents/x86_64-win/Splice INSTRUMENT.vst3");
    let windows = find(&roots(Os::Windows, &temp));
    assert!(windows.instrument && !windows.bridge);
    assert_eq!(
        windows.apps.map(|a| a.unwrap().canonicalize().unwrap()),
        [desktop, create].map(|p| p.canonicalize().unwrap())
    );

    let temp = Temp::new();
    fs::write(temp.file("programs/Splice.app/Contents/Info.plist"), "<string>com.splice.Splice</string>").unwrap();
    fs::write(temp.file("home/Applications/Create.app/Contents/Info.plist"), "<string>org.other</string>").unwrap();
    temp.file("plugins/VST3/SpliceBridge.vst3/Contents/Info.plist");
    fs::create_dir_all(temp.0.join("home/Music/Splice Create Exports")).unwrap();
    let mac = find(&roots(Os::Mac, &temp));
    assert_eq!(mac.apps, [Some(temp.0.join("programs/Splice.app")), None], "someone else's Create is not Splice's");
    assert!(mac.bridge && !mac.instrument && mac.exports.is_some());
    assert!(find(&roots(Os::Linux, &temp)).apps.iter().all(Option::is_none));
}

#[test]
fn an_app_that_cannot_start_is_an_error() {
    if Os::HERE != Os::Mac {
        assert!(start(&std::env::temp_dir().join("no-such-splice-folder/Splice.exe")).is_err());
    }
}

#[test]
fn an_empty_samples_folder_does_not_hide_a_sibling_library() {
    let temp = Temp::new();
    temp.file("home/Splice/Samples/readme.txt");
    temp.file("home/Splice/sounds/kit/hat.wav");
    assert_eq!(find(&roots(Os::Windows, &temp)).samples, Some(temp.0.join("home/Splice/sounds")));
}

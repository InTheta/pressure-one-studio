// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Everything here stays on this computer: no test starts a worker, and a worker count proves it.
use super::*;

/// A folder of small files, gone with the test.
struct Files(PathBuf);

impl Files {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("suno-attach-{}", fresh(false).unwrap()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn add(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, [0; 64]).unwrap();
        path
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn studio() -> Studio {
    WORKERS.with(|n| n.set(0));
    let mut s = Studio::default();
    s.set_destination(Some((1, 1)), "Project");
    s
}

fn idle(s: &Studio) -> bool {
    WORKERS.with(std::cell::Cell::get) == 0 && !s.jobs.busy() && s.jobs.current.is_none() && !s.confirmed
}

fn songs(list: &[&str]) -> Carried {
    Carried::Songs(list.iter().map(|id| ((*id).to_owned(), format!("Song {id}"))).collect())
}

fn says(s: &Studio) -> &str {
    s.jobs.attach.notice.as_ref().map_or("", |notice| notice.text.as_str())
}

#[test]
fn a_file_goes_to_its_slot_with_the_song_form_kept_and_undone() {
    let files = Files::new();
    let wav = files.add("Take one.WAV");
    let mut s = studio();
    s.edit_draft(&json!({"provider":"suno","mode":"custom","suno":{"lyrics":"Salt"}}), false).unwrap();
    let song = s.editor_request();
    for (slot, inspo) in [(None, false), (Some(Slot::Audio), false), (Some(Slot::Inspo), true)] {
        s.jobs.current = Some(json!({"state":"draft"}));
        s.confirmed = true;
        assert!(s.attach(slot, Carried::Files(vec![wav.clone()])));
        let p = s.editor_request();
        assert_eq!((p["operation"].as_str(), &p["upload_path"]), (Some("upload"), &json!(wav)));
        assert_eq!(s.upload_for().map(|(slot, _)| slot), inspo.then_some("inspo"));
        assert!(says(&s).contains("Take one.WAV"), "it says where the file went");
        assert!(idle(&s), "an approval of what was there before does not stay");
        s.undo_attach();
        assert_eq!(s.editor_request(), song);
    }
    // A Lyria form comes back too.
    s.edit_draft(&json!({"provider":"lyria","prompt":"rain"}), false).unwrap();
    assert!(s.attach(None, Carried::Files(vec![wav])));
    s.undo_attach();
    assert_eq!(s.editor_request(), json!({"provider":"lyria","prompt":"rain"}));
    assert!(idle(&s));
}

#[test]
fn what_suno_would_refuse_changes_nothing_and_says_why() {
    let files = Files::new();
    let (wav, flac, none) = (files.add("a.wav"), files.add("b.flac"), files.add("noext"));
    let empty = files.0.join("empty.mp3");
    std::fs::write(&empty, []).unwrap();
    let large = files.0.join("large.wav");
    std::fs::File::create(&large).unwrap().set_len(LARGEST + 1).unwrap();
    let just = files.0.join("just.mp3");
    std::fs::File::create(&just).unwrap().set_len(LARGEST).unwrap();
    let folder = files.0.join("stems.wav");
    std::fs::create_dir(&folder).unwrap();
    let mut s = studio();
    let before = s.form_value_for_test();
    for (paths, words) in [
        (vec![flac], "b.flac is FLAC. Suno takes WAV or MP3, up to 400 MB."),
        (vec![none], "noext has no file type."),
        (vec![empty], "empty.mp3 is empty."),
        (vec![large], "large.wav is 401 MB. Suno takes WAV or MP3, up to 400 MB."),
        (vec![folder], "stems.wav is a folder."),
        (vec![files.0.join("gone.wav")], "gone.wav is missing or cannot be read."),
        (vec![wav.clone(), files.add("c.wav")], "2 files. Suno takes one"),
        (vec![], "Drop one WAV or MP3"),
        (vec!["relative.wav".into()], "Choose a file on this computer."),
    ] {
        assert!(!s.attach(None, Carried::Files(paths)));
        assert!(says(&s).contains(words), "{:?} is not {words:?}", says(&s));
        assert!(s.jobs.attach.notice.as_ref().unwrap().undo.is_none());
    }
    #[cfg(windows)]
    {
        assert!(!s.attach(None, Carried::Files(vec![r"\\server\share\a.wav".into()])));
        assert!(says(&s).contains("network drive"));
        let long = PathBuf::from(format!(r"\\?\{}", wav.display()));
        assert!(s.attach(None, Carried::Files(vec![long])), "a long path is the same file");
        assert_eq!(s.editor_request()["upload_path"], json!(wav));
        s.undo_attach();
    }
    assert_eq!(s.form_value_for_test(), before);
    assert!(s.attach(None, Carried::Files(vec![just])), "the limit itself is taken");
    assert!(idle(&s));
}

#[test]
fn voice_takes_neither_and_offers_audio_instead() {
    let files = Files::new();
    let wav = files.add("voice.wav");
    let mut s = studio();
    assert!(!s.attach(Some(Slot::Voice), Carried::Files(vec![wav.clone()])));
    assert!(says(&s).contains("voices saved in your account"));
    let instead = s.jobs.attach.notice.as_ref().unwrap().instead.clone();
    assert_eq!(instead, Some(Carried::Files(vec![wav])));
    assert!(!s.attach(Some(Slot::Voice), Carried::Files(vec![files.add("x.ogg")])));
    assert!(s.jobs.attach.notice.as_ref().unwrap().instead.is_none(), "nor could Audio take it");
    assert!(idle(&s));
}

#[test]
fn songs_of_the_account_are_referred_to_and_never_uploaded() {
    let mut s = studio();
    assert!(s.attach(None, songs(&["a", "b"])));
    assert_eq!(s.editor_request()["suno"]["reference_audio_ids"], json!(["a", "b"]));
    assert!(s.attach(Some(Slot::Inspo), songs(&["b", "c"])), "a song that is there is not added twice");
    assert_eq!(s.editor_request()["suno"]["reference_audio_ids"], json!(["a", "b", "c"]));
    assert_eq!(s.review_names()["reference_audio_ids"], "Song a, Song b, Song c");
    assert!(!s.attach(None, songs(&["d", "e", "f", "g", "h", "i", "j", "k"])));
    assert!(says(&s).contains("at most ten"));
    assert_eq!(s.editor_request()["suno"]["reference_audio_ids"], json!(["a", "b", "c"]));

    assert!(s.attach(Some(Slot::Audio), songs(&["x"])));
    let p = s.editor_request();
    assert_eq!((p["operation"].as_str(), p["audio_id"].as_str()), (Some("cover"), Some("x")));
    assert!(s.attach(None, songs(&["y"])), "a form that reworks a song takes the next one");
    assert_eq!(s.editor_request()["audio_id"], "y");
    assert!(!s.attach(Some(Slot::Audio), songs(&["x", "y"])));
    s.edit_draft(&json!({"provider":"suno","operation":"mashup","audio_id":"x","suno":{}}), false).unwrap();
    assert!(!s.attach(Some(Slot::Audio), songs(&["x"])), "a song is not mashed up with itself");
    assert!(s.attach(Some(Slot::Audio), songs(&["y"])));
    assert_eq!(s.editor_request()["suno"]["additional_audio_id"], "y");
    assert!(idle(&s));
}

#[test]
fn inspo_takes_the_form_to_simple_and_keeps_the_lyrics() {
    let mut s = studio();
    let song = json!({"provider":"suno","mode":"custom","suno":{"lyrics":"Salt"}});
    s.edit_draft(&song, false).unwrap();
    assert!(s.attach(Some(Slot::Inspo), songs(&["a"])));
    assert!(says(&s).contains("Simple"));
    assert_eq!(s.editor_request()["mode"], "simple");
    s.undo_attach();
    assert_eq!(s.editor_request(), song);
}

#[test]
fn a_running_or_uncertain_job_holds_the_form() {
    let files = Files::new();
    let wav = files.add("a.wav");
    for state in ["running", "unknown"] {
        let mut s = studio();
        s.jobs.current = Some(json!({"state":state,"id":"job"}));
        let before = s.editor_request();
        assert!(!s.attach(None, Carried::Files(vec![wav.clone()])));
        assert_eq!(s.editor_request(), before);
        assert_eq!(s.jobs.current.as_ref().unwrap()["state"], state);
    }
}

#[test]
fn an_upload_for_inspo_becomes_a_reference_once_suno_has_it() {
    let files = Files::new();
    let mut s = studio();
    s.edit_draft(&json!({"provider":"suno","suno":{"description":"Answer this riff"}}), false).unwrap();
    assert!(s.attach(Some(Slot::Inspo), Carried::Files(vec![files.add("riff.wav")])));
    let upload = s.editor_request();
    s.jobs.validating = Some(upload);
    s.finish_job("generation_validate", json!({"ok":true,"upload_sha256":"a".repeat(64)})).unwrap();
    let job = s.jobs.current.clone().unwrap();
    assert_eq!((job["state"].as_str(), job["paid"].as_bool()), (Some("draft"), Some(false)));
    // As the submission left it, without one being made here.
    let mut sent = job.clone();
    sent["state"] = json!("running");
    sent["attach_to"] = json!("inspo");
    sent["attach_name"] = json!("riff");
    s.jobs.current = Some(sent.clone());
    // An answer that is not clear adds nothing.
    let unclear = json!({"ok":true,"id":job["id"],"state":"unknown","provider":"suno"});
    s.finish_job("generation_submit", unclear).unwrap();
    assert_eq!(s.editor_request()["operation"], "upload");
    let done = json!({"ok":true,"id":job["id"],"state":"submitted","provider":"suno","audio_ids":["song-9"]});
    s.finish_job("generation_status", done).unwrap();
    let p = s.editor_request();
    assert_eq!(p["suno"], json!({"description":"Answer this riff","reference_audio_ids":["song-9"]}));
    assert_eq!(WORKERS.with(std::cell::Cell::get), 0);
    assert!(s.status.contains("riff"));
    // The file is not left waiting for a second upload.
    s.jobs.editor.attach_upload("", false);
    assert_eq!(s.editor_request()["upload_path"], "");
}

#[test]
fn a_pasted_path_is_read_as_windows_and_file_managers_write_it() {
    let path = |text: &str| pasted_files(text).first().cloned().unwrap_or_default();
    assert_eq!(path("\"/music/My take.wav\"\n"), PathBuf::from("/music/My take.wav"));
    if cfg!(windows) {
        assert_eq!(path("file:///C:/My%20music/a.wav"), PathBuf::from(r"C:\My music\a.wav"));
    } else {
        assert_eq!(path("file:///home/me/My%20music/a.wav"), PathBuf::from("/home/me/My music/a.wav"));
    }
    assert!(pasted_files(" \n").is_empty());
    assert_eq!(pasted_files("/a.wav\n/b.wav").len(), 2);
}

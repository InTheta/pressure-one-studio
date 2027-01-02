// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline provider fixtures. No accounts, network, credits or user files.
use super::tests::{journal, wav};
use super::*;

#[test]
fn local_upload_distinguishes_missing_damaged_and_valid_audio() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Private_ Take vs. Mix (Part III).wav");
    let request = json!({"upload_path":path});
    let check = |reason: &str| {
        let result = upload::review_upload(&request);
        assert_eq!(result["ok"], false);
        assert!(result["message"].as_str().unwrap().contains(reason), "{result}");
        assert!(!result.to_string().contains("Private"));
        assert!(result.get("upload_sha256").is_none());
    };
    check("Could not read");
    fs::write(&path, [0; 64]).unwrap();
    check("could not be decoded");
    fs::write(&path, wav()).unwrap();
    assert_eq!(upload::review_upload(&request)["ok"], true);
}

#[test]
fn upload_binds_review_to_bytes_and_keeps_session_private() {
    let root = tempfile::tempdir().unwrap();
    let j = journal(root.path());
    let path = root.path().join("private.wav");
    let bytes = wav();
    fs::write(&path, &bytes).unwrap();
    let mut v = json!({"provider":"suno","operation":"upload","suno":{"title":"test"},
        "upload_path":path,"confirmed":true});
    assert!(request(&v).is_err());
    let review = create::validate(&v);
    assert_eq!(review["ok"], true, "{review}");
    let peaks = review["waveform"].as_array().unwrap();
    assert_eq!(peaks.len(), 150);
    assert!((peaks[0].as_f64().unwrap() - 31. / 32768.).abs() < 1e-7);
    v["upload_sha256"] = review["upload_sha256"].clone();
    let (tool, args) = create::payload(&v, &j.id).unwrap();
    assert_eq!(tool, "audio-upload-create");
    assert_eq!(args, json!({"title":"test"}));
    let clip = Uuid::new_v4().to_string();
    let mut calls = 0;
    let job = j
        .submit(&v, || {
            upload::send(
                &v,
                args.clone(),
                |tool, input| {
                    calls += 1;
                    if calls == 1 {
                        assert_eq!(tool, "audio-upload-create");
                        assert_eq!(input, args);
                        Ok(json!({"id":clip,"upload_url":"https://storage.example/object?secret",
                "upload_page_url":"https://storage.example/browser?secret"}))
                    } else {
                        assert_eq!(tool, "audio-upload-complete");
                        assert_eq!(input, json!({"id":clip}));
                        Ok(json!({"id":clip}))
                    }
                },
                |url, b| {
                    assert_eq!(url, "https://storage.example/object?secret");
                    assert_eq!(b, bytes.as_slice());
                    Ok(())
                },
            )
        })
        .unwrap();
    assert_eq!(calls, 2);
    assert!(job.get("waveform").is_none());
    assert_eq!(job["audio_ids"], json!([clip]));
    assert_eq!(job["paid"], false);
    assert!(!job.to_string().contains("secret"));
    assert!(!job.to_string().contains("private.wav"));
    assert_eq!(j.submit(&v, || panic!("duplicate upload")).unwrap(), job);
    let mut edited = bytes;
    *edited.last_mut().unwrap() ^= 1;
    fs::write(&path, edited).unwrap();
    let stale = journal(root.path())
        .submit(&v, || upload::send(&v, args, |_, _| panic!("opened session"), |_, _| panic!("sent bytes")))
        .unwrap();
    assert_eq!(stale["state"], "failed");
    let ready = refresh::poll(&j, |tool, args| {
        assert_eq!(tool, "audio-retrieve");
        assert_eq!(args, json!({"id":clip}));
        Ok(json!({"id":clip,"status":"complete","url":"secret"}))
    })
    .unwrap();
    assert_eq!(ready["state"], "ready");
    assert_eq!(ready["ready_audio_ids"], json!([clip]));
    assert!(!ready.to_string().contains("secret"));
}

fn video_price(cost: u64) -> V {
    json!({"dry_run":true,"credits":cost,"items":[{"credits":cost,"task":"text_to_video","model":"fixture","duration_s":5,"takes":1}]})
}

fn video_read(tool: &str, args: V) -> R<V> {
    match tool {
        "visuals-models" => Ok(video_catalog()),
        "account-me" => Ok(json!({"id":"owner"})),
        "video-create" if args["dry_run"] == true => Ok(video_price(20)),
        _ => panic!("Unexpected write"),
    }
}

#[test]
fn video_quotes_before_creation_and_refreshes_without_resubmission() {
    let root = tempfile::tempdir().unwrap();
    let j = journal(root.path());
    let mut v = json!({"provider":"suno","operation":"video","suno":{"prompt":"Rain","duration_s":5},
        "confirmed":true});
    assert!(request(&v).is_err());
    v["id"] = json!(j.id);
    v["video_credits"] = preview(root.path(), &v, video_read).unwrap()["credits"].clone();
    let (_, args) = create::payload(&v, &j.id).unwrap();
    let mut calls = 0;
    let job = j
        .submit(&v, || {
            visual(root.path(), &v, |tool, a| {
                if tool == "account-me" {
                    return video_read(tool, a);
                }
                if tool == "visuals-models" {
                    return Ok(video_catalog());
                }
                calls += 1;
                assert_eq!(tool, "video-create");
                assert_eq!(a["prompt"], "Rain");
                if calls == 1 {
                    assert_eq!(a["dry_run"], true);
                    assert_ne!(a["idempotency_key"], j.id);
                    Ok(video_price(20))
                } else {
                    assert_eq!(a, args);
                    Ok(json!({"id":"gen_abc","status":"processing","assets":[]}))
                }
            })
        })
        .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(job["video_id"], "gen_abc");
    assert_eq!(j.submit(&v, || panic!("duplicate video")).unwrap(), job);
    assert!(refresh::poll(&j, |_, _| Ok(json!({"jobs":[{"id":"gen_unrelated","status":"failed"}]}))).is_err());
    let ready = refresh::poll(&j,|tool,a|{
        assert_eq!(tool,"visuals-wait");
        assert_eq!(a["ids"],"gen_abc");
        Ok(json!({"jobs":[{"id":"gen_abc","status":"ready","credits_charged":20,
            "assets":[{"status":"ready","asset_id":"asset_123","url":"secret","suno_url":"https://suno.com/video/abc"}]}]}))
    }).unwrap();
    assert_eq!(ready["state"], "ready");
    assert_eq!(ready["suno_url"], "https://suno.com/video/abc");
    assert!(!ready.to_string().contains("secret"));
    assert_eq!(refresh::poll(&j, |_, _| panic!("already ready")).unwrap(), ready);
    let second = journal(root.path());
    v["id"] = json!(second.id);
    preview(root.path(), &v, video_read).unwrap();
    let changed = second
        .submit(&v, || {
            visual(root.path(), &v, |tool, a| {
                if tool == "account-me" {
                    return video_read(tool, a);
                }
                if tool == "visuals-models" {
                    return Ok(video_catalog());
                }
                assert_eq!(a["dry_run"], true);
                Ok(video_price(21))
            })
        })
        .unwrap();
    assert_eq!(changed["state"], "failed");
}

#[test]
fn new_operations_are_strictly_allowlisted() {
    let id = Uuid::new_v4().to_string();
    let other = Uuid::new_v4().to_string();
    let mut v = json!({"provider":"suno","confirmed":true});
    for (op, tool, args) in [
        ("speech", "speech-create", json!({"script":"Welcome","style":"warm","backing_music":false,"duration":15})),
        ("speech", "speech-create", json!({"prompt":"Introduce the programme","voice_id":"voice_1"})),
        ("sounds", "sounds-create", json!({"description":"rain","key":"C#m","tempo":112,"loop":true})),
        ("mashup", "audio-mashups-create", json!({"additional_audio_id":other,"controls":{"audio_influence":0}})),
    ] {
        v["operation"] = json!(op);
        v["suno"] = args.clone();
        if op == "mashup" {
            v["audio_id"] = json!(id);
        }
        let (route, mut sent) = create::payload(&v, "job").unwrap();
        assert_eq!(route, tool);
        let map = sent.as_object_mut().unwrap();
        assert_eq!(map.remove("idempotency_key"), Some(json!("job")));
        if op == "mashup" {
            assert_eq!(map.remove("id"), Some(json!(id)));
        }
        assert_eq!(sent, args);
        assert!(request(&v).unwrap());
    }
    v["suno"]["additional_audio_id"] = json!(id);
    assert!(request(&v).is_err());
    v.as_object_mut().unwrap().remove("audio_id");
    for (op, args) in [
        ("speech", json!({"script":"hi","prompt":"test"})),
        ("speech", json!({"prompt":"hello","negative_style":"x"})),
        ("speech", json!({"prompt":"x".repeat(2888),"backing_music":true})),
        ("speech", json!({"script":"yes","duration_strict":false})),
        ("speech", json!({"script":"yes","model":"invalid"})),
        ("video", json!({"prompt":"test","song_start_s":1})),
        ("video", json!({"prompt":"test","dry_run":false})),
        ("video", json!({"prompt":"test","aspect":"1:9"})),
        ("sounds", json!({"description":"test","tempo":301})),
        ("upload", json!({"file":{"download_url":"private"}})),
    ] {
        v["operation"] = json!(op);
        v["suno"] = args;
        assert!(create::payload(&v, "job").is_err(), "{v}");
    }
    let ResultData::Submitted(ids) = created(&json!({"clip_ids":[id,other,id]})).unwrap() else {
        panic!("Missing clip IDs")
    };
    assert_eq!(ids, vec![id, other]);
}

fn video_catalog() -> V {
    json!({"defaults":{"text_to_video":"fixture"},"models":[{"media_type":"video","audio":"optional",
        "tasks":["text_to_video","image_to_video","reference_to_video","extend"],"id":"fixture","label":"Example",
        "durations":[5,10],"resolutions":["a","b"],"max_duration_by_resolution":{"b":5},
        "aspects":["9:16"],"max_reference_images":2,"standard_discount_percent":20}]})
}

#[test]
fn image_review_access_receipts_and_multiple_ready_takes() {
    let root = tempfile::tempdir().unwrap();
    let j = journal(root.path());
    let mut v = json!({"provider":"suno","operation":"image","confirmed":true,
        "suno":{"prompt":"private brief","model":"still","aspect":"1:1"}});
    let catalog = json!({"defaults":{"text_to_image":"still"},"models":[
        {"id":"still","label":"Example","media_type":"image","tasks":["text_to_image"],"aspects":["1:1"],"url":"secret"},
        {"id":"other","media_type":"video","tasks":["text_to_video"]}]});
    let models = visuals::models(&json!({"media_type":"image"}), &catalog).unwrap();
    assert_eq!(models["models"].as_array().unwrap().len(), 1);
    assert!(!models.to_string().contains("secret"));
    assert!(request(&v).is_err());
    let (tool, args) = create::payload(&v, &j.id).unwrap();
    assert_eq!(tool, "image-create");
    assert!(access::check(tool, &args, &v, |_, _| Ok(json!({"tools":["video-create"]}))).is_some());
    assert!(access::check(tool, &args, &v, |_, _| Ok(json!({"tools":["image-create"]}))).is_none());
    let mut prices = 0;
    let mut fake = |name: &str, a: V| -> R<V> {
        if name == "account-me" {
            return Ok(json!({"profile":{"handle":"fixture"}}));
        }
        if name == "visuals-models" {
            return Ok(catalog.clone());
        }
        assert_eq!(name, tool);
        if a["dry_run"] == true {
            prices += 1;
            assert_ne!(a["idempotency_key"], j.id);
            assert_eq!(a["aspect"], "1:1");
            return Ok(
                json!({"dry_run":true,"credits":8,"items":[{"model":"still","model_label":"Example","takes":2,"credits":8,"task":"text_to_image"}]}),
            );
        }
        assert_eq!(a, args);
        Ok(json!({"id":"gen_image","url":"secret"}))
    };
    v["id"] = json!(j.id);
    let review = preview(root.path(), &v, &mut fake).unwrap();
    assert_eq!(review["takes"], 2);
    v["video_credits"] = review["credits"].clone();
    let job = j.submit(&v, || visual(root.path(), &v, &mut fake)).unwrap();
    assert_eq!(prices, 2);
    assert_eq!(job["state"], "submitted");
    assert_eq!(j.submit(&v, || panic!("duplicate image")).unwrap(), job);
    let ready=refresh::poll(&j,|name,a|{
        assert_eq!(name,"visuals-wait");
        assert_eq!(a["ids"],"gen_image");
        Ok(json!({"jobs":[{"id":"gen_image","status":"ready","assets":[
            {"status":"ready","media_type":"video","asset_id":"wrong"},
            {"status":"ready","media_type":"image","asset_id":"first","suno_url":"https://suno.com/image/first","url":"secret"},
            {"status":"ready","asset_id":"second","suno_url":"https://suno.com/image/second?secret"}]}]}))
    }).unwrap();
    assert_eq!(ready["asset_id"], "first");
    assert_eq!(ready["assets"][1]["asset_id"], "second");
    for denied in ["private brief", "secret", "wrong"] {
        assert!(!ready.to_string().contains(denied));
    }
}

#[test]
fn visual_choices_are_checked_before_pricing_and_preserved() {
    let root = tempfile::tempdir().unwrap();
    let mut v = json!({"provider":"suno","operation":"video","id":Uuid::new_v4().to_string()});
    for fields in [
        json!({"first_frame_asset_id":"start","last_frame_asset_id":"end","song_id":Uuid::new_v4().to_string(),
            "song_start_s":1.5,"lip_sync":false,"duration_s":5.0,"resolution":"b","speed":"standard","aspect":"9:16"}),
        json!({"reference_asset_ids":["a","b"]}),
        json!({"continues_asset_id":"clip"}),
    ] {
        v["suno"] = fields;
        v["suno"]["model"] = json!("fixture");
        v["suno"]["prompt"] = json!("Test");
        preview(root.path(), &v, |tool, mut args| {
            if tool == "account-me" {
                return video_read(tool, args);
            }
            if tool == "visuals-models" {
                return Ok(video_catalog());
            }
            assert_eq!(tool, "video-create");
            assert_eq!(args["dry_run"].take(), true);
            args.as_object_mut().unwrap().remove("dry_run");
            args.as_object_mut().unwrap().remove("idempotency_key");
            assert_eq!(args, v["suno"]);
            Ok(video_price(10))
        })
        .unwrap();
    }
    for mut options in [
        json!({"last_frame_asset_id":"end"}),
        json!({"reference_asset_ids":["a","b","c"]}),
        json!({"first_frame_asset_id":"../file"}),
        json!({"first_frame_asset_id":"start","continues_asset_id":"clip"}),
        json!({"duration_s":10,"resolution":"b"}),
        json!({"duration_s":7}),
        json!({"aspect":"1:1"}),
        json!({"resolution":"unknown"}),
        json!({"model":"unknown"}),
        json!({"lip_sync":true}),
        json!({"speed":"standard"}),
        json!({"song_id":Uuid::new_v4().to_string()}),
    ] {
        options["prompt"] = json!("Test");
        v["suno"] = options;
        let mut catalog = video_catalog();
        catalog["models"][0]["standard_discount_percent"] = V::Null;
        catalog["models"][0]["audio"] = json!("not_supported");
        assert!(
            preview(root.path(), &v, |tool, _| {
                assert_eq!(tool, "visuals-models");
                Ok(catalog.clone())
            })
            .is_err()
        );
    }
    v["operation"] = json!("image");
    for mut options in [
        json!({"takes":2}),
        json!({"aspect":"4:3"}),
        json!({"speed":"turbo"}),
        json!({"dry_run":false}),
        json!({"resolution":"a"}),
        json!({"idempotency_key":"reuse"}),
    ] {
        options["prompt"] = json!("Test");
        v["suno"] = options;
        assert!(create::payload(&v, "key").is_err());
    }
}

#[test]
fn a_known_visual_shortfall_stops_after_dry_run() {
    let root = tempfile::tempdir().unwrap();
    let v = json!({"id":Uuid::new_v4().to_string(),"provider":"suno","operation":"video","confirmed":true,"video_credits":20,"suno":{"prompt":"Fog"}});
    preview(root.path(), &v, video_read).unwrap();
    let result = visual(root.path(), &v, |tool, args| {
        let mut data = video_read(tool, args)?;
        if tool == "video-create" {
            data["visuals_credits_remaining"] = json!(19);
        }
        Ok(data)
    })
    .unwrap();
    assert!(matches!(result, ResultData::Failed("Insufficient Visuals credits. Nothing started.")));
}

#[test]
fn same_price_cannot_authorize_a_different_account_model_take_or_request() {
    let root = tempfile::tempdir().unwrap();
    let v = json!({"id":Uuid::new_v4().to_string(),"provider":"suno","operation":"video","confirmed":true,"video_credits":20,"suno":{"prompt":"Fog"}});
    assert!(matches!(visual(root.path(), &v, |_, _| panic!()).unwrap(), ResultData::Failed(_)));
    let review = preview(root.path(), &v, video_read).unwrap();
    assert!(!review.to_string().contains("owner"));
    let receipt = root.path().join("VisualQuotes").join(format!("{}.quote", uid(&v["id"]).unwrap()));
    assert_eq!(fs::metadata(&receipt).unwrap().len(), 32);
    let mut unrelated = v.clone();
    unrelated["id"] = json!(Uuid::new_v4().to_string());
    assert!(matches!(visual(root.path(), &unrelated, |_, _| panic!()).unwrap(), ResultData::Failed(_)));
    for (name, path, value) in [
        ("account-me", "/id", json!("other")),
        ("account-me", "/id", V::Null),
        ("video-create", "/items/0/model", json!("replacement")),
        ("video-create", "/items/0/takes", json!(2)),
        ("video-create", "/items/0/duration_s", json!(10)),
        ("video-create", "/items/0/credits", json!(21)),
        ("video-create", "/items/0/credits", V::Null),
    ] {
        let result = visual(root.path(), &v, |tool, args| {
            let mut data = video_read(tool, args)?;
            if tool == name {
                *data.pointer_mut(path).unwrap() = value.clone();
            }
            Ok(data)
        })
        .unwrap();
        assert!(matches!(result, ResultData::Failed(_)), "{path}");
    }
    let mut changed = v.clone();
    changed["suno"]["prompt"] = json!("Different");
    assert!(matches!(visual(root.path(), &changed, video_read).unwrap(), ResultData::Failed(_)));
    fs::write(&receipt, b"bad").unwrap();
    assert!(matches!(visual(root.path(), &v, |_, _| panic!()).unwrap(), ResultData::Failed(_)));
}

// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

fn set_main_volume(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let db = Args::new(params).f64_or_neg_infinity("db")?;
    if db > MAX_VOLUME_DB {
        return Err(format!("db must be at most +{MAX_VOLUME_DB}, got {db}").into());
    }
    let Some(main) = session.project.channels.iter_mut().find(|c| c.role == ChannelRole::Master) else {
        return Err("the project has no main channel".into());
    };
    main.volume = gain_of_db(db);
    let volume = main.volume;
    // A fader move, nothing else: a playing engine takes it as a message where it can (#763 › 4).
    session.sync.mixer_edits = vec![crate::ParamEdit {
        track: suhina_model::TrackId::MAIN,
        device: suhina_engine::MIXER_VOLUME,
        param: 0,
        value: volume,
        key: 0,
    }];
    Ok(json!({ "volume_db": to_db(volume) }))
}

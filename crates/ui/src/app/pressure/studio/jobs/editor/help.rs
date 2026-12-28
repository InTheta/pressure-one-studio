// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! What each option of Create does, from Suno's tool declarations, and the small mark that says it.
//! An option Suno's tools do not take, or the plan or model does not offer, is stated with its reason.
use super::*;
use crate::kit::{controls, element::hint_ink};
use egui::{Sense, Stroke, vec2};

/// What `key` of `operation` does. Empty for a field that needs no more words than its label.
pub(super) fn text(operation: &str, key: &str) -> &'static str {
    match (operation, key) {
        (_, "instrumental") => "Makes music without vocals. A chosen voice always sings, whatever this says.",
        ("speech", "script") => "The words to speak, exactly as written. Up to 5000 characters.",
        ("speech", "prompt") => "What the speech should say. Suno writes the words.",
        ("speech", "style") => {
            "How it is delivered, such as calm narrator, warm. With background music it describes that too."
        }
        ("speech", "backing_music") => "Keeps music under the speech. Off means no music at all.",
        ("speech", "voice_id") => "Speaks in one of your Suno voices, or one you loved. The voice must be ready.",
        ("speech", "model") => "Speech always uses Suno's default model. There is none to choose.",
        ("speech", "variety") => "How far Suno reinterprets the delivery.",
        ("sounds", "description") => "What the sound is, such as rain on a tin roof. Up to 500 characters.",
        ("sounds", "loop") => "A one-shot plays once. A loop repeats without a seam.",
        ("sounds", "tempo") => "Beats per minute, from 1 to 300. With Auto Suno chooses.",
        ("sounds", "key") => "The musical key. A small m marks a minor key. With Any key Suno chooses.",
        ("sounds", "title") => "Left empty, the title is the description.",
        ("sounds", "model") => "Suno chooses the model and the length of a sound.",
        ("image", "prompt") => "What the image shows.",
        ("video", "prompt") => {
            "What happens in the clip and how the camera moves. Name reference images as Image 1, Image 2 and so on."
        }
        (_, "first_frame_asset_id") => {
            "The clip opens on this image. Takes the ID of an image in your Suno library or of a preset character."
        }
        (_, "last_frame_asset_id") => "The clip ends on this image. It needs a start frame.",
        (_, "reference_asset_ids") => {
            "Images whose people, objects or style the clip keeps, in the order the prompt names them."
        }
        (_, "continues_asset_id") => {
            "Carries on from the last frame of one of your finished clips. The new clip holds only the continuation."
        }
        (_, "song_id") => "A Suno song to make the clip for. The part the clip covers becomes its soundtrack.",
        (_, "song_start_s") => "Where in the song the clip starts. With nothing set it starts at the beginning.",
        (_, "lip_sync") => {
            "Whether people on screen may mouth the words. It is never guaranteed, and Off asks that nobody sings."
        }
        (_, "resolution") => "Higher resolutions cost more visual credits a second and can limit the clip length.",
        (_, "duration_s") => "How long the clip is. The model and the resolution decide which lengths there are.",
        (_, "speed") => "Turbo is the usual speed. Standard costs less and takes longer.",
        (_, "aspect") => "The shape of the picture. Auto takes the first shape of the model.",
        (_, "character") => "Keeps the same person across clips.",
        (_, "style_guide") => "A look that Suno keeps across pictures.",
        ("cover", "lyrics") => {
            "The words to sing. The words of the source are not carried over: without any, the cover is instrumental unless a voice is chosen."
        }
        ("extend", "lyrics") => "The words of the continuation. Left empty, Suno carries on the words of the source.",
        (_, "lyrics") => "The words to sing, with section names in brackets. Up to 5000 characters.",
        (_, "description") => "Describe the song and Suno writes its lyrics and style. Up to 3000 characters.",
        (_, "style") => {
            "Genre, mood, tempo and instruments. An artist's name here makes the song fail. Up to 1000 characters."
        }
        (_, "negative_style") => {
            "Styles to steer away from, such as polka or accordion. Needs advanced controls in your Suno plan."
        }
        (_, "weirdness") => {
            "How far the result may drift from what is expected. Low stays conventional, high experiments. Needs advanced controls in your Suno plan."
        }
        (_, "style_influence") => {
            "How strongly the style is followed. Low reads it loosely, high keeps close to it. Needs advanced controls in your Suno plan."
        }
        ("", "audio_influence") => {
            "How closely the singing resembles the chosen voice. Needs a voice, and advanced controls in your Suno plan."
        }
        (_, "audio_influence") => {
            "How closely the result resembles the source. Low reinterprets it, high stays near it. Needs advanced controls in your Suno plan."
        }
        (_, "variety") => {
            "How far the style is reinterpreted before the song is made. Off uses it as written and Max departs from it. This is not a paid feature."
        }
        (_, "vocal_gender") => {
            "Asks for male or female vocals. A chosen voice comes first. Needs advanced controls in your Suno plan."
        }
        ("" | "speech", "duration") => {
            "A target from 15 to 360 seconds, not a promise. Suno cuts the result at this length unless Timing says otherwise."
        }
        (_, "duration") => "A target from 15 to 360 seconds, not a promise.",
        (_, "duration_guidance") => {
            "Sizes the words Suno writes to the duration. It is on unless you turn it off. Your own words are never rewritten."
        }
        (_, "duration_strict") => {
            "Cuts the result at the duration, which can end it abruptly. It is on unless you turn it off, and then the result may run over."
        }
        (_, "max_mode") => {
            "More compute to keep the whole song consistent, for a multiple of its normal credits. Off unless you turn it on. Needs a Suno plan with Max Mode. The plan check does not report it, so Suno may still refuse."
        }
        (_, "personalize") => "Suno's My taste setting, which follows what you listen to.",
        ("cover" | "extend", "title") => "Left empty, the result takes the title of the source.",
        (_, "title") => "Up to 256 characters.",
        (_, "workspace_id") => "The Suno workspace that files the result. A playlist is something else.",
        (_, "midi_upload_id") => {
            "A MIDI score for the song to play, already uploaded to Suno. Say in the description how to use it. Works with the models v6.1-wild, v6-wild and v6.1, never with a custom model."
        }
        (_, "custom_model_id") => {
            "One of your Suno custom models, in place of a listed one. Your plan must include it."
        }
        (_, "model") => "A model label your Suno plan lists. Left empty, Suno uses the default of your plan.",
        (_, "voice_id") => {
            "Sings with one of your Suno voices, or one you loved. A voice always sings, even with Instrumental."
        }
        _ => "",
    }
}

/// An "i" after a name. It explains the option under the pointer, or while it has the keys.
pub(super) fn info(ui: &mut Ui, name: &str, words: &str) {
    if words.is_empty() {
        return;
    }
    let (_, rect) = ui.allocate_space(vec2(14., controls::HEIGHT));
    let id = ui.scope_id().with(("create-info", name));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("About {name}")));
    ui.ctx().accesskit_node_builder(id, |node| node.set_description(words));
    let (at, ink) = (rect.center(), if response.hovered() { ui.visuals().text_color() } else { hint_ink() });
    let painter = ui.painter();
    painter.circle_stroke(at, 5.5, Stroke::new(1., ink));
    painter.circle_filled(at - vec2(0., 2.6), 0.8, ink);
    painter.line_segment([at - vec2(0., 0.6), at + vec2(0., 3.)], Stroke::new(1.3, ink));
    show_focus(ui, &response);
    if response.clicked() {
        response.request_focus();
    }
    if response.has_focus() {
        response.show_tooltip_text(words);
    } else {
        response.on_hover_text(words).on_disabled_hover_text(words);
    }
}

/// The name of an option in a row, with its mark.
pub(super) fn named(ui: &mut Ui, name: &str, words: &str) {
    let label = controls::text(ui, name);
    if !words.is_empty() {
        label.on_hover_text(words);
    }
    info(ui, name, words);
}

/// The small label over a field, with its mark.
pub(super) fn label(ui: &mut Ui, name: &str, words: &str) {
    if words.is_empty() {
        ui.small(name);
    } else {
        ui.horizontal(|ui| {
            ui.small(name).on_hover_text(words);
            info(ui, name, words);
        });
    }
}

/// An option without a choice: its name and what it is, `value`.
pub(super) fn stated(ui: &mut Ui, name: &str, value: &str, words: &str) {
    ui.horizontal(|ui| {
        named(ui, name, words);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            controls::note(ui, value).on_hover_text(words);
        });
    });
}

/// An option that cannot be set now, and why.
pub(super) fn unavailable(ui: &mut Ui, name: &str, words: &str, reason: &str) {
    stated(ui, name, "Unavailable", &format!("{reason}\n{words}"));
}

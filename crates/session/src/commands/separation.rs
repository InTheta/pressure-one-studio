// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline separation of arrangement clips.

use super::*;

const MODEL: Param = param("model", ParamType::Text, "Model id from separation.models");
const SOURCE: Param = param("clip", ParamType::Clip, "Arrangement audio clip id or unique name");
const MUTE: Param = optional("muteSource", ParamType::Bool, "Disable the source clip after splitting (default true)");
const MIX: Param = optional(
    "stemMix",
    ParamType::Numbers,
    "Add Stem EQ to each output. In model order give four dB values per stem: level (-24 to 12), low, mid, high (-12 to 12 each)",
);
const INSTALL: Policy = Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::UNHEARD };

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "separation.models",
        label: "List separation models, their stems, licenses and availability",
        params: &[],
        kind: CommandKind::READ,
        run: crate::separation::models,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "separation.addModel",
        label: "Install a local separation model from a manifest or the supported HTDemucs ONNX file",
        params: &[param("path", ParamType::Path(PathKind::File), "Local manifest.json or htdemucs_fp16weights.onnx")],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: crate::separation::add_model,
        policy: INSTALL,
    },
    CommandSpec {
        id: "separation.removeModel",
        label: "Remove an installed separation model and its files",
        params: &[MODEL],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: crate::separation::remove_model,
        policy: INSTALL,
    },
    CommandSpec {
        id: "separation.separate",
        label: "Separate an arrangement audio clip into stems offline",
        params: &[SOURCE, MODEL, MUTE, MIX],
        kind: CommandKind::EDIT,
        run: crate::separation::separate_clip,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "separation.splitBands",
        label: "Split an arrangement audio clip into Low, Mid and High frequency bands offline",
        params: &[SOURCE, MUTE, MIX],
        kind: CommandKind::EDIT,
        run: crate::separation::split_bands,
        policy: Policy::DEFAULT,
    },
];

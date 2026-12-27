// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline separation of arrangement clips.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[CommandSpec {
    id: "separation.splitBands",
    label: "Split an arrangement audio clip into Low, Mid and High frequency bands offline",
    params: &[
        param("clip", ParamType::Clip, "Arrangement audio clip id or unique name"),
        optional("mute_source", ParamType::Bool, "Disable the source clip after splitting (default true)"),
    ],
    kind: CommandKind::EDIT,
    run: crate::separation::split_bands,
    policy: Policy::DEFAULT,
}];

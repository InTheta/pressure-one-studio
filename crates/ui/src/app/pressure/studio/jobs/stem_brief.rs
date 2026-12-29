// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Prepare a single part locally. Neither a split nor a song generation is a substitute
//! for a provider's project-conditioned stem generator.
use super::*;
use panel::action;

impl Studio {
    pub(super) fn stem_brief(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new("New stem brief").show(ui, |ui| self.stem_controls(ui));
    }

    fn stem_controls(&mut self, ui: &mut Ui) {
        let Some(project) = self.context.as_ref() else {
            ui.small("Open a project to prepare a part.");
            return;
        };
        let Some(start) = project.start() else {
            ui.small("Select a time range or clips in the arrangement first.");
            return;
        };
        let label = ui.label("Part and direction");
        text_area(
            ui,
            egui::TextEdit::multiline(&mut self.jobs.stem_part)
                .desired_rows(2)
                .desired_width(ui.available_width())
                .char_limit(1000)
                .hint_text("Muted bass guitar, sparse offbeat accents…"),
        )
        .labelled_by(label.id);
        let part = self.jobs.stem_part.trim();
        let brief = format!(
            "One isolated part only: {part}. No backing track. Enter immediately at the selection boundary. {}",
            project.summary()
        );
        ui.label(&brief);
        ui.small(
            "Review track names before sharing. Text only. For a part that hears your mix, use Suno Studio separately.",
        );
        let reason = part.is_empty().then_some("Describe the part first");
        if action(ui, "Copy for Suno Studio", reason) {
            ui.ctx().copy_text(brief.clone());
            self.jobs.brief_start = Some(start);
            self.status = "Brief copied. Use Brief start when importing the take.".into();
        }
        ui.small("Replace the editable prompt below. Suno Sounds makes a short loop. Lyria receives a text request for a single part. Timing and isolation are not guaranteed.");
        let unavailable =
            (!editor::sounds_available(&self.jobs.account)).then_some("Check your Suno plan for Sounds first");
        let long = (brief.chars().count() > 500).then_some("Suno Sounds takes at most 500 characters");
        if action(ui, "Use in Suno Sounds", reason.or(unavailable).or(long)) {
            self.jobs.editor.stage_loop(&brief, project);
            self.jobs.suno = true;
            self.jobs.picker = Value::Null;
            self.jobs.brief_start = Some(start);
            self.invalidate_job();
            self.status = "Loop drafted locally. Review the sound and cost before submitting.".into();
        } else if action(
            ui,
            "Use in Lyria",
            reason.or((brief.chars().count() > 4000).then_some("Lyria takes at most 4000 characters")),
        ) {
            self.jobs.brief_start = Some(start);
            self.prompt = brief;
            self.jobs.suno = false;
            self.invalidate_job();
            self.status = "Part drafted locally. Review the prompt and cost before submitting.".into();
        }
    }
}

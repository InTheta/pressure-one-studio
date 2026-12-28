// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A local video scratchpad. Never modifies a project, transport or source.
mod media;
#[cfg(test)]
mod tests;
use egui::{Context, Slider, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::{
    path::PathBuf,
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    picker: Option<bool>,
    job: Option<JoinHandle<media::Result<Option<media::Preview>>>>,
    message: &'static str,
    clip: Option<media::Preview>,
    texture: Option<(usize, TextureHandle)>,
    cursor: f64,
    start: f64,
    end: f64,
    playing: Option<Instant>,
}

impl super::App {
    /// Requests the native picker for opening (false) or saving a copy (true).
    pub fn take_video_picker(&mut self) -> Option<bool> {
        self.video.picker.take()
    }

    /// Complete a native video picker request without blocking the UI on decoding.
    pub fn video_file(&mut self, path: PathBuf, save: bool) {
        let panel = &mut self.video;
        if panel.job.is_some() {
            return;
        }
        panel.playing = None;
        if save {
            let Some(source) = panel.clip.as_ref().map(|c| c.source.clone()) else { return };
            let (start, end) = (panel.start, panel.end);
            panel.message = "Encoding copy…";
            panel.job = Some(std::thread::spawn(move || source.trim(start, end, &path).map(|()| None)));
        } else {
            panel.clip = None;
            panel.texture = None;
            panel.message = "Reading preview…";
            panel.job = Some(std::thread::spawn(move || media::load(path).map(Some)));
        }
    }
}

impl Panel {
    pub fn draw(&mut self, ctx: &Context) {
        if self.job.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = self.job.take()
        {
            match job.join().unwrap_or(Err("Video worker stopped.")) {
                Ok(Some(clip)) => {
                    self.end = clip.source.duration;
                    self.cursor = 0.;
                    self.start = 0.;
                    self.texture = None;
                    self.clip = Some(clip);
                    self.message = "";
                }
                Ok(None) => self.message = "Saved a new MP4 copy.",
                Err(message) => self.message = message,
            }
        }
        if !self.open {
            return;
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut open = true;
        egui::Window::new("Video preview and trim").open(&mut open).default_width(460.).vscroll(true).show(ctx, |ui| {
            if ui.add_enabled(self.job.is_none(), egui::Button::new("Open video…")).clicked() {
                self.picker = Some(false);
            }
            ui.small("Local MP4, MOV, MKV or WebM · 0.1–120 s · 512 MiB · 4096 px per side.");
            ui.small("Requires FFmpeg and ffprobe on PATH.");
            if !self.message.is_empty() {
                ui.label(self.message);
            }
            ui.add_enabled_ui(self.job.is_none(), |ui| self.editor(ui));
        });
        self.open = open;
        if !open {
            self.playing = None;
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let Some(clip) = &self.clip else { return };
        let duration = clip.source.duration;
        if let Some(time) = self.playing {
            let now = Instant::now();
            self.cursor = (self.cursor + now.duration_since(time).as_secs_f64()).min(self.end);
            self.playing = (self.cursor < self.end).then_some(now);
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        let index = ((self.cursor * media::FPS as f64) as usize).min(clip.frames.len() / media::FRAME - 1);
        if self.texture.as_ref().is_none_or(|(i, _)| *i != index) {
            let image = egui::ColorImage::from_rgb(
                [media::WIDTH, media::HEIGHT],
                &clip.frames[index * media::FRAME..(index + 1) * media::FRAME],
            );
            self.texture = Some((index, ui.ctx().load_texture("Video trim", image, TextureOptions::LINEAR)));
        }
        let w = ui.available_width().min(720.);
        if let Some((_, tex)) = &self.texture {
            ui.image((tex.id(), vec2(w, w * 9. / 16.)));
        }
        ui.small(if clip.peaks.is_empty() {
            "Silent preview · 6 fps · No audio stream"
        } else {
            "Silent preview · 6 fps · First audio track retained on export"
        });
        let (rect, response) = ui.allocate_exact_size(vec2(w, 60.), egui::Sense::click_and_drag());
        let x = |s: f64| rect.left() + w * (s / duration) as f32;
        if (response.clicked() || response.dragged())
            && let Some(p) = response.interact_pointer_pos()
        {
            self.cursor = duration * f64::from(((p.x - rect.left()) / w).clamp(0., 1.));
            self.playing = None;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
        painter.rect_filled(
            egui::Rect::from_min_max(pos2(x(self.start), rect.top()), pos2(x(self.end), rect.bottom())),
            2.,
            ui.visuals().selection.bg_fill,
        );
        for (i, &v) in clip.peaks.iter().enumerate() {
            let y = rect.center().y;
            painter.vline(
                rect.left() + w * i as f32 / clip.peaks.len() as f32,
                y - v * 28.0..=y + v * 28.0,
                (1., ui.visuals().text_color()),
            );
        }
        painter.vline(x(self.cursor), rect.y_range(), (2., egui::Color32::ORANGE));
        if ui.add(Slider::new(&mut self.cursor, 0.0..=duration).suffix(" s").text("Position")).changed() {
            self.playing = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(if self.playing.is_some() { "Pause" } else { "Play range" }).clicked()
                && self.playing.take().is_none()
            {
                if self.cursor < self.start || self.cursor >= self.end {
                    self.cursor = self.start;
                }
                self.playing = Some(Instant::now());
            }
            if ui.add_enabled(self.cursor <= self.end - 0.05, egui::Button::new("Set in")).clicked() {
                self.start = self.cursor;
                self.playing = None;
            }
            if ui.add_enabled(self.cursor >= self.start + 0.05, egui::Button::new("Set out")).clicked() {
                self.end = self.cursor;
                self.playing = None;
            }
            if ui.button("Full range").clicked() {
                self.start = 0.;
                self.end = duration;
                self.playing = None;
            }
        });
        ui.label(format!("{:.2} – {:.2} s · {:.2} s selected", self.start, self.end, self.end - self.start));
        if ui.button("Save trimmed copy…").clicked() {
            self.picker = Some(true);
            self.playing = None;
        }
        ui.small("New MP4 · H.264 / AAC · up to 128 MiB · 3 minute timeout");
    }
}

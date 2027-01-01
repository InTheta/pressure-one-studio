// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local archives have their own prompt and worker, independent of sign-in and cloud transfers.
use super::*;

pub(super) enum Import {
    Review(PathBuf),
    Running(Receiver<Value>),
    Finished(Result<(PathBuf, String), &'static str>),
}

impl Account {
    pub(in crate::app) fn importing(&self) -> bool {
        self.import.is_some()
    }

    pub(in crate::app) fn ask_import(&mut self, path: PathBuf) {
        self.import.get_or_insert(Import::Review(path));
    }

    pub(super) fn draw_import(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.import.take() else { return };
        if let Import::Running(rx) = &state {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                reply => {
                    let reply = reply.unwrap_or_default();
                    let result = match reply["error"].as_str() {
                        Some("too_large") => Err("This archive exceeds the 512 MiB limit."),
                        Some("invalid_project" | "unsupported_media") => Err("Invalid or unsupported project archive."),
                        _ => reply["path"]
                            .as_str()
                            .map(PathBuf::from)
                            .filter(|p| {
                                reply["state"] == "copy_imported"
                                    && p.is_absolute()
                                    && suhina_session::is_project_file(p)
                            })
                            .map(|path| (path, reply["missingPlugins"].as_str().unwrap_or_default().to_owned()))
                            .ok_or("Could not confirm import. Check Music/Pressure/Cloud copies."),
                    };
                    state = Import::Finished(result);
                }
            }
        }
        let mut close = false;
        let modal = crate::kit::floating::modal(ctx, egui::Id::unique("import-copy")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(200., 380.));
            ui.heading("Import desktop copy");
            match &state {
                Import::Review(path) => {
                    ui.label(path.display().to_string());
                    ui.label("Only import a file from a source you trust. Opening a project can load plug-ins.");
                    ui.label("Unpack into a new folder in Music/Pressure/Cloud copies. The original stays unchanged.");
                    close = button(ui, "Cancel").clicked();
                    if button(ui, "Trust and unpack").clicked() {
                        let request = json!({
                            "op":"account","action":"import_copy","trusted":true,"path":path.to_str()
                        });
                        state = Import::Running(self.worker(request));
                        ctx.request_repaint();
                    }
                }
                Import::Running(_) => {
                    ui.spinner();
                    ui.label("Unpacking…");
                }
                Import::Finished(result) => {
                    match result {
                        Ok((path, missing)) => {
                            if !missing.is_empty() {
                                ui.strong(missing);
                            }
                            ui.label("Imported to a new folder. Open only if you trust its plug-ins.");
                            ui.label(path.display().to_string());
                            if button(ui, "Open in new tab").clicked() {
                                self.ready = Some(path.clone());
                                close = true;
                            }
                        }
                        Err(message) => {
                            ui.label(*message);
                        }
                    }
                    close |= button(ui, "Close").clicked();
                }
            }
        });
        if matches!(state, Import::Running(_)) || !(close || modal.should_close()) {
            self.import = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[derive(Debug)]
    struct Archive(PathBuf);
    impl egui::DroppedFile for Archive {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            panic!("must wait for trust")
        }
    }

    #[test]
    fn open_and_drop_require_trust_then_leave_the_copy_closed() {
        let archive = std::env::temp_dir().join("Demo.P1COPY");
        let path = std::env::temp_dir().join("Demo.p1proj");
        let mut app = App::new();
        app.request_open(archive.clone());
        let mut h = Harness::builder().allow_missing_glyphs().with_size((360., 600.)).build_ui_state(
            |ui, app: &mut App| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                let _ = app.dropped_files(ui);
                app.draw_account(ui.ctx());
            },
            app,
        );
        crate::kit::theme::install(&h.ctx);
        h.run();
        h.get_by_label("Cancel").click();
        h.run();
        assert!(!h.state().account.importing());
        assert!(h.state().account.wire.is_none());
        h.input_mut().dropped_files.push(std::sync::Arc::new(Archive(archive.clone())));
        h.step();
        h.run();
        assert!(h.state().account.wire.is_none());
        h.get_by_label("Trust and unpack").click();
        // The pending worker paints a spinner until the synthetic reply arrives.
        h.run_steps(4);
        let (request, tx) = h.state_mut().account.wire.take().unwrap();
        assert_eq!(request, json!({"op":"account","action":"import_copy","path":archive,"trusted":true}));
        tx.send(json!({"state":"copy_imported","path":path})).unwrap();
        h.run();
        assert!(h.state().open_request.is_none());
        h.get_by_label("Open in new tab").click();
        h.run();
        assert!(matches!(&h.state().open_request,Some((file,OpenAs::NewTab)) if file == &path));
    }
}

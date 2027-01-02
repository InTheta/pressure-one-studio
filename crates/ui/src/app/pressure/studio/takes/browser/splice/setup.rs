// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What to install from Splice, what each part is for, and which parts this computer has.
use super::find::{Found, Os, looking};
use super::*;

pub(super) const INSTRUMENT: &str = "Splice INSTRUMENT";
pub(super) const BRIDGE: &str = "Splice Bridge";

/// Whether two plug-in names are one, with or without their spaces.
pub(super) fn same(a: &str, b: &str) -> bool {
    fn plain(name: &str) -> impl Iterator<Item = u8> + '_ {
        name.bytes().filter(|b| *b != b' ').map(|b| b.to_ascii_lowercase())
    }
    plain(a).eq(plain(b))
}

/// What is known of one part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    /// On the disk, and not in the plug-in list yet.
    Scan,
    Missing,
    /// Splice lists Windows and macOS only.
    NotHere,
}

impl State {
    fn words(self) -> &'static str {
        match self {
            Self::Ready => "Found",
            Self::Scan => "Installed. Scan plug-ins to use it",
            Self::Missing => "Not found",
            Self::NotHere => "Not made for this system",
        }
    }
}

const WEBSITE: &str = "https://splice.com/";

/// A part's name, what it is for, the words of its link and the page it opens.
const PARTS: [(&str, &str, &str, &str); 4] = [
    (
        "Splice desktop app",
        "Needed. Search, license and download samples there. They appear here.",
        "Get Splice",
        "https://splice.com/download",
    ),
    (
        "Splice INSTRUMENT",
        "Optional plug-in. Close Pressure One, install the VST3, then scan plug-ins.",
        "Get INSTRUMENT",
        "https://splice.com/instrument",
    ),
    (
        "Splice Bridge",
        "Optional plug-in for catalog previews in the project's tempo and key. Install it in the desktop app under Apps & Plug-ins.",
        "Bridge steps",
        "https://support.splice.com/en/articles/8652856-how-do-i-install-splice-bridge",
    ),
    (
        "Splice Create",
        "Optional separate app. Its WAV and MP3 exports can be browsed here.",
        "Get Splice Create",
        "https://splice.com/create",
    ),
];

fn states(found: &Found, plugins: &[BrowserItem], os: Os) -> [State; 4] {
    let listed = |name: &str| plugins.iter().any(|p| same(&p.name, name));
    let part = |ready: bool, on_disk: bool| match () {
        () if ready => State::Ready,
        () if on_disk => State::Scan,
        () if os == Os::Linux => State::NotHere,
        () => State::Missing,
    };
    [
        part(found.apps[0].is_some(), false),
        part(listed(INSTRUMENT), found.instrument),
        part(listed(BRIDGE), found.bridge),
        part(found.apps[1].is_some(), false),
    ]
}
/// Lists the parts with their state and a link each. A link opens only when it is pressed.
pub(super) fn parts(ui: &mut Ui, found: &Found, plugins: &[BrowserItem]) {
    parts_on(ui, found, plugins, Os::HERE);
}

fn parts_on(ui: &mut Ui, found: &Found, plugins: &[BrowserItem], os: Os) {
    if os == Os::Linux {
        ui.small("Splice makes its apps for Windows and macOS. Here, download sounds from the Splice website, or copy a Splice folder from another computer, then choose that folder.");
        let r = button(ui, "Open splice.com").on_hover_text(WEBSITE);
        show_focus(ui, &r);
        if r.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(WEBSITE));
        }
        return;
    }
    for ((name, what, get, url), state) in PARTS.into_iter().zip(states(found, plugins, os)) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(name);
            ui.small(state.words());
        });
        ui.small(what);
        if !matches!(state, State::Ready | State::Scan) {
            let r = button(ui, get).on_hover_text(url);
            show_focus(ui, &r);
            if r.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
    }
    ui.small("Sign in inside the Splice apps. Pressure One needs no Splice key or helper.");
}

/// The list on its own, for the setup guide.
#[derive(Default)]
pub(in crate::app::pressure) struct Checklist {
    found: Option<Found>,
    finding: Option<mpsc::Receiver<Found>>,
}

impl Checklist {
    /// Let a guide test deliver an empty disk scan at a specific frame.
    #[cfg(test)]
    pub(in crate::app::pressure) fn pending_test_scan(&mut self) -> impl FnOnce() + use<> {
        let (send, receive) = mpsc::channel();
        self.found = None;
        self.finding = Some(receive);
        move || send.send(Found::default()).unwrap()
    }

    /// Looks on the disk when it is first shown, on a thread of its own.
    pub(in crate::app::pressure) fn draw(&mut self, ui: &mut Ui, plugins: &[BrowserItem]) {
        if self.found.is_none() && self.finding.is_none() {
            self.finding = looking(ui.ctx());
            if self.finding.is_none() {
                self.found = Some(Found::default());
            }
        }
        if let Some(answer) = self.finding.as_ref().map(mpsc::Receiver::try_recv)
            && !matches!(answer, Err(mpsc::TryRecvError::Empty))
        {
            self.finding = None;
            self.found = Some(answer.unwrap_or_default());
        }
        match &self.found {
            Some(found) => parts(ui, found, plugins),
            None => {
                ui.small("Looking for Splice on this computer…");
            }
        }
    }

    pub(in crate::app::pressure) fn again(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn each_part_says_what_is_missing_and_what_only_needs_a_scan() {
        use State::{Missing, NotHere, Ready, Scan};
        let mut found = Found::default();
        assert_eq!(states(&found, &[], Os::Windows), [Missing; 4]);
        assert_eq!(states(&found, &[], Os::Linux), [NotHere; 4]);
        found.instrument = true;
        found.apps = [Some("a".into()), None];
        assert_eq!(states(&found, &[], Os::Mac), [Ready, Scan, Missing, Missing]);
        let item = |name: &str| BrowserItem {
            key: name.into(),
            name: name.into(),
            kind: crate::interaction::drop::ItemKind::Effect,
            plugin: true,
        };
        let plugins = [item("Splice INSTRUMENT"), item("SpliceBridge")];
        assert_eq!(states(&found, &plugins, Os::Windows), [Ready, Ready, Ready, Missing]);
    }

    #[test]
    fn a_link_opens_its_official_page_only_when_pressed() {
        let mut h = Harness::builder().allow_missing_glyphs().with_size((360., 620.)).build_ui(|ui| {
            parts_on(ui, &Found::default(), &[], Os::Windows);
        });
        let opened = |h: &Harness<'_, ()>| {
            let mut urls = Vec::new();
            for command in &h.output().platform_output.commands {
                if let egui::OutputCommand::OpenUrl(open) = command {
                    urls.push(open.url.clone());
                }
            }
            urls
        };
        h.step();
        assert!(opened(&h).is_empty());
        for (_, _, label, url) in PARTS {
            assert!(url.starts_with("https://splice.com/") || url.starts_with("https://support.splice.com/"));
            h.get_by_label(label).click();
            h.step();
            assert_eq!(opened(&h), [url]);
            h.step();
        }
    }
}

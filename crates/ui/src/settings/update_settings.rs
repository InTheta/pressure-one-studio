// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings › Agents and updates › Updates, in lines of their own in the settings file
//! (`docs/spec/updates.md` › Settings).

use suhina_update::Channel;

/// The settings this module reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateSettings {
    /// Asks GitHub once per start whether a newer build is out.
    pub check: bool,
    /// Opt in to installing a newer public release found during startup.
    pub auto_install: bool,
    /// Preserve upstream preferences for round trips. Pressure One always uses its public releases.
    pub channel: Channel,
    pub developer: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { check: true, auto_install: false, channel: Channel::Nightly, developer: false }
    }
}

impl UpdateSettings {
    /// The lines this module adds to the settings file.
    pub fn to_text(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        let channel = match self.channel {
            Channel::Nightly => "nightly",
            Channel::TestBuilds => "test_builds",
        };
        format!(
            "check_updates = {}\npressure_auto_install = {}\nupdate_channel = {channel}\ndeveloper_mode = {}\n",
            on(self.check),
            on(self.auto_install),
            on(self.developer)
        )
    }

    /// Reads one line of the settings file; `false` when the key and value are not one of these
    /// settings, so the caller goes on with its own.
    pub fn parse(&mut self, key: &str, value: &str) -> bool {
        match (key, value) {
            ("check_updates", "on" | "off") => self.check = value == "on",
            ("pressure_auto_install", "on" | "off") => self.auto_install = value == "on",
            ("update_channel", "nightly") => self.channel = Channel::Nightly,
            ("update_channel", "test_builds") => self.channel = Channel::TestBuilds,
            ("developer_mode", "on" | "off") => self.developer = value == "on",
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_read_back_what_they_write_and_check_by_default() {
        assert!(UpdateSettings::default().check);
        assert!(!UpdateSettings::default().auto_install);
        let settings =
            UpdateSettings { check: false, auto_install: true, channel: Channel::TestBuilds, developer: true };
        let mut read = UpdateSettings::default();
        for line in settings.to_text().lines() {
            let (key, value) = line.split_once(" = ").unwrap();
            assert!(read.parse(key, value), "{line}");
        }
        assert_eq!(read, settings);
        assert!(!read.parse("update_channel", "beta"));
    }

    #[test]
    fn upstream_settings_never_enable_automatic_installation() {
        let mut read = UpdateSettings::default();
        assert!(read.parse("update_channel", "test_builds"));
        assert!(read.parse("developer_mode", "on"));
        assert!(!read.parse("pressure_auto_install", "yes"));
        assert!(!read.auto_install);
    }
}

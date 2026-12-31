// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Explain missing desktop libraries before winit creates a window. These are loaded at
//! runtime, so even a successful ldd check cannot rule out a keyboard initialisation panic.

use std::process::Command;
use winit::platform::{wayland::EventLoopBuilderExtWayland, x11::EventLoopBuilderExtX11};

type Library = (&'static str, &'static str);
const KEYBOARD: Library = ("libxkbcommon.so.0", "libxkbcommon0");
const X11: &[Library] = &[
    KEYBOARD,
    ("libxkbcommon-x11.so.0", "libxkbcommon-x11-0"),
    ("libX11.so.6", "libx11-6"),
    ("libX11-xcb.so.1", "libx11-xcb1"),
    ("libXcursor.so.1", "libxcursor1"),
    ("libXi.so.6", "libxi6"),
    ("libXrender.so.1", "libxrender1"),
];
const WAYLAND: &[Library] = &[KEYBOARD, ("libwayland-client.so.0", "libwayland-client0")];

#[derive(Debug, PartialEq)]
enum Backend {
    X11,
    Wayland,
}

fn available(soname: &str) -> bool {
    // Match the versioned and development names used by x11-dl and wayland-sys.
    dlopen2::raw::Library::open(soname).is_ok()
        || soname.rsplit_once('.').is_some_and(|(name, _)| dlopen2::raw::Library::open(name).is_ok())
}

fn choose(x: bool, wayland: bool, glow: bool, debian: bool, load: impl Fn(&str) -> bool) -> Result<Backend, String> {
    if !x && !wayland {
        return Err("Pressure One needs a graphical desktop. Open it from an X11 or Wayland session.".into());
    }
    // Prefer X11 (including XWayland) because plug-in editors need an X11 parent.
    let mut missing = Vec::new();
    for (present, backend, libraries) in [(x, Backend::X11, X11), (wayland, Backend::Wayland, WAYLAND)] {
        if !present {
            continue;
        }
        let mut required = libraries.to_vec();
        // The Vulkan renderer does not require the OpenGL stack. On X11 glutin
        // can use either GLX or EGL. Wayland's OpenGL surfaces need EGL.
        if glow {
            if backend == Backend::Wayland {
                required.push(("libwayland-egl.so.1", "libwayland-egl1"));
                required.push(("libEGL.so.1", "libegl1"));
            } else if !load("libGL.so.1") && !load("libEGL.so.1") {
                required.push(("libGL.so.1", "libgl1"));
            }
        }
        let mut complete = true;
        for library in required {
            if !load(library.0) {
                complete = false;
                if !missing.contains(&library) {
                    missing.push(library);
                }
            }
        }
        if complete {
            return Ok(backend);
        }
    }
    let files = missing.iter().map(|lib| lib.0).collect::<Vec<_>>().join(", ");
    let install = if debian {
        let packages = missing.iter().map(|lib| lib.1).collect::<Vec<_>>().join(" ");
        format!("Install these packages: {packages}.")
    } else {
        "Install the packages that provide these libraries.".into()
    };
    Err(format!("Pressure One could not load these desktop libraries: {files}.\n{install} Then reopen Pressure One."))
}

fn show(message: &str) {
    eprintln!("{message}");
    for (program, args) in [
        ("zenity", &["--error", "--no-markup", "--title=Pressure One", "--text", message][..]),
        ("kdialog", &["--title", "Pressure One", "--error", message][..]),
        ("notify-send", &["Pressure One", message][..]),
    ] {
        if Command::new(program).args(args).status().is_ok_and(|status| status.success()) {
            break;
        }
    }
}

pub(super) fn window(renderer: eframe::Renderer) -> Result<eframe::EventLoopBuilderHook, ()> {
    let present = |key| std::env::var(key).is_ok_and(|v| !v.is_empty());
    let x = present("DISPLAY");
    let wayland = present("WAYLAND_DISPLAY") || present("WAYLAND_SOCKET");
    let debian = std::path::Path::new("/etc/debian_version").is_file();
    let backend = choose(x, wayland, matches!(renderer, eframe::Renderer::Glow), debian, available)
        .map_err(|message| show(&message))?;
    Ok(Box::new(move |builder| match backend {
        Backend::X11 => {
            builder.with_x11();
        }
        Backend::Wayland => {
            builder.with_wayland();
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_require_the_usable_display_and_prefer_x11() {
        assert_eq!(choose(true, true, true, true, |_| true), Ok(Backend::X11));
        let no_x_keyboard = |name: &str| name != "libxkbcommon-x11.so.0";
        assert_eq!(choose(true, true, true, true, no_x_keyboard), Ok(Backend::Wayland));
        assert_eq!(choose(false, true, true, true, no_x_keyboard), Ok(Backend::Wayland));
        assert_eq!(choose(true, true, true, false, |name| !name.contains("wayland")), Ok(Backend::X11));
        assert!(choose(false, false, false, true, |_| true).is_err());
    }

    #[test]
    fn show_all_missing_libraries_once_and_use_local_package_names() {
        let absent = |name: &str| !name.contains("xkbcommon") && name != "libXi.so.6";
        let diagnostic = choose(true, true, false, true, absent).err().unwrap_or_default();
        assert_eq!(diagnostic.matches("libxkbcommon.so.0").count(), 1);
        assert!(diagnostic.contains("libxkbcommon-x11-0") && diagnostic.contains("libxi6"));
        let other = choose(true, false, false, false, absent).err().unwrap_or_default();
        assert!(other.contains("libxkbcommon-x11.so.0") && !other.contains("libxkbcommon-x11-0"));
        assert!(!other.contains("wayland"));
    }

    #[test]
    fn wayland_egl_is_only_required_for_glow() {
        let without_egl = |name: &str| !name.contains("EGL") && !name.contains("wayland-egl");
        assert_eq!(choose(false, true, false, false, without_egl), Ok(Backend::Wayland));
        assert!(choose(false, true, true, false, without_egl).is_err());
        assert_eq!(choose(true, false, true, false, without_egl), Ok(Backend::X11));
    }
}

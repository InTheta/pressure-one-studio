// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "probe")]
fn main() -> std::io::Result<()> {
    for (i, info) in suhina_device_registry::DEVICES.iter().enumerate() {
        let data = suhina_web::probe::run(i).unwrap_or_default();
        println!("{i} {} {:?} {}", info.id, info.role, suhina_device_registry::is_file_device(&info.id));
        let bytes: Vec<_> = data.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(format!("{i}.bin"), bytes)?;
    }
    Ok(())
}
#[cfg(not(feature = "probe"))]
fn main() {}

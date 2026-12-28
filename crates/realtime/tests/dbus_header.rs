// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(target_os = "linux")]

use zbus::{Message, message::Header, zvariant::serialized::Data};

#[test]
fn dbus_extensions_leave_known_flags_and_later_fields_intact() {
    let message = Message::method_call("/test", "Ping").unwrap().build(&()).unwrap();
    let data = message.data();
    for (code, flags) in [(1, 0x81), (42, 1), (255, 0x81)] {
        let mut bytes = data.bytes().to_vec();
        assert_eq!(bytes[16], 1, "first field is the object path");
        bytes[16] = code;
        bytes[2] = flags;
        let encoded = Data::new(bytes, data.context());
        let (header, _): (Header<'_>, _) = encoded.deserialize().unwrap();
        assert_eq!(header.primary().flags().bits(), 1);
        assert_eq!(header.path().is_some(), code == 1);
        assert_eq!(header.member().unwrap().as_str(), "Ping");
    }
}

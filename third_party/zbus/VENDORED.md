# zbus 5.19.0

This is the MIT-licensed library from [zbus 5.19.0](https://crates.io/crates/zbus/5.19.0)
at upstream commit `7518d73db4dbf830ec1c9c43865bf8aeae9a8ffd`. The published crate
SHA-256 is `5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`.
Retain LICENSE, README.md, src and the normalized manifest without the example,
test and benchmark targets.

## Why this patch exists

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html)
is fixed upstream in 6.9.0. AccessKit Unix 0.24 and AT-SPI 0.13 still require
zbus 5, as does the Linux rtkit client. The workspace patch covers all three.

The local changes in src/message follow the D-Bus extension rules and
[the upstream fix](https://github.com/z-galaxy/zbus/pull/2251). FieldCode maps
unrecognized codes to Unknown. Fields consumes the variant and skips that entry.
PrimaryHeader discards undefined flag bits while keeping known bits. The wire
format and the public API are unchanged.

Run `cargo test --locked -p suhina-realtime --test dbus_header` on Linux.
The fixture decodes headers in memory without connecting to a bus.

## Removal

Check new RustSec reports against this path dependency manually while it is
vendored. Remove this directory, its workspace exclusion and crates.io patch
once the dependency graph accepts a fixed release. Regenerate Cargo.lock,
check the full target graph for older zbus versions, run the header regression
and rerun `cargo deny --locked check`.

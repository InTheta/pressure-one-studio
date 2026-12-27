# Pressure One portable packages

Use Python 3.11 or newer on the target OS and a clean checkout. Build the five
programs from the same commit for the same architecture. From the repository root,
with the default Cargo target directories and the native dependencies installed,
run the following in a POSIX shell. Linux also needs the OpenSSL and D-Bus
development headers and pkg-config for the worker.

```sh
set -eu
cargo build --release --locked -p suhina -p suhina-cli -p suhina-plugin-host -p suhina-lua-runner
cargo build --release --locked --manifest-path pressure-runtime/Cargo.toml
candidate=$(mktemp -d)
cp target/release/suhina target/release/suhina-cli target/release/suhina-plugin-host target/release/suhina-lua-runner pressure-runtime/target/release/pressure-runtime "$candidate/"
python3 pressure-runtime/unix-package-test.py
```

Choose linux or macos and x86_64 or arm64. Only thin 64-bit little-endian executable
headers are supported. Use a numeric three-part version and a fresh output path
outside the checkout, candidate and live installation. Replace the example values.

```sh
python3 pressure-runtime/unix-package.py linux x86_64 1.0.0 "$candidate" "$HOME/pressure-rehearsal" --dry-run
```

Dry runs create an unsigned directory tree, SHA256SUMS and source.zip. No signing
tool runs. The executable named Pressure sits beside all four helpers. Keep the
whole tree together. The worker and CLI locate each other by directory. Faust
libraries and licence notices come from the committed source archive. The package
uses the Windows pilot script's resource allowlist but excludes its Windows guide.
Review the full Git archive for publication rights and sensitive material before
distribution. Record the printed commit, build logs, toolchain and input hashes
separately. Header checks cannot prove binary provenance or runtime compatibility.

## Signing on a release machine

Run only the command for the native host with an authorised identity. Signing on
macOS contacts Apple's timestamp service. These commands do not publish artifacts.

```sh
python3 pressure-runtime/unix-package.py linux x86_64 1.0.0 "$candidate" "$HOME/pressure-linux" --sign "$GPG_FINGERPRINT"
python3 pressure-runtime/unix-package.py macos arm64 1.0.0 "$candidate" "$HOME/pressure-mac" --sign "$DEVELOPER_ID_APPLICATION"
```

Linux creates a portable tar.gz and signs SHA256SUMS covering both archives with
GnuPG. Supply a 40-digit hexadecimal fingerprint. Verify the detached signature
against an independently trusted fingerprint before checking files with
`sha256sum -c SHA256SUMS`. Extract in a fresh directory and launch `Pressure-One/Pressure`.

macOS requires a full Developer ID Application identity. The tool signs helpers
before the hardened app, verifies signatures and uses ditto to create the ZIP.
Only the plug-in host receives the library validation exception. The app gets
audio input permission. Confirm the bundle identifier com.intheta.pressure-one
with the release owner. Verify the extracted app with
`codesign --verify --deep --strict --verbose=2 "Pressure One.app"` and inspect
the TeamIdentifier using `codesign -dv --verbose=4 "Pressure One.app"`.
The ZIP and source checksum list have no detached signature on macOS. Notarisation,
stapling, Gatekeeper assessment and final repackaging are separate release steps.

Before release, test startup on a clean target machine, audio input, third-party
plug-in loading, Lua, Faust, the worker and CLI connection with a disposable
project. Check system library requirements and redistribute corresponding source.
No native launch, signature or notarisation is established by fixture tests.

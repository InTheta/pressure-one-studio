# CPAL 0.18.2

Source: crates.io cpal 0.18.2, upstream commit
e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7 in https://github.com/RustAudio/cpal.
License: Apache-2.0, preserved in LICENSE.

Local change: ASIO input and output reject only a repeated pair of buffer index
and driver timestamp, rather than every repeated index. Single-buffer drivers
otherwise deliver one callback and then stall. The helper's unit tests cover
single-buffer cycles, duplicate notifications, alternating buffers and clock reset.

Background: https://github.com/RustAudio/cpal/pull/1077 documented single-buffer
drivers; the later index-only duplicate guard reintroduced this incompatibility.
Silent hardware probe with the installed driver: one callback in three seconds
before the fix, 63 after it. See docs/spec/asio-host.md in the parent repository.

No driver-name checks or changes to the buffer addresses. See also the WASAPI and Linux ALSA changes below.

The WASAPI device's `description()` returns an error when the endpoint's property store cannot be
opened, as when a Bluetooth device goes away between listing and reading its name, instead of
panicking on it.

The ASIO Device keeps the whole `ASIOGetBufferSize` answer (smallest, largest, preferred and
granularity, `buffer_sizes()`) behind one lock shared by the descriptor's clones, and
`refresh_buffer_sizes()` asks the driver again (the loaded driver when it is the same one,
otherwise loaded for the call), so a size set in the driver's control panel after enumeration
shows. It returns a `LoadedDriver` that keeps the driver loaded while it lives, so the stream
built next uses it instead of loading it again. `kAsioBufferSizeChange` with a size other than
the stream's invalidates the stream as `kAsioResetRequest` does, with a static message (no
allocation in the driver's callback), so the application reopens it at the new size.

The ASIO Stream also exposes `control_panel()` on its retained driver so the
application's stream owner can open the active instance's settings without loading
another driver or launching an external executable.

The ASIO clock extension also rejects small backward readings as wrap events and
holds the last published instant until the raw clock catches up. This adapts the
arithmetic proposed in https://github.com/RustAudio/cpal/pull/1396 (head
0681c97ec3b27d9d1354197f03f1b68015835e0a, still unmerged when adopted).
Raw readings and the published floor are distinct: the former detect the 32-bit
millisecond wrap, while the latter clamps backward motion. The wrap condition is
written explicitly; arithmetic wraps without a debug overflow panic, as in #1374.
Tests cover backward readings, millisecond rounding, repeated reversals, duplicate
readings, the half-period boundary and genuine wraps. No device is opened by them.
This does not replace now()'s clock source, redesign cross-thread epoch handling,
or establish a fix for audible crackling or Windows endpoint failures.

On a future CPAL update, compare these clock tests and the existing local patches
with upstream before removing them. The upstream PR remains under review; this
is a locally maintained workaround, not an upstream-approved release change.

Linux ALSA playback and capture use a finite poll in the application. Keep the
deadline at least two negotiated periods for positive timeouts. Leave zero and
infinite waits alone. After a missed playback wakeup in Prepared or Running,
check avail_delay and use the usual full-period, error and timestamp checks.
A paused stream or capture timeout never synthesizes a ready event. The worker
records timeout states and writable periods in a bitset for control-thread
tracing. Preserve this patch when updating CPAL until upstream handles lost
POLLOUT after recovery. No change to PulseAudio or other hosts.
PipeWire's ALSA plugin can also stop waking poll() for good after an underrun it
did not report (seen with 1.0.5: state Running, avail EPIPE, then only timeouts).
After a missed wake-up the worker therefore feeds playback on its own short clock
(OwnClock), a quarter of a period, until 50 real wake-ups in a row. Eight
underruns without 500 good periods between them are reported as a backend error,
so that the application opens the output again.

For Linux playback, preserve the pending period across zero-frame writes and
EAGAIN before any frame is accepted. Repeatedly calling the application for
fresh audio would lose the pending samples and hide the stall from its output
watchdog. The timeout_tests module exercises this clock with a simulated server.

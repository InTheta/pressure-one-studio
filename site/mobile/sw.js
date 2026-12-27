// SPDX-License-Identifier: GPL-3.0-or-later
// Network only. Do not retain the studio shell, account data or projects.
self.addEventListener("fetch", event => {
  if (event.request.url.startsWith(self.registration.scope)) {
    event.respondWith(fetch(event.request, { cache: "no-store" }));
  }
});

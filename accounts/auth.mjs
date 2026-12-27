// SPDX-License-Identifier: GPL-3.0-or-later
import { AsyncLocalStorage } from "node:async_hooks";
import { betterAuth } from "better-auth";
import { bearer, emailOTP } from "better-auth/plugins";

const origin = "https://accounts.pressureone.app";
const routes = new Map([
  ["request", "/email-otp/send-verification-otp"],
  ["verify", "/sign-in/email-otp"],
  ["status", "/get-session"],
  ["logout", "/sign-out"],
]);

export function accounts({ database, secret, deliver, limit }) {
  const delivery = new AsyncLocalStorage();
  const auth = betterAuth({
    appName: "Pressure One", baseURL: origin, database, secret,
    logger: { disabled: true },
    session: { expiresIn: 30 * 86400, disableSessionRefresh: true },
    plugins: [
      bearer({ requireSignature: true }),
      emailOTP({
        otpLength: 8, expiresIn: 300, allowedAttempts: 5, storeOTP: "hashed",
        async sendVerificationOTP({ email, otp }) {
          // Better Auth can acknowledge the request even when its mail callback fails.
          const result = delivery.getStore();
          await deliver(email, otp);
          result.accepted = true;
        },
      }),
    ],
  });
  return async function handle({ action, email, code, token }, ip, mobile = false) {
    const route = routes.get(action);
    if (!route) return { error: "invalid" };
    const headers = { "content-type": "application/json", origin };
    let data;
    if (action === "request" || action === "verify") {
      if (typeof email !== "string" || email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return { error: "email" };
      email = email.toLowerCase();
      if (action === "verify" && !/^\d{8}$/.test(String(code))) return { error: "code" };
      if (!await limit(action, ip, email)) return { error: "limit" };
      data = action === "request" ? { email, type: "sign-in" } : { email, otp: String(code) };
    } else {
      if (typeof token !== "string" || !token || token.length > 1024) return { error: "expired" };
      headers.authorization = "Bearer " + token;
      if (action === "logout") data = {};
    }
    const receipt = { accepted: false };
    const response = await delivery.run(receipt, () => auth.handler(new Request(origin + "/api/auth" + route, {
      headers, method: data ? "POST" : "GET", body: JSON.stringify(data),
    })));
    if (response.status === 429) return { error: "limit" };
    if (!response.ok) return { error: response.status >= 500 ? "offline" : action === "verify" ? "code" : "invalid" };
    if (action === "request" && !receipt.accepted) return { error: "offline" };
    if (action === "verify") {
      const signed = response.headers.get("set-auth-token");
      return signed ? { token: signed } : { error: "offline" };
    }
    if (action === "status") {
      const session = await response.json();
      if (mobile && session?.user?.emailVerified && session.user.id) return { email: session.user.email, owner: session.user.id, expires: Date.parse(session.session.expiresAt) };
      return session?.user?.emailVerified ? { email: session.user.email } : { error: "expired" };
    }
    return { ok: true };
  };
}

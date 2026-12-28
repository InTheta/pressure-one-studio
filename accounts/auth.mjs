// SPDX-License-Identifier: GPL-3.0-or-later
import { AsyncLocalStorage } from "node:async_hooks";
import { betterAuth } from "better-auth";
import { bearer, emailOTP } from "better-auth/plugins";

const origin = "https://mobile.pressureone.app";
const routes = new Map([
  ["request", "/email-otp/send-verification-otp"],
  ["verify", "/sign-in/email-otp"],
  ["status", "/get-session"],
  ["password", "/sign-in/email"],
  ["forgot", "/email-otp/request-password-reset"],
  ["reset", "/email-otp/reset-password"],
  ["profile", "/update-user"],
  ["confirmAddress", "/email-otp/send-verification-otp"],
  ["newAddress", "/email-otp/request-email-change"],
  ["replaceAddress", "/email-otp/change-email"],
  ["logout", "/sign-out"],
]);

export function accounts({ database, secret, deliver, limit, google }) {
  const delivery = new AsyncLocalStorage();
  const auth = betterAuth({
    appName: "Pressure One", baseURL: origin, database, secret,
    emailAndPassword: {
      enabled: true, disableSignUp: true, requireEmailVerification: true,
      minPasswordLength: 12, maxPasswordLength: 128, revokeSessionsOnPasswordReset: true,
    },
    advanced: { cookies: { state: { name: "pressure-google-state" } } },
    account: { storeStateStrategy: "database", encryptOAuthTokens: true, accountLinking: { requireLocalEmailVerified: true } },
    socialProviders: google ? { google: {
      clientId: google.clientId, clientSecret: google.clientSecret, prompt: "select_account",
      mapProfileToUser(profile) {
        // Third-party addresses without a Workspace domain can change hands.
        if (profile.email_verified !== true || !(profile.email?.endsWith("@gmail.com") || profile.hd))
          throw Error("Use email verification instead");
        return { image: null };
      },
    } } : {},
    logger: { disabled: true },
    session: { expiresIn: 30 * 86400, disableSessionRefresh: true },
    plugins: [
      bearer({ requireSignature: true }),
      emailOTP({
        changeEmail: { enabled: true, verifyCurrentEmail: true },
        otpLength: 8, expiresIn: 300, allowedAttempts: 5, storeOTP: "hashed",
        async sendVerificationOTP({ email, otp, type }) {
          // Better Auth can acknowledge the request even when its mail callback fails.
          const result = delivery.getStore();
          await deliver(email, otp, type);
          result.accepted = true;
        },
      }),
    ],
  });
  async function handle({ action, email, code, token, password, name }, ip, mobile = false) {
    if (!mobile && !["request", "verify", "status", "logout"].includes(action)) return { error: "invalid" };
    const route = routes.get(action);
    if (!route) return { error: "invalid" };
    const headers = { "content-type": "application/json", origin };
    let data;
    if (["status", "logout", "profile", "newAddress", "replaceAddress", "confirmAddress"].includes(action)) {
      if (typeof token !== "string" || !token || token.length > 1024) return { error: "expired" };
      headers.authorization = "Bearer " + token;
    }
    if (action === "logout") data = {};
    else if (action === "profile") {
      if (typeof name !== "string" || !name.trim() || name.length > 60) return { error: "invalid" };
      data = { name: name.trim() };
    } else if (action !== "status") {
      if (typeof email !== "string" || email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return { error: "email" };
      email = email.toLowerCase();
      if (["verify", "reset", "newAddress", "replaceAddress"].includes(action) && !/^\d{8}$/.test(String(code))) return { error: "code" };
      if (["password", "reset"].includes(action) && (typeof password !== "string" || password.length < 12 || password.length > 128)) return { error: "invalid" };
      const sends = ["request", "forgot", "confirmAddress", "newAddress"].includes(action);
      if (!await limit(sends ? "request" : "verify", ip, email)) return { error: "limit" };
      if (action === "request" || action === "confirmAddress") data = { email, type: action === "request" ? "sign-in" : "email-verification" };
      if (action === "verify") data = { email, otp: String(code) };
      if (action === "password") data = { email, password };
      if (action === "forgot") data = { email };
      if (action === "reset") data = { email, password, otp: String(code) };
      if (action === "newAddress" || action === "replaceAddress") data = { newEmail: email, otp: String(code) };
    }
    const receipt = { accepted: false };
    const response = await delivery.run(receipt, () => auth.handler(new Request(origin + "/api/auth" + route, {
      headers, method: data ? "POST" : "GET", body: JSON.stringify(data),
    })));
    if (response.status === 429) return { error: "limit" };
    if (!response.ok) return { error: response.status >= 500 ? "offline" : action === "verify" ? "code" : "invalid" };
    if (action === "request" && !receipt.accepted) return { error: "offline" };
    if (action === "verify" || action === "password") {
      const signed = response.headers.get("set-auth-token");
      return signed ? { token: signed } : { error: "offline" };
    }
    if (action === "status") {
      const session = await response.json();
      if (mobile && session?.user?.emailVerified && session.user.id) return { email: session.user.email, name: session.user.name, owner: session.user.id, expires: Date.parse(session.session.expiresAt) };
      return session?.user?.emailVerified ? { email: session.user.email } : { error: "expired" };
    }
    if (action === "replaceAddress") {
      await auth.api.revokeOtherSessions({ headers: new Headers(headers) });
    }
    return { ok: true };
  }
  if (google) {
    handle.googleStart = async ip => {
      if (!await limit("verify", ip, "google/" + ip)) return null;
      return auth.handler(new Request(origin + "/api/auth/sign-in/social", {
        method: "POST", headers: { origin, "content-type": "application/json" },
        body: JSON.stringify({ provider: "google", callbackURL: origin + "/", disableRedirect: true }),
      }));
    };
    handle.googleCallback = (query, cookie) => auth.handler(new Request(
      origin + "/api/auth/callback/google?" + query, { headers: { cookie } }));
  }
  return handle;
}

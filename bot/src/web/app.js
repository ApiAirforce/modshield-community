"use strict";

const app = document.getElementById("app");
const userbox = document.getElementById("userbox");

const SECTIONS = [
  ["brand", "Server brand", "Per-server bot nickname and embed chrome (color/footer/icon). Global username stays ModShield — Discord has no per-server bot avatar."],
  ["link", "Link filter", "Delete non-whitelisted links, strike repeat offenders. Invite filter lives here too (filter_invites + allowlists)."],
  ["threat_urls", "Threat-URL intel", "Block phishing / Discord & Steam lookalike links (built-in list + extras). Independent of the link whitelist."],
  ["flood", "Flood / raid filter", "Catch cross-channel / burst / identical-content spam."],
  ["automod", "Content automod", "Blocklist, caps, mentions, emoji, zalgo, duplicates. Attachments: block_extensions (exe,bat), max_attachment_bytes, max_attachments."],
  ["jail", "Jail", "Escape-proof role-snapshot quarantine."],
  ["raid", "Raid protection", "Join gate + join-velocity lockdown."],
  ["antinuke", "Anti-nuke", "Strip a rogue admin mass-deleting / mass-banning. Set auto_snapshot true for rolling channel/role recovery snapshots."],
  ["ai", "AI moderation", "Context-aware LLM moderation (model + policy per server)."],
  ["mod", "Mod-log & escalation", "Mod-log channel, warn escalation, log_joins/log_leaves/log_message_deletes/log_role_changes."],
  ["reports", "Member reports", "Members use /report user reason → staff channel (+ optional Case note)."],
  ["watchlist", "Watchlist", "Flag users; staff get alerts on join/message. /watch add|remove|list. Set alert_channel_id."],
  ["webhooks", "Outbound webhooks", "POST JSON events (case, antinuke, report, threat, watch) to your HTTPS URL. Optional HMAC secret."],
  ["leveling", "Leveling & XP", "Earn XP for chatting, level up, and grant role rewards. Works on Discord and Telegram."],
  ["community_insights", "Community activity", "Messages, voice, joins, helpers (/stats /top /thanks). Optional member-count channel. Off by default."],
  ["reaction_roles", "Reaction roles", "Self-assign roles by reacting. Use the form or edit bindings JSON. Discord only."],
  ["welcome", "Welcome & goodbye", "Greet joiners, note leavers, and auto-assign roles on join. {user} and {server} placeholders. Discord + Telegram."],
  ["custom_commands", "Custom commands", "Define !commands and keyword replies. Use the form or edit commands JSON. Discord + Telegram."],
  ["social_alerts", "Social alerts", "YouTube / Reddit / RSS / GitHub. Discord + Telegram + Slack."],
  ["scheduled_messages", "Scheduled messages", "Recurring or one-shot posts. Use the form or edit messages JSON. Discord + Telegram."],
  ["temp_voice", "Temp voice channels", "Join-to-create hub. Owners can use !vc name / !vc limit / !vc lock / !vc unlock while in their room. Discord only."],
  ["giveaways", "Giveaways", "Reaction giveaways: use the form below to add one (or edit the giveaways JSON). Bot posts embed + 🎉. Re-roll: set reroll=true on an ended entry. Discord only."],
  ["starboard", "Starboard", "Messages that hit the emoji threshold are reposted to a board channel. Set channel_id, emoji (default ⭐), threshold. Discord only."],
  ["tickets", "Tickets", "Panel 🎫 opens a private channel under category_id. Optional allowed_role_ids (who may open; empty = all) and priority_rules (JSON: role→priority/category/prefix/support role). Support role optional. !close + optional transcript. Discord only."],
  ["verification", "Verification", "Reaction gate: set channel_id + verified_role_id (panel auto-posts). Or set message_id yourself. Optional unverified_role_id + strip_on_unreact. Discord only."],
  ["appeals", "Appeals", "Ban/jail appeals panel (📝). category_id + panel_channel_id; panel auto-posts. Opens private channel + Case note. !close. Discord only."],
  ["sticky", "Sticky messages", "Keep a fixed message at the bottom of one or more channels. Use the form to add channels, or edit the entries JSON. Discord only."],
];

/** Sidebar groups for Settings (keys must match SECTIONS). Order = nav order. */
const SECTION_GROUPS = [
  { id: "branding", label: "Branding", keys: ["brand"] },
  { id: "protection", label: "Protection", keys: ["link", "threat_urls", "flood", "automod", "raid", "antinuke", "jail"] },
  { id: "moderation", label: "Moderation", keys: ["ai", "mod", "reports", "watchlist", "webhooks", "verification", "appeals"] },
  { id: "community", label: "Community", keys: ["leveling", "community_insights", "welcome", "reaction_roles", "custom_commands", "social_alerts", "scheduled_messages"] },
  { id: "channels", label: "Channels & events", keys: ["temp_voice", "giveaways", "starboard", "tickets", "sticky"] },
];

const PROVIDERS = { discord: "Discord", google: "Google", github: "GitHub", apple: "Apple", telegram: "Telegram" };

let me = null; // /api/me payload (null = logged out)
let pub = {}; // /api/pubconfig
let authMode = "login"; // "login" | "register"
let currentServer = null; // selected server on the home view
/** @type {{ tab: string, settingsSection: string }} */
let sel = { tab: "settings", settingsSection: "brand" };

/** Survives Discord/Telegram OAuth redirects that land on `/` without the query. */
const PREFER_SERVER_KEY = "modshield_prefer_server";

init();

/** Capture `?server=` into memory + sessionStorage (works logged-out → OAuth → home). */
function capturePreferServerFromUrl() {
  try {
    const want = new URLSearchParams(location.search).get("server");
    if (want && want.trim()) {
      const id = want.trim();
      window.__preferServerId = id;
      try { sessionStorage.setItem(PREFER_SERVER_KEY, id); } catch (_) {}
      return;
    }
    if (!window.__preferServerId) {
      try {
        const stored = sessionStorage.getItem(PREFER_SERVER_KEY);
        if (stored) window.__preferServerId = stored;
      } catch (_) {}
    }
  } catch (_) {}
}

function clearPreferServer() {
  window.__preferServerId = null;
  try { sessionStorage.removeItem(PREFER_SERVER_KEY); } catch (_) {}
}

async function init() {
  const [meRes, pubRes] = await Promise.all([fetch("/api/me"), fetch("/api/pubconfig")]);
  me = meRes.status === 200 ? await meRes.json() : null;
  pub = pubRes.ok ? await pubRes.json().catch(() => ({})) : {};
  // Deep-link from Airforce admin / docs: ?server=<guild_id> (also after OAuth via sessionStorage)
  capturePreferServerFromUrl();
  window.addEventListener("hashchange", route);
  route();
}

// ── routing ──────────────────────────────────────────────────────────────────
function route() {
  const params = new URLSearchParams(location.search);
  // One-time flows that work regardless of the hash.
  if (params.has("reset")) return renderReset(params.get("reset"));
  if (params.has("invite")) return renderInviteAccept(params.get("invite"));
  if (!me) return renderLogin();

  renderChrome();
  const hash = location.hash.replace(/^#/, "");
  if (hash === "account") return renderAccount();
  if (hash === "teams") return renderTeams();
  if (hash === "admin") return renderAdmin();
  if (hash.startsWith("team/")) return renderTeamDetail(decodeURIComponent(hash.slice(5)));
  return renderHome();
}

function renderChrome() {
  const adminLink = me.user.is_operator ? `<a href="#admin">Admin</a>` : "";
  const imp = me.impersonation;
  userbox.innerHTML = `
    <nav class="topnav">
      <a href="#home">Servers</a>
      <a href="#teams">Teams</a>
      <a href="#account">Account</a>
      ${adminLink}
    </nav>
    <span class="me-name">${esc(me.user.name)}${imp ? ` <span class="pill warn">impersonating</span>` : ""}</span>
    <button class="ghost small" id="logout">Log out</button>`;
  document.getElementById("logout").onclick = async () => {
    await fetch("/api/logout", { method: "POST" });
    location.href = "/";
  };
  renderImpersonationBanner();
}

/** Sticky bar while viewing as another account (operator or team owner). */
function renderImpersonationBanner() {
  const existing = document.getElementById("impersonation-banner");
  const imp = me && me.impersonation;
  if (!imp) {
    if (existing) existing.remove();
    document.body.classList.remove("has-impersonation");
    return;
  }
  document.body.classList.add("has-impersonation");
  const via = imp.via === "team" ? "team owner" : "operator";
  const actor = imp.actor_name || imp.actor_id || "you";
  const html = `
    <div class="impersonation-inner">
      <span>Viewing as <strong>${esc(imp.target_name || me.user.name)}</strong>
        <span class="muted">· started by ${esc(actor)} (${esc(via)})</span></span>
      <button type="button" class="small" id="stop-impersonation">Stop impersonating</button>
    </div>`;
  if (existing) {
    existing.innerHTML = html;
  } else {
    const bar = document.createElement("div");
    bar.id = "impersonation-banner";
    bar.className = "impersonation-banner";
    bar.innerHTML = html;
    const main = document.querySelector("main");
    if (main) document.body.insertBefore(bar, main);
    else document.body.appendChild(bar);
  }
  const btn = document.getElementById("stop-impersonation");
  if (btn) btn.onclick = stopImpersonation;
}

async function stopImpersonation() {
  const r = await api("/api/impersonation/stop", { method: "POST" });
  if (!r.ok) {
    toast((r.body && r.body.error) || "could not stop impersonation", "err");
    return;
  }
  toast("Back to your account", "ok");
  me = await (await fetch("/api/me")).json();
  location.hash = "#home";
  route();
}

async function startImpersonation(url, label) {
  const who = label || "this user";
  if (!confirm(`View the dashboard as ${who}?\n\nYou keep their permissions until you stop. Account security settings are blocked while impersonating.`)) return;
  const r = await api(url, { method: "POST" });
  if (!r.ok) {
    toast((r.body && r.body.error) || "impersonation failed", "err");
    return;
  }
  toast(`Now viewing as ${r.body.target_name || who}`, "ok");
  me = await (await fetch("/api/me")).json();
  location.hash = "#home";
  route();
}

// ── login / register ──────────────────────────────────────────────────────────
/** Small brand icons (inline SVG) for OAuth buttons — all UI copy is English. */
const PROV_ICONS = {
  discord: `<svg class="prov-ico" viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M20.317 4.37a19.8 19.8 0 0 0-4.885-1.515.07.07 0 0 0-.075.037c-.21.375-.444.864-.608 1.25a18.3 18.3 0 0 0-5.487 0 12.6 12.6 0 0 0-.617-1.25.07.07 0 0 0-.075-.037A19.7 19.7 0 0 0 3.677 4.37a.07.07 0 0 0-.032.027C.533 9.046-.32 13.58.099 18.057a.08.08 0 0 0 .031.057 19.9 19.9 0 0 0 5.993 3.03.08.08 0 0 0 .084-.028 14 14 0 0 0 1.226-1.994.07.07 0 0 0-.041-.1 13.1 13.1 0 0 1-1.872-.892.07.07 0 0 1-.007-.117c.126-.094.252-.192.372-.292a.07.07 0 0 1 .074-.01c3.928 1.793 8.18 1.793 12.062 0a.07.07 0 0 1 .075.009c.12.098.246.198.373.293a.07.07 0 0 1-.006.117 12.3 12.3 0 0 1-1.873.891.07.07 0 0 0-.041.101c.36.698.772 1.363 1.225 1.993a.08.08 0 0 0 .084.029 19.8 19.8 0 0 0 6.002-3.03.08.08 0 0 0 .032-.054c.5-5.177-.838-9.674-3.549-13.66a.06.06 0 0 0-.031-.03zM8.02 15.33c-1.183 0-2.157-1.085-2.157-2.419 0-1.333.956-2.419 2.157-2.419 1.21 0 2.176 1.096 2.157 2.42 0 1.333-.956 2.418-2.157 2.418zm7.975 0c-1.183 0-2.157-1.085-2.157-2.419 0-1.333.955-2.419 2.157-2.419 1.21 0 2.176 1.096 2.157 2.42 0 1.333-.946 2.418-2.157 2.418z"/></svg>`,
  google: `<svg class="prov-ico" viewBox="0 0 24 24" aria-hidden="true"><path fill="#EA4335" d="M12 10.2v3.9h5.5c-.2 1.3-1.6 3.8-5.5 3.8-3.3 0-6-2.7-6-6s2.7-6 6-6c1.9 0 3.1.8 3.8 1.5l2.6-2.5C16.9 3.3 14.7 2.3 12 2.3 6.9 2.3 2.8 6.4 2.8 11.5S6.9 20.7 12 20.7c5.5 0 9.1-3.8 9.1-9.2 0-.6-.1-1.1-.2-1.6H12z"/><path fill="#34A853" d="M3.9 14.3l3.2-2.4c.9 2.5 2.8 3.4 4.9 3.4 1.2 0 2.3-.3 3.1-1l3.4 2.6c-2 1.9-4.6 3-7.5 3-4.4 0-8.1-2.9-9.5-6.9z"/><path fill="#4A90E2" d="M21.1 11.5c0-.6-.1-1.1-.2-1.6H12v3.9h5.5c-.3 1.3-1 2.3-2 3l3.4 2.6c2-1.9 3.2-4.7 3.2-7.9z"/><path fill="#FBBC05" d="M7.1 11.9c0-.7.1-1.4.3-2L4.2 7.5C3.4 8.9 2.9 10.5 2.9 12.2c0 1.7.5 3.3 1.4 4.7l3.2-2.5c-.3-.7-.4-1.5-.4-2.5z"/></svg>`,
  github: `<svg class="prov-ico" viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M12 2C6.48 2 2 6.58 2 12.26c0 4.52 2.87 8.35 6.84 9.7.5.1.68-.22.68-.48 0-.24-.01-.87-.01-1.7-2.78.62-3.37-1.37-3.37-1.37-.45-1.18-1.11-1.5-1.11-1.5-.91-.64.07-.63.07-.63 1 .07 1.53 1.06 1.53 1.06.89 1.56 2.34 1.11 2.91.85.09-.66.35-1.11.63-1.37-2.22-.26-4.56-1.14-4.56-5.07 0-1.12.39-2.03 1.03-2.75-.1-.26-.45-1.3.1-2.71 0 0 .84-.28 2.75 1.05A9.3 9.3 0 0 1 12 6.8c.85 0 1.71.12 2.51.35 1.9-1.33 2.74-1.05 2.74-1.05.55 1.41.2 2.45.1 2.71.64.72 1.03 1.63 1.03 2.75 0 3.94-2.34 4.8-4.57 5.06.36.32.68.95.68 1.92 0 1.38-.01 2.49-.01 2.83 0 .27.18.59.69.48A10.03 10.03 0 0 0 22 12.26C22 6.58 17.52 2 12 2z"/></svg>`,
  apple: `<svg class="prov-ico" viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M16.7 12.7c0-2.1 1.7-3.1 1.8-3.2-1-1.4-2.5-1.6-3-1.6-1.3-.1-2.5.8-3.1.8s-1.6-.7-2.7-.7c-1.4 0-2.7.8-3.4 2.1-1.5 2.5-.4 6.3 1 8.4.7 1 1.5 2.2 2.6 2.1 1-.04 1.4-.7 2.7-.7s1.6.7 2.7.7 1.8-1 2.5-2c.8-1.1 1.1-2.2 1.1-2.3-.02-.01-2.2-.8-2.2-3.3zM14.9 6.5c.6-.7 1-1.7.9-2.7-.9.04-1.9.6-2.5 1.3-.6.6-1 1.6-.9 2.5 1 .1 1.9-.5 2.5-1.1z"/></svg>`,
};

function oauthProviderButtons(mode) {
  // mode: "login" | "link" — English labels only; visibility from pubconfig
  const defs = [
    { key: "discord", href: mode === "link" ? "/api/link/discord" : "/api/login", label: mode === "link" ? "Link Discord" : "Continue with Discord", cls: "prov-discord" },
    { key: "google", href: mode === "link" ? "/api/link/google" : "/api/oauth/google/login", label: mode === "link" ? "Link Google" : "Continue with Google", cls: "prov-google" },
    { key: "apple", href: mode === "link" ? "/api/link/apple" : "/api/oauth/apple/login", label: mode === "link" ? "Link Apple" : "Continue with Apple", cls: "prov-apple" },
    { key: "github", href: mode === "link" ? "/api/link/github" : "/api/oauth/github/login", label: mode === "link" ? "Link GitHub" : "Continue with GitHub", cls: "prov-github" },
  ];
  return defs
    .filter(d => pub[d.key])
    .map(d => `<a class="prov-btn ${d.cls}" href="${d.href}">${PROV_ICONS[d.key] || ""}<span>${d.label}</span></a>`)
    .join("");
}

function loginFormHtml(isReg) {
  const oauthBtns = oauthProviderButtons("login");
  const hasTg = !!pub.telegram_bot_username;
  const hasSocial = !!(oauthBtns || hasTg);
  const socialBlock = hasSocial
    ? `<div class="providers">
        ${oauthBtns}
        ${hasTg ? `<div class="prov-tg-wrap" id="tg-login"></div>` : ""}
      </div>
      <p class="or"><span>or use email</span></p>`
    : "";
  const forgot = pub.email && !isReg ? `<p class="switch"><a href="#" id="au-forgot">Forgot password?</a></p>` : "";
  return `
    ${socialBlock}
    <form id="authform" class="authform">
      <input type="email" id="au-email" placeholder="Email" autocomplete="email" required />
      <input type="password" id="au-pw" placeholder="Password" autocomplete="${isReg ? "new-password" : "current-password"}" required minlength="8" />
      ${isReg ? `<input type="text" id="au-name" placeholder="Display name (optional)" />` : ""}
      <button type="submit">${isReg ? "Create account" : "Log in with email"}</button>
      <span class="msg err" id="au-msg"></span>
    </form>
    <p class="switch"><a href="#" id="au-switch">${isReg ? "Already have an account? Log in" : "Need an account? Register"}</a></p>
    ${forgot}`;
}

function wireLoginForm() {
  const isReg = authMode === "register";
  document.getElementById("au-switch").onclick = e => { e.preventDefault(); authMode = isReg ? "login" : "register"; route(); };
  document.getElementById("authform").onsubmit = submitAuth;
  const forgot = document.getElementById("au-forgot");
  if (forgot) forgot.onclick = e => { e.preventDefault(); renderForgot(); };
  if (pub.telegram_bot_username) mountTgWidget("tg-login", "/api/tg-callback");
}

function renderLogin() {
  userbox.innerHTML = "";
  const isReg = authMode === "register";
  app.innerHTML = `
    <div class="login">
      <h1>🛡️ ModShield Dashboard</h1>
      <p>${isReg ? "Create an account to manage your servers and groups." : "Log in to configure the servers and groups you manage."}</p>
      ${loginFormHtml(isReg)}
    </div>`;
  wireLoginForm();
}

async function submitAuth(e) {
  e.preventDefault();
  const msg = document.getElementById("au-msg");
  msg.textContent = "";
  const body = { email: document.getElementById("au-email").value.trim(), password: document.getElementById("au-pw").value };
  const nameEl = document.getElementById("au-name");
  if (nameEl && nameEl.value.trim()) body.display_name = nameEl.value.trim();
  const path = authMode === "register" ? "/api/auth/register" : "/api/auth/login";
  const r = await api(path, jsonPost(body));
  if (r.ok) { location.reload(); return; }
  msg.textContent = r.body.error || "Something went wrong";
}

function renderForgot() {
  userbox.innerHTML = "";
  app.innerHTML = `
    <div class="login">
      <h1>Reset your password</h1>
      <p>Enter your email and we'll send a reset link.</p>
      <form id="ff" class="authform">
        <input type="email" id="fe" placeholder="Email" autocomplete="email" required />
        <button type="submit">Send reset link</button>
        <span class="msg" id="fm"></span>
      </form>
      <p class="switch"><a href="#" id="fback">← Back to log in</a></p>
    </div>`;
  document.getElementById("fback").onclick = e => { e.preventDefault(); renderLogin(); };
  document.getElementById("ff").onsubmit = async e => {
    e.preventDefault();
    await api("/api/auth/forgot", jsonPost({ email: document.getElementById("fe").value.trim() }));
    const m = document.getElementById("fm");
    m.className = "msg ok";
    m.textContent = "If that email has an account, a reset link is on its way.";
  };
}

function renderReset(token) {
  userbox.innerHTML = "";
  app.innerHTML = `
    <div class="login">
      <h1>Set a new password</h1>
      <form id="rf" class="authform">
        <input type="password" id="rp" placeholder="New password" minlength="8" autocomplete="new-password" required />
        <button type="submit">Set password</button>
        <span class="msg err" id="rm"></span>
      </form>
    </div>`;
  document.getElementById("rf").onsubmit = async e => {
    e.preventDefault();
    const r = await api("/api/auth/reset", jsonPost({ token, password: document.getElementById("rp").value }));
    if (r.ok) { toast("Password updated — please log in", "ok"); location.href = "/"; }
    else document.getElementById("rm").textContent = r.body.error || "This reset link is invalid or has expired";
  };
}

// ── home: servers grouped by team + unclaimed ──────────────────────────────────
function allServers() {
  const list = [];
  for (const t of me.teams) {
    for (const g of t.guilds) {
      const writable = t.role === "owner" || t.role === "admin";
      const canModerate = writable || t.role === "moderator";
      list.push({
        ...g,
        teamId: t.id,
        teamName: t.name,
        role: t.role,
        writable,
        canModerate,
      });
    }
  }
  for (const g of me.unclaimed) {
    list.push({
      ...g,
      teamId: null,
      teamName: null,
      role: null,
      writable: true,
      canModerate: true,
    });
  }
  return list;
}

function renderHome() {
  const params = new URLSearchParams(location.search);
  if (params.get("verify")) { toast(verifyMsg(params.get("verify")), params.get("verify") === "ok" ? "ok" : "err"); stripQuery(); }
  const servers = allServers();
  if (!servers.length) {
    const invite = pub.discord_invite ? `<a class="prov-btn" href="${esc(pub.discord_invite)}" target="_blank" rel="noopener">Invite the bot to your Discord server</a>` : "";
    app.innerHTML = `<div class="card"><h2>No servers yet</h2>
      <p class="desc">You manage a server once you have <b>Manage Server</b> on a Discord guild the bot is in, are an admin of a Telegram group the bot moderates, or accept a team invite.</p>
      ${invite ? `<div class="providers" style="margin:14px 0">${invite}</div>` : ""}
      <p><a href="#account">Link a platform to your account →</a></p></div>`;
    return;
  }
  if (window.__preferServerId) {
    const wantId = String(window.__preferServerId);
    const pref = allServers().find(s => String(s.id) === wantId);
    if (pref) {
      currentServer = pref;
      clearPreferServer();
      try {
        const u = new URL(location.href);
        u.searchParams.delete("server");
        history.replaceState({}, "", u.pathname + u.search + u.hash);
      } catch (_) {}
    }
    // If the guild is not in the user's list yet, keep prefer for next render
    // (e.g. after linking Discord) — do not clear sessionStorage.
  }
  if (!currentServer || !servers.find(s => s.id === currentServer.id)) currentServer = servers[0];
  app.innerHTML = `<div class="cols"><nav class="guildlist" id="nav"></nav><section id="panel"></section></div>`;
  renderNav();
  renderServerPanel();
}

function renderNav() {
  const nav = document.getElementById("nav");
  let html = "";
  for (const t of me.teams) {
    if (!t.guilds.length) continue;
    html += `<h3><a class="navteam" href="#team/${encodeURIComponent(t.id)}">${esc(t.name)}</a> ${roleBadge(t.role)}</h3>`;
    for (const g of t.guilds) html += navItem(g);
  }
  if (me.unclaimed.length) {
    html += `<h3>Servers you administer</h3>`;
    for (const g of me.unclaimed) html += navItem(g);
  }
  nav.innerHTML = html;
  nav.querySelectorAll(".guild").forEach(b => b.onclick = () => {
    currentServer = allServers().find(s => s.id === b.dataset.id);
    sel.tab = "settings";
    sel.settingsSection = "brand";
    renderNav();
    renderServerPanel();
  });
}

function navItem(g) {
  const active = currentServer && currentServer.id === g.id ? "active" : "";
  return `<button class="guild ${active}" data-id="${esc(g.id)}">
    <span class="ico">${guildIcon(g)}</span><span class="gname">${esc(g.name)}</span>${platformTag(g)}</button>`;
}

function renderServerPanel() {
  const s = currentServer;
  const panel = document.getElementById("panel");
  const banner = s.writable
    ? ""
    : s.canModerate
      ? `<div class="banner">🛡️ Moderator via ${esc(s.teamName || "your team")} — settings read-only; you can act on strikes/jails</div>`
      : `<div class="banner">👁️ Viewing via ${esc(s.teamName || "your team")} — read-only</div>`;
  panel.innerHTML = `
    ${banner}
    <div class="tabs">
      ${["settings", "setup", "insights", "audit", "cases", "strikes", "jails"].map(t => `<button class="tab ${sel.tab === t ? "active" : ""}" data-tab="${t}">${cap(t)}</button>`).join("")}
    </div>
    <div id="content"><p class="loading">Loading…</p></div>`;
  panel.querySelectorAll(".tab").forEach(b => b.onclick = () => { sel.tab = b.dataset.tab; renderTab(); });
  renderTab();
}

async function renderTab() {
  const c = document.getElementById("content");
  c.innerHTML = `<p class="loading">Loading…</p>`;
  if (sel.tab === "settings") return renderSettings(c);
  if (sel.tab === "setup") return renderOnboarding(c);
  if (sel.tab === "insights") return renderInsights(c);
  if (sel.tab === "audit") return renderConfigAudit(c);
  return renderList(c, sel.tab);
}

async function renderOnboarding(c) {
  const gid = encodeURIComponent(currentServer.id);
  const res = await fetch(`/api/guilds/${gid}/onboarding`);
  if (!res.ok) return (c.innerHTML = errBox(await res.json().catch(() => ({}))));
  const d = await res.json();
  const rows = (d.items || []).map(it => `
    <div class="field onboarding-row ${it.ok ? "ok" : "todo"}">
      <label>${it.ok ? "✅" : "⬜"} ${esc(it.label)}</label>
      <span class="desc">${esc(it.hint || "")}</span>
    </div>`).join("");
  c.innerHTML = `
    <div class="card">
      <h2>Setup checklist</h2>
      <p class="desc">Progress: <b>${d.done ?? 0}/${d.total ?? 0}</b> (${d.percent ?? 0}%). Core items first; optional steps still count.</p>
      <div class="onboarding-bar"><div class="onboarding-fill" style="width:${Number(d.percent) || 0}%"></div></div>
      ${rows || `<p class="desc">No checklist items.</p>`}
      <div class="cardfoot"><button type="button" class="small" id="ob-refresh">Refresh</button>
      <button type="button" class="small" id="ob-settings">Open Settings</button></div>
    </div>`;
  document.getElementById("ob-refresh").onclick = () => renderOnboarding(c);
  document.getElementById("ob-settings").onclick = () => { sel.tab = "settings"; renderTab(); };
}

async function renderConfigAudit(c) {
  const gid = encodeURIComponent(currentServer.id);
  const res = await fetch(`/api/guilds/${gid}/config/audit?limit=80`);
  if (!res.ok) return (c.innerHTML = errBox(await res.json().catch(() => ({}))));
  const d = await res.json();
  const entries = d.entries || [];
  if (!entries.length) {
    c.innerHTML = `<div class="card"><h2>Config audit</h2><p class="desc">No config changes recorded yet. Saves, imports, and clones appear here.</p></div>`;
    return;
  }
  const rows = entries.map(e => {
    const when = e.unix ? new Date(e.unix * 1000).toLocaleString() : "?";
    const who = e.actor_label || e.actor_id || "?";
    return `<tr>
      <td>${esc(when)}</td>
      <td>${esc(who)}</td>
      <td><code>${esc(e.source || "")}</code></td>
      <td><code>${esc(e.action || "")}</code></td>
      <td><code>${esc(e.section || "")}</code></td>
    </tr>`;
  }).join("");
  c.innerHTML = `<div class="card"><h2>Config audit</h2>
    <p class="desc">Who changed which settings (last ${entries.length}).</p>
    <table><thead><tr><th>When</th><th>Who</th><th>Source</th><th>Action</th><th>Section</th></tr></thead>
    <tbody>${rows}</tbody></table></div>`;
}

function formatVoiceHours(secs) {
  const h = (Number(secs) || 0) / 3600;
  return h >= 10 ? h.toFixed(0) + "h" : h.toFixed(1) + "h";
}

async function renderInsights(c, daysOpt) {
  const gid = encodeURIComponent(currentServer.id);
  const maxDays = 90;
  let days = Number(daysOpt) || Number(c.dataset.days) || 7;
  days = Math.max(1, Math.min(days, maxDays));
  c.dataset.days = String(days);
  const [res, resA] = await Promise.all([
    fetch(`/api/guilds/${gid}/insights?days=${days}`),
    fetch(`/api/guilds/${gid}/community-insights?days=${days}`),
  ]);
  if (!res.ok) return (c.innerHTML = errBox(await res.json().catch(() => ({}))));
  const body = await res.json();
  const i = body.insights || {};
  const maxAllowed = body.insights_max_days || (body.premium ? 90 : 7);
  if (days > maxAllowed) {
    days = maxAllowed;
    c.dataset.days = String(days);
  }
  const actBody = resA.ok ? await resA.json() : {};
  const a = actBody.activity || {};
  const actOn = !!actBody.enabled;
  const byAction = i.by_action || {};
  const actionRows = Object.keys(byAction).length
    ? Object.entries(byAction).map(([k, v]) =>
        `<div class="field"><label>${esc(k)}</label><span><b>${v}</b></span></div>`).join("")
    : `<p class="desc">No cases in the last ${days} days.</p>`;
  const topMods = (i.top_moderators || []).map(m =>
    `<div class="field"><label>${esc(m.mod_id)}</label><span>${m.cases} case(s)</span></div>`).join("")
    || `<p class="desc">No moderators in this window.</p>`;
  const topMsg = (a.top_messagers || []).map((u, idx) =>
    `<div class="field"><label>#${idx + 1} <code>${esc(u.user_id)}</code></label><span>${u.count} msgs</span></div>`
  ).join("") || `<p class="desc">No message activity yet.</p>`;
  const topVoice = (a.top_voice || []).map((u, idx) =>
    `<div class="field"><label>#${idx + 1} <code>${esc(u.user_id)}</code></label><span>${formatVoiceHours(u.count)}</span></div>`
  ).join("") || `<p class="desc">No voice activity yet.</p>`;
  const topCh = (a.top_channels || []).map((ch, idx) =>
    `<div class="field"><label>#${idx + 1} <code>${esc(ch.channel_id)}</code></label><span>${ch.count} msgs</span></div>`
  ).join("") || `<p class="desc">No channel data yet.</p>`;
  const topHelp = (a.top_helpers || []).map((u, idx) =>
    `<div class="field"><label>#${idx + 1} <code>${esc(u.user_id)}</code></label><span>${u.count} helps</span></div>`
  ).join("") || `<p class="desc">No helpers yet (enable helpers_enabled + thanks emoji / /thanks).</p>`;
  const dayBtns = [7, 30, 90].map(d =>
    `<button type="button" class="ghost small insights-days ${d === days ? "active" : ""}" data-d="${d}" ${d > maxAllowed ? "disabled title=\"Premium for longer windows\"" : ""}>${d}d</button>`
  ).join(" ");
  const net = (a.joins || 0) - (a.leaves || 0);
  const communityCard = actOn
    ? `<div class="card">
        <h2>Community activity · ${esc(String(a.days || days))}d</h2>
        <p class="desc">Messages, voice hours, and member flow (Plan 23). Members use <code>/stats</code> · <code>/top</code> · <code>/privacy</code> · <code>/thanks</code>.</p>
        <div class="field"><label>Messages</label><span><b>${a.messages_total ?? 0}</b></span></div>
        <div class="field"><label>Voice</label><span><b>${formatVoiceHours(a.voice_seconds_total)}</b></span></div>
        <div class="field"><label>Joins / leaves</label><span><b>${a.joins ?? 0}</b> / <b>${a.leaves ?? 0}</b> · net ${net >= 0 ? "+" : ""}${net}</span></div>
      </div>
      <div class="card"><h2>Top messagers</h2>${topMsg}</div>
      <div class="card"><h2>Top voice</h2>${topVoice}</div>
      <div class="card"><h2>Top helpers</h2>${topHelp}</div>
      <div class="card"><h2>Top channels</h2>${topCh}</div>`
    : `<div class="card">
        <h2>Community activity</h2>
        <p class="desc">Off for this server. Enable <strong>Community activity</strong> under Settings to count messages, voice, and joins.</p>
      </div>`;
  c.innerHTML = `
    <div class="card">
      <h2>Moderation insights · last ${esc(String(i.days || days))} days</h2>
      <p class="desc">Window: ${dayBtns} ${body.premium ? "" : "· Free max " + maxAllowed + "d"}</p>
      <div class="field"><label>Cases (window)</label><span><b>${i.cases_in_window ?? 0}</b> · total stored ${i.cases_total ?? 0}</span></div>
      <div class="field"><label>Human vs automod</label><span>${i.human_cases ?? 0} human · ${i.automated_cases ?? 0} automated</span></div>
      <div class="field"><label>Active strikes</label><span>${i.active_strikes ?? 0}</span></div>
      <div class="field"><label>Active jails</label><span>${i.active_jails ?? 0}</span></div>
      <div class="field"><label>Premium</label><span>${body.premium ? `<span class="badge admin">Yes</span> · AI cap ${body.ai_daily_cap}/day` : `<span class="badge user">Free</span> · AI cap ${body.ai_daily_cap}/day`}</span></div>
    </div>
    <div class="card">
      <h2>By action</h2>
      ${actionRows}
    </div>
    <div class="card">
      <h2>Top moderators</h2>
      ${topMods}
    </div>
    ${communityCard}`;
  c.querySelectorAll(".insights-days").forEach(b => {
    b.onclick = () => renderInsights(c, Number(b.dataset.d));
  });
}

async function renderSettings(c) {
  const gid = encodeURIComponent(currentServer.id);
  const res = await fetch(`/api/guilds/${gid}/config`);
  if (!res.ok) return (c.innerHTML = errBox(await res.json().catch(() => ({}))));
  const cfg = await res.json();
  const sid = String(currentServer.id);
  const isTg = sid.startsWith("tg:");
  const isSlack = sid.startsWith("slack:");
  // TG/Slack: host-supported plugins only (no Discord-only reaction/voice/ticket suite).
  const sections = isTg
    ? SECTIONS.filter(([k]) => [
        "link", "threat_urls", "flood", "automod", "ai", "mod", "reports", "watchlist", "webhooks",
        "leveling", "community_insights", "welcome", "custom_commands", "social_alerts", "scheduled_messages",
      ].includes(k))
    : isSlack
      ? SECTIONS.filter(([k]) => [
          "link", "threat_urls", "flood", "automod", "ai", "mod", "reports", "watchlist", "webhooks",
          "leveling", "community_insights", "welcome", "custom_commands", "social_alerts", "scheduled_messages",
        ].includes(k))
      : SECTIONS;
  const canWrite = currentServer.writable;
  const sectionKeys = new Set(sections.map(([k]) => k));
  if (!sel.settingsSection) sel.settingsSection = "brand";
  if (sel.settingsSection === "__tools" && !canWrite) sel.settingsSection = "brand";
  if (sel.settingsSection !== "__tools" && !sectionKeys.has(sel.settingsSection)) {
    sel.settingsSection = sections[0] ? sections[0][0] : "brand";
  }

  const sectionCards = sections.map(([key, label, desc]) => {
    const fields = cfg[key] ? Object.entries(cfg[key]) : [];
    return `
    <div class="card settings-section" data-section="${key}" hidden>
      <h2>${label}</h2><p class="desc">${desc}</p>
      ${key === "brand" ? brandHelperHtml() : ""}
      ${key === "link" ? linkHelperHtml() : ""}
      ${key === "giveaways" ? giveawayFormHtml(canWrite) : ""}
      ${key === "tickets" ? ticketsHelperHtml(canWrite) : ""}
      ${key === "sticky" ? stickyFormHtml(canWrite, (cfg.sticky && cfg.sticky.entries) || []) : ""}
      ${key === "watchlist" ? arrayAddFormHtml("wl", canWrite, [
        ["user_id", "user_id"],
        ["reason", "reason"],
        ["added_by", "added_by (optional)", "dashboard"],
      ], "Add watch entry") : ""}
      ${key === "reaction_roles" ? arrayAddFormHtml("rr", canWrite, [
        ["message_id", "message_id"],
        ["emoji", "emoji (✅ or custom id)"],
        ["role_id", "role_id"],
      ], "Add binding") : ""}
      ${key === "custom_commands" ? arrayAddFormHtml("cc", canWrite, [
        ["trigger", "trigger (!rules → rules)"],
        ["response", "response text"],
        ["keyword", "keyword? (true/false)", "false"],
      ], "Add command") : ""}
      ${key === "social_alerts" ? arrayAddFormHtml("sa", canWrite, [
        ["platform", "youtube | reddit | rss | github", "youtube"],
        ["source", "UC… / subreddit / feed URL / owner/repo"],
        ["channel_id", "destination channel_id"],
        ["message", "template", "📢 New from {author}: {title}\\n{url}"],
      ], "Add watch") : ""}
      ${key === "scheduled_messages" ? arrayAddFormHtml("sm", canWrite, [
        ["channel_id", "channel_id"],
        ["text", "message text"],
        ["interval_minutes", "interval minutes (recurring)", "60"],
        ["once_at_unix", "once_at_unix (0 = recurring)", "0"],
      ], "Add schedule") : ""}
      <div class="fields">${fields.map(([k, v]) => fieldRow(key, k, v, canWrite)).join("")}</div>
      ${canWrite ? `<div class="cardfoot"><button class="small" data-save="${key}">Save ${label}</button><span class="msg" id="msg-${key}"></span></div>` : ""}
    </div>`;
  }).join("");

  const toolsPane = canWrite
    ? `<div class="settings-pane-item" data-pane="__tools" hidden>
        ${backupAndCloneCardHtml()}
        ${isTg || isSlack ? "" : structureRecoveryCardHtml()}
      </div>`
    : "";

  c.innerHTML = `
    <div class="settings-layout">
      <aside class="settings-nav" id="settings-nav" aria-label="Settings sections">
        <input type="search" class="settings-search" id="settings-search"
          placeholder="Search settings…" autocomplete="off" spellcheck="false" />
        <div class="settings-nav-scroll" id="settings-nav-scroll">
          ${buildSettingsNavHtml(sections, canWrite)}
        </div>
      </aside>
      <div class="settings-pane" id="settings-pane">
        ${toolsPane}
        ${sectionCards}
      </div>
    </div>`;

  showSettingsSection(sel.settingsSection);
  wireSettingsNav(c);

  if (canWrite) {
    c.querySelectorAll("[data-save]").forEach(b => b.onclick = () => saveSection(b.dataset.save));
    wireBackupCloneAndStructure(c);
  }
  wireGiveawayForm(c);
  wireTicketsHelper(c);
  wireStickyForm(c);
  wireArrayAddForm(c, "watchlist", "entries", "wl", (vals) => ({
    user_id: vals.user_id,
    reason: vals.reason || "",
    added_by: vals.added_by || "dashboard",
    added_unix: Math.floor(Date.now() / 1000),
  }));
  wireArrayAddForm(c, "reaction_roles", "bindings", "rr", (vals) => ({
    message_id: vals.message_id,
    emoji: vals.emoji,
    role_id: vals.role_id,
  }));
  wireArrayAddForm(c, "custom_commands", "commands", "cc", (vals) => ({
    trigger: vals.trigger,
    response: vals.response,
    keyword: String(vals.keyword || "").toLowerCase() === "true",
  }));
  wireArrayAddForm(c, "social_alerts", "watches", "sa", (vals) => ({
    platform: vals.platform || "youtube",
    source: vals.source,
    channel_id: vals.channel_id || "",
    message: vals.message || "📢 New from {author}: {title}\n{url}",
  }));
  wireArrayAddForm(c, "scheduled_messages", "messages", "sm", (vals) => ({
    channel_id: vals.channel_id || "",
    text: vals.text,
    interval_minutes: Number(vals.interval_minutes) || 60,
    once_at_unix: Number(vals.once_at_unix) || 0,
  }));
  ensureDiscordPickers(c);
}

function buildSettingsNavHtml(sections, canWrite) {
  const byKey = Object.fromEntries(sections.map(s => [s[0], s]));
  const parts = [];
  if (canWrite) {
    const active = sel.settingsSection === "__tools" ? " active" : "";
    parts.push(`<div class="settings-nav-group" data-nav-group="tools">Tools</div>`);
    parts.push(
      `<button type="button" class="settings-nav-item${active}" data-goto="__tools" ` +
      `data-search="backup clone export import structure recovery snapshot">Backup &amp; recovery</button>`
    );
  }
  const used = new Set();
  for (const g of SECTION_GROUPS) {
    const items = g.keys.filter(k => byKey[k]);
    if (!items.length) continue;
    parts.push(`<div class="settings-nav-group" data-nav-group="${g.id}">${esc(g.label)}</div>`);
    for (const k of items) {
      used.add(k);
      const [, label, desc] = byKey[k];
      const active = sel.settingsSection === k ? " active" : "";
      parts.push(
        `<button type="button" class="settings-nav-item${active}" data-goto="${esc(k)}" ` +
        `data-search="${esc(label)} ${esc(desc)} ${esc(k)}">${esc(label)}</button>`
      );
    }
  }
  const orphans = sections.filter(([k]) => !used.has(k));
  if (orphans.length) {
    parts.push(`<div class="settings-nav-group" data-nav-group="other">Other</div>`);
    for (const [k, label, desc] of orphans) {
      const active = sel.settingsSection === k ? " active" : "";
      parts.push(
        `<button type="button" class="settings-nav-item${active}" data-goto="${esc(k)}" ` +
        `data-search="${esc(label)} ${esc(desc)} ${esc(k)}">${esc(label)}</button>`
      );
    }
  }
  return parts.join("");
}

function showSettingsSection(key) {
  sel.settingsSection = key;
  const pane = document.getElementById("settings-pane");
  if (pane) {
    pane.querySelectorAll("[data-section], [data-pane]").forEach(el => {
      const id = el.dataset.section || el.dataset.pane;
      el.hidden = id !== key;
    });
  }
  document.querySelectorAll("#settings-nav .settings-nav-item").forEach(b => {
    b.classList.toggle("active", b.dataset.goto === key);
  });
}

function wireSettingsNav(root) {
  root.querySelectorAll("#settings-nav .settings-nav-item").forEach(btn => {
    btn.onclick = () => {
      showSettingsSection(btn.dataset.goto);
      // Keep focus in the form area on desktop; on mobile, jump to the pane.
      const pane = document.getElementById("settings-pane");
      if (pane && window.matchMedia("(max-width: 760px)").matches) {
        pane.scrollIntoView({ behavior: "smooth", block: "start" });
      }
    };
  });
  const search = root.querySelector("#settings-search");
  if (!search) return;
  search.oninput = () => filterSettingsNav(search.value);
}

function filterSettingsNav(query) {
  const q = String(query || "").trim().toLowerCase();
  const nav = document.getElementById("settings-nav");
  if (!nav) return;
  const items = [...nav.querySelectorAll(".settings-nav-item")];
  items.forEach(btn => {
    const hay = (btn.dataset.search || btn.textContent || "").toLowerCase();
    btn.hidden = !!(q && !hay.includes(q));
  });
  nav.querySelectorAll(".settings-nav-group").forEach(g => {
    let el = g.nextElementSibling;
    let any = false;
    while (el && !el.classList.contains("settings-nav-group")) {
      if (el.classList.contains("settings-nav-item") && !el.hidden) any = true;
      el = el.nextElementSibling;
    }
    g.hidden = !!(q && !any);
  });
  // If active section is filtered out, jump to first visible match.
  if (q) {
    const active = items.find(b => b.dataset.goto === sel.settingsSection);
    if (active && active.hidden) {
      const first = items.find(b => !b.hidden);
      if (first) showSettingsSection(first.dataset.goto);
    }
  }
}

function backupAndCloneCardHtml() {
  const others = allServers().filter(s => s.id !== currentServer.id);
  const opts = others.map(s => {
    const label = escapeHtml(s.name || s.id) + (s.teamName ? ` (${escapeHtml(s.teamName)})` : "");
    return `<option value="${escapeHtml(s.id)}">${label}</option>`;
  }).join("");
  return `
    <div class="card">
      <h2>Config backup &amp; clone</h2>
      <p class="desc">Export/import JSON, or clone settings from another server you can access. Channel and role IDs are server-specific — re-set them on the target after clone.</p>
      <div class="cardfoot" style="display:flex;flex-wrap:wrap;gap:8px;align-items:center">
        <button type="button" class="small" id="cfg-export">Download export</button>
        <label class="small" style="cursor:pointer;display:inline-flex;align-items:center;gap:6px">
          <span class="btn small ghost" style="pointer-events:none">Import JSON…</span>
          <input type="file" id="cfg-import" accept="application/json,.json" hidden />
        </label>
        <span class="msg" id="cfg-backup-msg"></span>
      </div>
      <div class="cardfoot" style="display:flex;flex-wrap:wrap;gap:8px;align-items:center;margin-top:10px">
        <label class="desc" style="margin:0" for="cfg-clone-from">Clone from</label>
        <select id="cfg-clone-from" ${others.length ? "" : "disabled"}>
          <option value="">${others.length ? "Select source server…" : "No other servers"}</option>
          ${opts}
        </select>
        <button type="button" class="small" id="cfg-clone" ${others.length ? "" : "disabled"}>Clone config</button>
        <span class="msg" id="cfg-clone-msg"></span>
      </div>
    </div>`;
}

function structureRecoveryCardHtml() {
  return `
    <div class="card" id="structure-recovery-card">
      <h2>Structure recovery</h2>
      <p class="desc">Snapshot roles and channels for anti-nuke recovery. Enable <code>auto_snapshot</code> under Anti-nuke for automatic refreshes (~every 6h). Restore only recreates <em>missing</em> roles/channels (by name) — it does not undo renames or permission overwrites.</p>
      <p class="desc" id="structure-snap-status">Loading snapshot status…</p>
      <div class="cardfoot" style="display:flex;flex-wrap:wrap;gap:8px">
        <button type="button" class="small" id="structure-snap-take">Take snapshot now</button>
        <button type="button" class="small" id="structure-snap-restore">Restore missing roles/channels</button>
        <span class="msg" id="structure-snap-msg"></span>
      </div>
    </div>`;
}

function escapeHtml(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function wireBackupCloneAndStructure(_root) {
  const exp = document.getElementById("cfg-export");
  if (exp) exp.onclick = () => exportGuildConfig();
  const imp = document.getElementById("cfg-import");
  if (imp) imp.onchange = (e) => importGuildConfig(e.target.files && e.target.files[0]);
  const cloneBtn = document.getElementById("cfg-clone");
  if (cloneBtn) cloneBtn.onclick = () => cloneGuildConfig();
  if (!String(currentServer.id).startsWith("tg:")) {
    refreshStructureSnapshotStatus();
    const take = document.getElementById("structure-snap-take");
    if (take) take.onclick = () => takeStructureSnapshot();
    const restore = document.getElementById("structure-snap-restore");
    if (restore) restore.onclick = () => restoreStructureSnapshot();
  }
}

async function cloneGuildConfig() {
  const sel = document.getElementById("cfg-clone-from");
  const msg = document.getElementById("cfg-clone-msg");
  const from = sel && sel.value;
  if (!from) { toast("Pick a source server", "err"); return; }
  const src = allServers().find(s => s.id === from);
  const srcName = (src && src.name) || from;
  if (!confirm(`Clone config from “${srcName}” onto “${currentServer.name || currentServer.id}”? Channel/role IDs will need remapping.`)) return;
  const gid = encodeURIComponent(currentServer.id);
  const r = await api(`/api/guilds/${gid}/config/clone`, jsonMethod("POST", { from }));
  if (r.ok) {
    const n = (r.body.applied || []).length;
    const err = (r.body.errors || []).length;
    toast(`Cloned ${n} section(s)${err ? `, ${err} error(s)` : ""}`, err ? "err" : "ok");
    if (msg) msg.textContent = (r.body.errors || []).join("; ") || "ok";
    renderTab();
  } else {
    toast((r.body && r.body.error) || "clone failed", "err");
  }
}

async function refreshStructureSnapshotStatus() {
  const el = document.getElementById("structure-snap-status");
  if (!el) return;
  const gid = encodeURIComponent(currentServer.id);
  const res = await fetch(`/api/guilds/${gid}/structure-snapshot`);
  if (!res.ok) {
    el.textContent = "Could not load snapshot status.";
    return;
  }
  const d = await res.json();
  if (!d.exists) {
    el.textContent = "No snapshot stored yet. Take one now or enable auto_snapshot on Anti-nuke.";
    return;
  }
  const when = d.taken_unix ? new Date(d.taken_unix * 1000).toLocaleString() : "?";
  el.textContent = `Last snapshot: ${d.roles} roles, ${d.channels} channels — ${when}`;
}

async function takeStructureSnapshot() {
  const msg = document.getElementById("structure-snap-msg");
  const gid = encodeURIComponent(currentServer.id);
  const r = await api(`/api/guilds/${gid}/structure-snapshot`, jsonMethod("POST", {}));
  if (r.ok) {
    toast(`Snapshot saved (${r.body.roles} roles, ${r.body.channels} channels)`, "ok");
    if (msg) msg.textContent = "ok";
    refreshStructureSnapshotStatus();
  } else {
    toast((r.body && r.body.error) || "snapshot failed", "err");
  }
}

async function restoreStructureSnapshot() {
  const msg = document.getElementById("structure-snap-msg");
  if (!confirm("Restore missing roles and channels from the last snapshot? Existing ones are left alone. Continue?")) return;
  const gid = encodeURIComponent(currentServer.id);
  const r = await api(`/api/guilds/${gid}/structure-snapshot/restore`, jsonMethod("POST", {}));
  if (r.ok) {
    const res = r.body.result || {};
    toast(`Restored: ${res.roles_created || 0} roles, ${res.channels_created || 0} channels`, "ok");
    if (msg) msg.textContent = JSON.stringify(res);
  } else {
    toast((r.body && r.body.error) || "restore failed", "err");
  }
}

async function exportGuildConfig() {
  const gid = encodeURIComponent(currentServer.id);
  const res = await fetch(`/api/guilds/${gid}/config/export`);
  if (!res.ok) { toast("Export failed", "err"); return; }
  const data = await res.json();
  const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = `modshield-config-${currentServer.id}.json`;
  a.click();
  URL.revokeObjectURL(a.href);
  toast("Config exported", "ok");
}

async function importGuildConfig(file) {
  const msg = document.getElementById("cfg-backup-msg");
  if (!file) return;
  if (!confirm("Import will overwrite matching config sections for this server. Continue?")) return;
  let data;
  try { data = JSON.parse(await file.text()); } catch (_) { toast("Invalid JSON", "err"); return; }
  const gid = encodeURIComponent(currentServer.id);
  const r = await api(`/api/guilds/${gid}/config/import`, jsonMethod("POST", data));
  if (r.ok) {
    const n = (r.body.applied || []).length;
    const err = (r.body.errors || []).length;
    toast(`Imported ${n} section(s)${err ? `, ${err} error(s)` : ""}`, err ? "err" : "ok");
    if (msg) msg.textContent = (r.body.errors || []).join("; ") || "ok";
    renderTab();
  } else {
    toast((r.body && r.body.error) || "import failed", "err");
  }
}

/** Generic “append object to JSON array field” helper (reaction roles, schedules, …). */
function arrayAddFormHtml(prefix, canWrite, fields, buttonLabel) {
  const dis = canWrite ? "" : "disabled";
  const inputs = fields.map(([name, ph, def]) => {
    const v = def != null ? ` value="${escapeHtml(def)}"` : "";
    return `<input type="text" id="${prefix}-${name}" placeholder="${escapeHtml(ph)}"${v} ${dis} />`;
  }).join("");
  return `<div class="field array-add-form">
    <label>${escapeHtml(buttonLabel)}</label>
    <div class="gw-form-grid">${inputs}
      <button type="button" class="small" id="${prefix}-add" ${dis}>${escapeHtml(buttonLabel)}</button>
    </div>
    <p class="desc" style="margin:6px 0 0">Appends to the JSON array below — then click <b>Save</b>.</p>
  </div>`;
}

function wireArrayAddForm(root, section, arrayKey, prefix, buildItem) {
  const card = root.querySelector(`[data-section="${section}"]`);
  if (!card) return;
  const btn = card.querySelector(`#${prefix}-add`);
  if (!btn) return;
  btn.onclick = () => {
    const vals = {};
    card.querySelectorAll(`[id^="${prefix}-"]`).forEach(el => {
      if (el.id === `${prefix}-add`) return;
      const k = el.id.slice(prefix.length + 1);
      vals[k] = (el.value || "").trim();
    });
    // Required: all non-optional string fields that look required from empty placeholder
    for (const [k, v] of Object.entries(vals)) {
      if (!v && k !== "channel_id" && k !== "once_at_unix" && k !== "keyword" && k !== "message" && k !== "interval_minutes") {
        // allow empty channel_id for social/scheduled (group default)
      }
    }
    const item = buildItem(vals);
    // Basic required checks per section
    if (section === "watchlist") {
      if (!item.user_id) { toast("user_id is required", "err"); return; }
    }
    if (section === "reaction_roles") {
      if (!item.message_id || !item.emoji || !item.role_id) {
        toast("message_id, emoji, and role_id are required", "err");
        return;
      }
    }
    if (section === "custom_commands") {
      if (!item.trigger || !item.response) {
        toast("trigger and response are required", "err");
        return;
      }
    }
    if (section === "social_alerts") {
      if (!item.source) { toast("source is required", "err"); return; }
      const p = String(item.platform || "").toLowerCase();
      if (!["youtube", "reddit", "rss", "atom", "feed", "github", "gh"].includes(p)) {
        toast("platform must be youtube, reddit, rss, or github", "err");
        return;
      }
    }
    if (section === "scheduled_messages") {
      if (!item.text) { toast("text is required", "err"); return; }
    }
    const ta = card.querySelector(`#f-${section}-${arrayKey}`);
    if (!ta) { toast(`${arrayKey} field not found`, "err"); return; }
    let list;
    try { list = JSON.parse(ta.value || "[]"); } catch (_) { toast(`${arrayKey} JSON invalid`, "err"); return; }
    if (!Array.isArray(list)) { toast(`${arrayKey} must be a JSON array`, "err"); return; }
    list.push(item);
    ta.value = JSON.stringify(list, null, 2);
    toast("Added — click Save", "ok");
  };
}

/** Multi-channel sticky editor (writes into the entries JSON field). */
function stickyFormHtml(canWrite, entries) {
  const dis = canWrite ? "" : "disabled";
  const list = Array.isArray(entries) ? entries : [];
  const rows = list.length
    ? list.map((e, i) => {
        const ch = escapeHtml((e && e.channel_id) || "");
        const raw = String((e && e.content) || "");
        const preview = escapeHtml(raw.length > 140 ? raw.slice(0, 140) + "…" : raw);
        return `<div class="sticky-row" data-idx="${i}">
          <div class="sticky-row-body">
            <div class="sticky-ch"><code>${ch || "—"}</code></div>
            <div class="desc sticky-preview">${preview || "<em>empty</em>"}</div>
          </div>
          ${canWrite ? `<button type="button" class="small sticky-rm" data-idx="${i}">Remove</button>` : ""}
        </div>`;
      }).join("")
    : `<p class="desc" id="sticky-empty">No sticky channels yet — add one below.</p>`;
  return `<div class="field sticky-form">
    <label>Sticky channels</label>
    <div id="sticky-list">${rows}</div>
    <label style="margin-top:12px">Add sticky</label>
    <div class="sticky-add-grid">
      <input type="text" id="sticky-ch" placeholder="channel_id" ${dis} />
      <textarea id="sticky-content" rows="3" placeholder="Message kept at the bottom of that channel" ${dis}></textarea>
      <button type="button" class="small" id="sticky-add" ${dis}>Add to list</button>
    </div>
    <p class="desc" style="margin:6px 0 0">Updates <code>entries</code> below, then click <b>Save Sticky messages</b>. One sticky per channel (max 50). After each human message the bot re-posts content.</p>
  </div>`;
}

function wireStickyForm(root) {
  const card = root.querySelector('[data-section="sticky"]');
  if (!card) return;
  const ta = () => card.querySelector("#f-sticky-entries");
  const readList = () => {
    const el = ta();
    if (!el) return null;
    try {
      const list = JSON.parse(el.value || "[]");
      if (!Array.isArray(list)) throw new Error("not array");
      return list;
    } catch (_) {
      toast("entries JSON is invalid — fix it first", "err");
      return null;
    }
  };
  const writeList = (list) => {
    const el = ta();
    if (!el) return;
    el.value = JSON.stringify(list, null, 2);
    refreshStickyListUi(card, list);
  };
  const addBtn = card.querySelector("#sticky-add");
  if (addBtn) {
    addBtn.onclick = () => {
      const channel_id = (card.querySelector("#sticky-ch")?.value || "").trim();
      const content = (card.querySelector("#sticky-content")?.value || "").trim();
      if (!channel_id) { toast("channel_id is required", "err"); return; }
      if (!content) { toast("content is required", "err"); return; }
      if (content.length > 2000) { toast("content max 2000 characters", "err"); return; }
      const list = readList();
      if (!list) return;
      if (list.length >= 50) { toast("max 50 sticky entries", "err"); return; }
      const existing = list.findIndex(e => String(e.channel_id || "").trim() === channel_id);
      if (existing >= 0) {
        list[existing].content = content;
        // keep last_message_id so we don't orphan the live sticky mid-edit
        toast(`Updated sticky for channel ${channel_id} — click Save Sticky messages`, "ok");
      } else {
        list.push({ channel_id, content, last_message_id: "" });
        toast(`Added sticky for channel ${channel_id} — click Save Sticky messages`, "ok");
      }
      writeList(list);
      const ch = card.querySelector("#sticky-ch");
      const ct = card.querySelector("#sticky-content");
      if (ch) ch.value = "";
      if (ct) ct.value = "";
    };
  }
  card.querySelectorAll(".sticky-rm").forEach(btn => {
    btn.onclick = () => {
      const idx = Number(btn.dataset.idx);
      const list = readList();
      if (!list) return;
      if (idx < 0 || idx >= list.length) return;
      list.splice(idx, 1);
      writeList(list);
      toast("Removed sticky from list — click Save Sticky messages", "ok");
    };
  });
}

function refreshStickyListUi(card, list) {
  const host = card.querySelector("#sticky-list");
  if (!host) return;
  if (!list.length) {
    host.innerHTML = `<p class="desc" id="sticky-empty">No sticky channels yet — add one below.</p>`;
    return;
  }
  host.innerHTML = list.map((e, i) => {
    const ch = escapeHtml((e && e.channel_id) || "");
    const raw = String((e && e.content) || "");
    const preview = escapeHtml(raw.length > 140 ? raw.slice(0, 140) + "…" : raw);
    return `<div class="sticky-row" data-idx="${i}">
      <div class="sticky-row-body">
        <div class="sticky-ch"><code>${ch || "—"}</code></div>
        <div class="desc sticky-preview">${preview || "<em>empty</em>"}</div>
      </div>
      <button type="button" class="small sticky-rm" data-idx="${i}">Remove</button>
    </div>`;
  }).join("");
  host.querySelectorAll(".sticky-rm").forEach(btn => {
    btn.onclick = () => {
      const ta = card.querySelector("#f-sticky-entries");
      if (!ta) return;
      let list;
      try { list = JSON.parse(ta.value || "[]"); } catch (_) { toast("entries JSON invalid", "err"); return; }
      if (!Array.isArray(list)) return;
      const idx = Number(btn.dataset.idx);
      if (idx < 0 || idx >= list.length) return;
      list.splice(idx, 1);
      ta.value = JSON.stringify(list, null, 2);
      refreshStickyListUi(card, list);
      toast("Removed sticky from list — click Save Sticky messages", "ok");
    };
  });
}

/** Form to append a giveaway without hand-editing the JSON array. */
function giveawayFormHtml(canWrite) {
  const dis = canWrite ? "" : "disabled";
  const in1h = new Date(Date.now() + 3600_000);
  const local = toLocalInputValue(in1h);
  return `<div class="field gw-form">
    <label>Add giveaway</label>
    <div class="gw-form-grid">
      <input type="text" id="gw-prize" placeholder="Prize" ${dis} />
      <input type="text" id="gw-channel" placeholder="channel_id" ${dis} />
      <input type="number" id="gw-winners" min="1" max="50" value="1" title="winner_count" ${dis} />
      <input type="datetime-local" id="gw-dt" value="${local}" ${dis} />
      <input type="text" id="gw-role" placeholder="required_role (optional)" ${dis} />
      <button type="button" class="small" id="gw-add" ${dis}>Add to list</button>
    </div>
    <p class="desc" style="margin:6px 0 0">Fills <code>end_unix</code> from the date, appends to the giveaways array below, then click <b>Save Giveaways</b>. Re-roll: set <code>reroll</code> true on an ended entry (excludes prior winners).</p>
  </div>`;
}

function toLocalInputValue(d) {
  const pad = n => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function wireGiveawayForm(root) {
  const btn = root.querySelector("#gw-add");
  if (!btn) return;
  btn.onclick = () => {
    const prize = (root.querySelector("#gw-prize")?.value || "").trim();
    const channel_id = (root.querySelector("#gw-channel")?.value || "").trim();
    const winner_count = Number(root.querySelector("#gw-winners")?.value || 1);
    const dt = root.querySelector("#gw-dt")?.value;
    const required_role = (root.querySelector("#gw-role")?.value || "").trim();
    if (!prize) { toast("Prize is required", "err"); return; }
    if (!channel_id) { toast("channel_id is required", "err"); return; }
    if (!dt) { toast("End date is required", "err"); return; }
    const ms = new Date(dt).getTime();
    if (Number.isNaN(ms)) { toast("Invalid end date", "err"); return; }
    const end_unix = Math.floor(ms / 1000);
    const ta = root.querySelector("#f-giveaways-giveaways");
    if (!ta) { toast("giveaways field not found", "err"); return; }
    let list;
    try { list = JSON.parse(ta.value || "[]"); } catch (_) { toast("giveaways JSON is invalid — fix it first", "err"); return; }
    if (!Array.isArray(list)) { toast("giveaways must be a JSON array", "err"); return; }
    list.push({
      id: "",
      prize,
      channel_id,
      winner_count: Number.isFinite(winner_count) && winner_count >= 1 ? winner_count : 1,
      end_unix,
      required_role,
      message_id: "",
      ended: false,
      winners: [],
      reroll: false,
    });
    ta.value = JSON.stringify(list, null, 2);
    toast(`Added giveaway “${prize}” — click Save Giveaways`, "ok");
  };
}

/** Server brand (Plan 25 Phase B): nickname + embed chrome. */
function brandHelperHtml() {
  return `<div class="field brand-help">
    <label>How branding works</label>
    <p class="desc" style="margin:0">Enable this section, set a <b>Bot nickname</b> (max 32 chars, e.g. <code>Airforce Bot</code>), and Save — the bot updates its display name on this server only. Global username stays <code>ModShield</code>. Embed color/footer/icon apply to mod-log case embeds. The bot needs <b>Change Nickname</b> (invite bitmask <code>1099981466758</code>). Discord cannot set a different avatar per server.</p>
  </div>`;
}

/** Link filter: invite sub-filter lives under Settings → Link (not a separate section). */
function linkHelperHtml() {
  return `<div class="field link-help">
    <label>Invite filter</label>
    <p class="desc" style="margin:0">When <b>Filter Discord invites</b> is on, server invites (<code>discord.gg/…</code>, <code>discord.com/invite/…</code>) are blocked unless the code is listed under <b>Allowed invite codes</b> or the invite resolves to this server / an id in <b>Allowed partner guild IDs</b>. Domain whitelist is separate — one host per line; paste <code>https://…</code> is fine (normalized on save); use <code>*.example.com</code> for subdomains only.</p>
  </div>`;
}

/** Ticket setup checklist + transcript note (fields stay flat inputs below). */
function ticketsHelperHtml(canWrite) {
  const dis = canWrite ? "" : "disabled";
  return `<div class="field tickets-help">
    <label>Setup checklist</label>
    <ol class="setup-list">
      <li>Set <code>category_id</code> (category for private ticket channels)</li>
      <li>Set <code>panel_channel_id</code> where the 🎫 panel is posted</li>
      <li>Optional: <code>support_role_id</code>, <code>log_channel_id</code></li>
      <li><code>allowed_role_ids</code> — one role id per line; empty = anyone may open</li>
      <li><code>priority_rules</code> — JSON array; highest matching <code>priority</code> wins, e.g.
        <code>[{"role_id":"…","priority":100,"name_prefix":"vip","label":"VIP","category_id":"","support_role_id":""}]</code></li>
      <li>Open message may use <code>{user}</code>, <code>{priority}</code>, <code>{label}</code></li>
      <li>Enable + Save — the bot posts the panel within ~60s</li>
      <li>Optional routing: set <code>queue.enabled</code> and choose separate category IDs for Team, User and Owner in the queue JSON below. Only authorized staff can request or release an owner decision with <code>!ticket status owner</code>, <code>team</code> or <code>user</code>. See the <a href="https://modshield.xyz/docs/features/tickets" target="_blank" rel="noopener noreferrer">Tickets docs</a> (Queue routing) for setup and permissions.</li>
      <li>Close with <code>!close</code> in the ticket; transcript goes to the log channel when <code>save_transcript</code> is on</li>
    </ol>
    <p class="desc" style="margin:6px 0 0">Leave <code>panel_message_id</code> empty to (re)post the panel. Clear it and save if you need a new panel message.</p>
    <span class="sr-only" data-can-write="${canWrite ? "1" : "0"}" ${dis}></span>
  </div>`;
}

function wireTicketsHelper(_root) {
  // Checklist is static; kept for symmetry with giveaway wiring.
}

function isChannelIdKey(key) {
  return /channel_id$|category_id$|staff_channel_id$|mod_log_channel_id$|panel_channel_id$|log_channel_id$|hub_channel_id$/.test(key);
}
function isRoleIdKey(key) {
  return /role_id$|jail_role_id$|verified_role_id$|unverified_role_id$|support_role_id$/.test(key);
}

const FIELD_LABELS = {
  filter_invites: "Filter Discord invites",
  allowed_invite_codes: "Allowed invite codes",
  allowed_guild_ids: "Allowed partner guild IDs",
  strike_threshold: "Strike threshold",
  decay_days: "Strike decay (days)",
  warn_user: "DM strike notice",
  jail_role_id: "Jail role ID",
  whitelist: "Domain whitelist",
  exempt_channel_ids: "Exempt channels",
  exempt_role_ids: "Exempt roles",
  bot_nickname: "Bot nickname (this server)",
  embed_color: "Embed color (hex)",
  embed_footer: "Embed footer",
  embed_icon_url: "Embed icon URL",
};

function fieldLabel(key) {
  return FIELD_LABELS[key] || prettify(key);
}

function fieldRow(section, key, value, canWrite) {
  // Stamped server-side on every PUT — hide noise from the form.
  if (key === "guild_id") return "";
  const id = `f-${section}-${key}`;
  const label = `<label for="${id}">${fieldLabel(key)}</label>`;
  const dis = canWrite ? "" : "disabled";
  let input;
  if (typeof value === "boolean") {
    input = `<input type="checkbox" id="${id}" data-type="bool" ${value ? "checked" : ""} ${dis}/>`;
  } else if (typeof value === "number") {
    input = `<input type="number" id="${id}" data-type="number" value="${value}" ${dis}/>`;
  } else if (typeof value === "string") {
    const listId = isChannelIdKey(key) ? "dl-channels" : isRoleIdKey(key) ? "dl-roles" : "";
    const listAttr = listId ? ` list="${listId}"` : "";
    input = `<input type="text" id="${id}" data-type="string" value="${esc(value)}"${listAttr} ${dis}/>`;
  } else if (Array.isArray(value) && value.every(x => typeof x === "string")) {
    const ph = key === "whitelist" ? "one domain per line (example.com or *.cdn.example.com)"
      : key === "allowed_invite_codes" ? "one invite code per line"
      : key === "allowed_guild_ids" ? "one Discord guild id per line"
      : "one per line";
    input = `<textarea id="${id}" data-type="lines" placeholder="${ph}" ${dis}>${esc(value.join("\n"))}</textarea>`;
  } else {
    input = `<textarea id="${id}" data-type="json" ${dis}>${esc(JSON.stringify(value, null, 2))}</textarea>`;
  }
  return `<div class="field">${label}${input}</div>`;
}

/** Populate channel/role datalists once per server for ID pickers. */
let discordPickCache = null;
async function ensureDiscordPickers(root) {
  if (String(currentServer.id).startsWith("tg:")) return;
  if (!root.querySelector("#dl-channels")) {
    const d1 = document.createElement("datalist");
    d1.id = "dl-channels";
    const d2 = document.createElement("datalist");
    d2.id = "dl-roles";
    root.appendChild(d1);
    root.appendChild(d2);
  }
  if (discordPickCache && discordPickCache.guild === currentServer.id) {
    fillDiscordDatalists(discordPickCache);
    return;
  }
  const gid = encodeURIComponent(currentServer.id);
  const isSlack = String(currentServer.id).startsWith("slack:");
  try {
    if (isSlack) {
      const chRes = await fetch(`/api/guilds/${gid}/slack/channels`);
      const ch = chRes.ok ? await chRes.json() : { channels: [] };
      discordPickCache = {
        guild: currentServer.id,
        channels: ch.channels || [],
        roles: [],
      };
    } else {
      const [chRes, roRes] = await Promise.all([
        fetch(`/api/guilds/${gid}/discord/channels`),
        fetch(`/api/guilds/${gid}/discord/roles`),
      ]);
      const ch = chRes.ok ? await chRes.json() : { channels: [] };
      const ro = roRes.ok ? await roRes.json() : { roles: [] };
      discordPickCache = {
        guild: currentServer.id,
        channels: ch.channels || [],
        roles: ro.roles || [],
      };
    }
    fillDiscordDatalists(discordPickCache);
  } catch (_) {
    /* pickers are optional */
  }
}

function fillDiscordDatalists(cache) {
  const dlCh = document.getElementById("dl-channels");
  const dlRo = document.getElementById("dl-roles");
  if (dlCh) {
    // type 0 text, 2 voice, 4 category, 5 news, 13 stage, 15 forum
    const typeLabel = (t) => ({ 0: "#", 2: "🔊", 4: "📁", 5: "📢", 13: "🎭", 15: "💬" }[t] || "?");
    dlCh.innerHTML = (cache.channels || [])
      .map(c => `<option value="${escapeHtml(c.id)}">${typeLabel(c.type)} ${escapeHtml(c.name)}</option>`)
      .join("");
  }
  if (dlRo) {
    dlRo.innerHTML = (cache.roles || [])
      .filter(r => !r.managed)
      .map(r => `<option value="${escapeHtml(r.id)}">${escapeHtml(r.name)}</option>`)
      .join("");
  }
}

async function saveSection(section) {
  const msg = document.getElementById(`msg-${section}`);
  msg.className = "msg"; msg.textContent = "Saving…";
  const obj = {};
  let bad = null;
  // Only collect real config fields (id f-{section}-*), not helper form inputs.
  document.querySelectorAll(`[data-section="${section}"] .fields .field input, [data-section="${section}"] .fields .field textarea`).forEach(el => {
    if (!el.id || !el.id.startsWith(`f-${section}-`)) return;
    const key = el.id.replace(`f-${section}-`, "");
    try { obj[key] = readField(el); } catch (e) { bad = `${prettify(key)}: ${e.message}`; }
  });
  if (bad) { msg.className = "msg err"; msg.textContent = "Invalid: " + bad; return; }
  const gid = encodeURIComponent(currentServer.id);
  const r = await api(`/api/guilds/${gid}/config/${section}`, jsonMethod("PUT", obj));
  if (r.ok) {
    let extra = "";
    if (section === "antinuke" && r.body && r.body.structure_snapshot_queued) {
      extra = " · structure snapshot queued";
      setTimeout(() => refreshStructureSnapshotStatus(), 2500);
    }
    msg.className = "msg ok"; msg.textContent = "✓ Saved" + extra;
  }
  else { msg.className = "msg err"; msg.textContent = "✗ " + (r.body.error || "failed"); }
}

function readField(el) {
  const t = el.dataset.type;
  if (t === "bool") return el.checked;
  if (t === "number") return Number(el.value);
  if (t === "string") return el.value;
  if (t === "lines") return el.value.split("\n").map(s => s.trim()).filter(Boolean);
  if (t === "json") return JSON.parse(el.value || "null");
  return el.value;
}

async function renderList(c, kind) {
  const gid = encodeURIComponent(currentServer.id);
  const res = await fetch(`/api/guilds/${gid}/${kind}?limit=200`);
  if (!res.ok) return (c.innerHTML = errBox(await res.json().catch(() => ({}))));
  const rows = await res.json();
  if (!rows.length) return (c.innerHTML = `<div class="card"><p class="empty">No ${kind} recorded.</p></div>`);
  const cols = {
    cases: ["id", "user_id", "mod_id", "action", "reason", "created_unix"],
    strikes: ["discord_user_id", "count", "last_reason", "last_strike_unix"],
    jails: ["discord_user_id", "reason", "jailed_by", "jailed_at_unix", "expires_at_unix"],
  }[kind];
  // Config write ≠ mod actions: moderators can forgive/unjail without settings write.
  const canMod = !!(currentServer.canModerate || currentServer.writable);
  const showActions = canMod && (kind === "strikes" || kind === "jails");
  const head = cols.map(h => `<th>${prettify(h)}</th>`).join("") + (showActions ? "<th></th>" : "");
  const body = rows.map(r => {
    const cells = cols.map(h => `<td>${fmtCell(h, r[h])}</td>`).join("");
    let act = "";
    if (showActions && kind === "strikes" && r.discord_user_id) {
      act = `<td class="row-actions"><button type="button" class="ghost small" data-forgive="${esc(String(r.discord_user_id))}">Forgive</button></td>`;
    } else if (showActions && kind === "jails" && r.discord_user_id) {
      act = `<td class="row-actions"><button type="button" class="ghost small" data-unjail="${esc(String(r.discord_user_id))}">Unjail</button></td>`;
    } else if (showActions) {
      act = "<td></td>";
    }
    return `<tr>${cells}${act}</tr>`;
  }).join("");
  const hint = kind === "strikes"
    ? `<p class="desc" style="margin:0 0 10px">Forgive clears link-filter strikes (same as <code>/strikes reset</code>).</p>`
    : kind === "jails"
      ? `<p class="desc" style="margin:0 0 10px">Unjail restores snapshotted roles (same as <code>/unjail</code>).</p>`
      : "";
  c.innerHTML = `<div class="card">${hint}<table>
    <thead><tr>${head}</tr></thead>
    <tbody>${body}</tbody>
  </table><span class="msg" id="list-msg"></span></div>`;
  if (showActions) {
    c.querySelectorAll("[data-forgive]").forEach(btn => {
      btn.onclick = () => forgiveStrike(c, btn.dataset.forgive, btn);
    });
    c.querySelectorAll("[data-unjail]").forEach(btn => {
      btn.onclick = () => unjailUser(c, btn.dataset.unjail, btn);
    });
  }
}

async function forgiveStrike(c, userId, btn) {
  if (!userId) return;
  if (!confirm(`Clear link-filter strikes for ${userId}?`)) return;
  if (btn) btn.disabled = true;
  const gid = encodeURIComponent(currentServer.id);
  const uid = encodeURIComponent(userId);
  const r = await api(`/api/guilds/${gid}/strikes/${uid}`, { method: "DELETE" });
  const msg = document.getElementById("list-msg");
  if (r.ok) {
    toast("Strikes cleared", "ok");
    return renderList(c, "strikes");
  }
  if (msg) { msg.className = "msg err"; msg.textContent = r.body.error || "Failed to clear strikes"; }
  if (btn) btn.disabled = false;
}

async function unjailUser(c, userId, btn) {
  if (!userId) return;
  if (!confirm(`Unjail user ${userId}?`)) return;
  if (btn) btn.disabled = true;
  const gid = encodeURIComponent(currentServer.id);
  const uid = encodeURIComponent(userId);
  const r = await api(`/api/guilds/${gid}/jails/${uid}/unjail`, jsonMethod("POST", {}));
  const msg = document.getElementById("list-msg");
  if (r.ok) {
    toast(r.body.detail ? `Unjail: ${r.body.detail}` : "Unjailed", "ok");
    return renderList(c, "jails");
  }
  if (msg) { msg.className = "msg err"; msg.textContent = r.body.error || "Unjail failed"; }
  if (btn) btn.disabled = false;
}

// ── account screen ─────────────────────────────────────────────────────────────
function renderAccount() {
  const params = new URLSearchParams(location.search);
  if (params.get("linked")) { toast("Provider linked ✓", "ok"); stripQuery(); }
  if (params.get("link_error")) { toast(linkErrMsg(params.get("link_error")), "err"); stripQuery(); }
  const u = me.user;
  const linked = new Set(u.providers.map(p => p.provider));
  const rows = u.providers.map(p => `
    <div class="linkrow">
      <span>${PROVIDERS[p.provider] || p.provider}${p.username ? ` · ${esc(p.username)}` : ""}</span>
      <button class="ghost small" data-unlink="${esc(p.provider)}/${esc(p.user_id)}">Unlink</button>
    </div>`).join("") || `<p class="desc">No login providers linked yet.</p>`;

  const linkBtns = providerLinkButtons(linked);
  const emailVal = u.email || "";
  const verifyBits = emailVerifyBits(u);
  const hasPw = u.has_password;

  const billing = me.billing || {};
  const billEnabled = !!me.billing_enabled;
  const premium = !!billing.premium;
  const planLabel = billing.plan === "premium_yearly" ? "Premium (yearly)"
    : billing.plan === "premium_monthly" ? "Premium (monthly)"
    : "Free";
  const periodEnd = billing.current_period_end_unix
    ? new Date(billing.current_period_end_unix * 1000).toLocaleString()
    : "—";
  const billingCard = `
    <div class="card">
      <h2>Billing</h2>
      <p class="desc">ModShield Premium: higher AI budget and priority features. Payments via DeloPay (card data never hits this dashboard).</p>
      <div class="field"><label>Plan</label><span>
        <span class="badge ${premium ? "admin" : "user"}">${esc(planLabel)}</span>
        ${billing.cancel_at_period_end ? " · cancels at period end" : ""}
        ${billing.status && billing.status !== "active" ? ` · <code>${esc(billing.status)}</code>` : ""}
      </span></div>
      ${premium ? `<div class="field"><label>Access until</label><span>${esc(periodEnd)}</span></div>` : ""}
      <div class="cardfoot" style="display:flex;flex-wrap:wrap;gap:8px;align-items:center">
        ${billEnabled && !premium ? `
          <button type="button" class="small" id="bill-mo">Upgrade $2.99/mo</button>
          <button type="button" class="small" id="bill-yr">Upgrade $29.99/yr</button>
        ` : ""}
        ${billEnabled && premium && !billing.cancel_at_period_end ? `
          <button type="button" class="ghost small" id="bill-cancel">Cancel renewal</button>
        ` : ""}
        ${!billEnabled ? `<span class="msg">Checkout not configured yet (operator: set DELOPAY_API_KEY).</span>` : ""}
        <span class="msg" id="bill-msg"></span>
      </div>
    </div>`;

  app.innerHTML = `
    <h1 class="page">Account</h1>
    <div class="card" id="theme-card">
      <h2>Appearance</h2>
      <p class="desc">Presets, corner radius, page density, and custom colors. Saved in this browser and shared with the marketing site.</p>
      <p class="theme-section-label">Presets</p>
      <div id="theme-preset-grid" class="theme-preset-grid"></div>
      <div class="theme-shape-block">
        <p class="theme-section-label">Shape &amp; spacing</p>
        <div class="theme-shape-row"><span>Corner radius</span><div id="theme-radius-seg" class="theme-seg"></div></div>
        <div class="theme-shape-row"><span>Page density</span><div id="theme-density-seg" class="theme-seg"></div></div>
        <p class="desc" id="theme-shape-note" style="margin:0"></p>
      </div>
      <div class="theme-custom-block">
        <div class="inline" style="justify-content:space-between;width:100%;margin-bottom:10px">
          <strong style="font-size:13px">Custom colors</strong>
          <button type="button" class="ghost small" id="theme-custom-reset">Reset colors</button>
        </div>
        <div id="theme-custom-grid" class="theme-custom-grid"></div>
        <button type="button" class="small" id="theme-custom-apply">Apply colors</button>
      </div>
    </div>
    <div class="card">
      <h2>Profile</h2>
      <div class="field"><label>Type</label><span><span class="badge ${u.account_type}">${accountTypeLabel(u.account_type)}</span>${premium ? ` <span class="badge admin">Premium</span>` : ""}</span></div>
      <form id="namef" class="field"><label for="dn">Display name</label>
        <span class="inline"><input type="text" id="dn" value="${esc(u.name)}" maxlength="60" /><button class="small" type="submit">Save</button></span></form>
    </div>
    ${billingCard}
    <div class="card">
      <h2>Email</h2>
      <p class="desc">Used for password login and, if enabled, notifications. ${verifyBits ? `Current: <b>${esc(u.email)}</b> ${verifyBits}` : "No email set yet."}</p>
      <form id="emailf" class="inline"><input type="email" id="em" value="${esc(emailVal)}" placeholder="you@example.com" /><button class="small" type="submit">${u.email ? "Change email" : "Add email"}</button><span class="msg" id="emmsg"></span></form>
    </div>
    <div class="card">
      <h2>Password</h2>
      <p class="desc">${hasPw ? "Change your password." : "Set a password so you can also log in with email — and safely unlink providers."}</p>
      <form id="pwf" class="inline">
        ${hasPw ? `<input type="password" id="curpw" placeholder="Current password" autocomplete="current-password" />` : ""}
        <input type="password" id="newpw" placeholder="New password (min 8)" minlength="8" autocomplete="new-password" />
        <button class="small" type="submit">${hasPw ? "Change password" : "Set password"}</button><span class="msg" id="pwmsg"></span>
      </form>
    </div>
    <div class="card">
      <h2>Login providers</h2>
      <p class="desc">Any linked provider can log into this one account. You can't unlink your only login method.</p>
      <div class="links">${rows}</div>
      ${linkBtns.length ? `<div class="providers" style="margin-top:14px">${linkBtns.join("")}</div>` : ""}
    </div>`;

  wireAccountForms(linked);
  wireBillingButtons();
  wireClassicThemePanel();
  if (params.get("billing") === "success") {
    toast("Payment submitted — Premium activates when DeloPay confirms (usually seconds).", "ok");
    stripQuery();
  }
}

function wireClassicThemePanel() {
  const MT = window.ModshieldTheme;
  const grid = document.getElementById("theme-preset-grid");
  const customGrid = document.getElementById("theme-custom-grid");
  const radiusSeg = document.getElementById("theme-radius-seg");
  const densitySeg = document.getElementById("theme-density-seg");
  const shapeNote = document.getElementById("theme-shape-note");
  if (!MT || !grid || !customGrid) return;
  const labels = {
    bg: "Background", bgSoft: "Soft bg", panel: "Panel", panel2: "Panel 2",
    line: "Border", text: "Text", muted: "Muted", accent: "Accent",
    accentHover: "Accent hover", accentFg: "On accent", success: "Success",
    danger: "Danger", warning: "Warning", ring: "Focus ring",
  };
  function toColor(hex) {
    if (!hex || typeof hex !== "string") return "#888888";
    let h = hex.trim();
    if (h.startsWith("rgb")) return "#888888";
    if (!h.startsWith("#")) h = "#" + h;
    if (/^#[0-9a-fA-F]{3}$/.test(h)) h = "#" + h[1]+h[1]+h[2]+h[2]+h[3]+h[3];
    return /^#[0-9a-fA-F]{6}$/.test(h) ? h : "#888888";
  }
  function cur() {
    return MT.resolve(MT.load() || { mode: "preset", presetId: MT.catalog.defaultPreset });
  }
  function shapeOf(c) {
    return c.shape || (MT.defaultShape ? MT.defaultShape() : { radius: "md", density: "comfortable" });
  }
  function persist(state) {
    MT.apply(state); MT.save(state); paint();
  }
  function paint() {
    const c = cur();
    const shape = shapeOf(c);
    grid.innerHTML = "";
    MT.listPresets().forEach(p => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "theme-preset-btn" + (c.mode === "preset" && c.presetId === p.id ? " active" : "");
      btn.innerHTML = `<div class="theme-preset-preview">${["bg","panel","accent","text"].map(k =>
        `<span style="background:${p.colors[k]}"></span>`).join("")}</div>
        <span class="theme-preset-meta"><span class="theme-preset-name">${esc(p.label)}</span>
        <span class="theme-preset-desc">${esc(p.description || "")}</span></span>`;
      btn.onclick = () => persist({ mode: "preset", presetId: p.id, shape });
      grid.appendChild(btn);
    });
    if (radiusSeg) {
      const ro = MT.catalog.radiusOptions || {};
      radiusSeg.innerHTML = "";
      Object.keys(ro).forEach(id => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "theme-seg-btn" + (shape.radius === id ? " active" : "");
        b.textContent = ro[id].label || id;
        b.onclick = () => {
          const next = { radius: id, density: shape.density };
          if (c.mode === "custom") {
            persist({ mode: "custom", presetId: c.presetId, colors: c.colors, colorScheme: c.colorScheme, shape: next });
          } else {
            persist({ mode: "preset", presetId: c.presetId, shape: next });
          }
        };
        radiusSeg.appendChild(b);
      });
    }
    if (densitySeg) {
      const dens = MT.catalog.densityOptions || {};
      densitySeg.innerHTML = "";
      Object.keys(dens).forEach(id => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "theme-seg-btn" + (shape.density === id ? " active" : "");
        b.textContent = dens[id].label || id;
        b.title = dens[id].description || "";
        b.onclick = () => {
          const next = { radius: shape.radius, density: id };
          if (c.mode === "custom") {
            persist({ mode: "custom", presetId: c.presetId, colors: c.colors, colorScheme: c.colorScheme, shape: next });
          } else {
            persist({ mode: "preset", presetId: c.presetId, shape: next });
          }
        };
        densitySeg.appendChild(b);
      });
      if (shapeNote) {
        const d = dens[shape.density];
        shapeNote.textContent = d ? (d.description || d.label) : "";
      }
    }
    customGrid.innerHTML = "";
    Object.keys(labels).forEach(tok => {
      const lab = document.createElement("label");
      lab.className = "theme-field";
      lab.textContent = labels[tok];
      const inp = document.createElement("input");
      inp.type = "color";
      inp.dataset.token = tok;
      inp.value = toColor(c.colors[tok]);
      lab.appendChild(inp);
      customGrid.appendChild(lab);
    });
  }
  document.getElementById("theme-custom-apply").onclick = () => {
    const c = cur();
    const colors = Object.assign({}, c.colors);
    customGrid.querySelectorAll("input[data-token]").forEach(inp => {
      colors[inp.dataset.token] = inp.value;
    });
    persist({
      mode: "custom",
      presetId: c.presetId,
      colors,
      colorScheme: c.colorScheme,
      shape: shapeOf(c),
    });
    toast("Custom theme applied", "ok");
  };
  document.getElementById("theme-custom-reset").onclick = () => {
    const c = cur();
    const id = (c.presetId && MT.catalog.presets[c.presetId]) ? c.presetId : MT.catalog.defaultPreset;
    persist({ mode: "preset", presetId: id, shape: shapeOf(c) });
  };
  paint();
}

async function refreshMe() { me = await (await fetch("/api/me")).json(); }

function wireBillingButtons() {
  const msg = document.getElementById("bill-msg");
  const start = async (plan) => {
    if (msg) { msg.className = "msg"; msg.textContent = "Starting checkout…"; }
    const r = await api("/api/billing/checkout", jsonMethod("POST", { plan }));
    if (r.ok && r.body.url) {
      location.href = r.body.url;
      return;
    }
    const err = (r.body && r.body.error) || "checkout failed";
    if (msg) { msg.className = "msg err"; msg.textContent = err; }
    toast(err, "err");
  };
  const mo = document.getElementById("bill-mo");
  const yr = document.getElementById("bill-yr");
  const cancel = document.getElementById("bill-cancel");
  if (mo) mo.onclick = () => start("premium_monthly");
  if (yr) yr.onclick = () => start("premium_yearly");
  if (cancel) cancel.onclick = async () => {
    if (!confirm("Stop renewals? You keep Premium until the end of the paid period.")) return;
    const r = await api("/api/billing/cancel", { method: "POST" });
    if (r.ok) { toast("Renewal canceled", "ok"); await refreshMe(); renderAccount(); }
    else toast((r.body && r.body.error) || "cancel failed", "err");
  };
}

function wireAccountForms(linked) {
  document.getElementById("namef").onsubmit = async e => {
    e.preventDefault();
    const r = await api("/api/me/name", jsonMethod("PUT", { display_name: document.getElementById("dn").value.trim() }));
    if (r.ok) { toast("Name saved ✓", "ok"); await refreshMe(); renderChrome(); }
    else toast(r.body.error || "could not save", "err");
  };
  document.getElementById("emailf").onsubmit = async e => {
    e.preventDefault();
    const m = document.getElementById("emmsg");
    const r = await api("/api/me/email", jsonMethod("PUT", { email: document.getElementById("em").value.trim() }));
    if (!r.ok) { m.className = "msg err"; m.textContent = r.body.error || "failed"; return; }
    m.className = "msg ok";
    m.textContent = r.body.verification_sent ? "✓ Saved — check your inbox to verify" : "✓ Saved";
    await refreshMe();
    setTimeout(renderAccount, 900);
  };
  document.getElementById("pwf").onsubmit = async e => {
    e.preventDefault();
    const m = document.getElementById("pwmsg");
    const body = { new_password: document.getElementById("newpw").value };
    const cur = document.getElementById("curpw");
    if (cur) body.current_password = cur.value;
    const r = await api("/api/me/password", jsonMethod("PUT", body));
    if (!r.ok) { m.className = "msg err"; m.textContent = r.body.error || "failed"; return; }
    m.className = "msg ok"; m.textContent = "✓ Password saved";
    await refreshMe();
    setTimeout(renderAccount, 900);
  };
  const resend = document.getElementById("resend");
  if (resend) resend.onclick = async e => { e.preventDefault(); await api("/api/me/resend-verification", { method: "POST" }); toast("Verification link sent", "ok"); };
  app.querySelectorAll("[data-unlink]").forEach(b => b.onclick = () => unlinkProvider(b.dataset.unlink));
  if (pub.telegram_bot_username && !linked.has("telegram")) mountTgWidget("tg-link", "/api/tg-link");
}

async function unlinkProvider(pair) {
  const [prov, uid] = pair.split("/");
  const r = await api(`/api/me/identities/${encodeURIComponent(prov)}/${encodeURIComponent(uid)}`, { method: "DELETE" });
  if (r.ok) location.reload();
  else toast(r.body.error || "could not unlink", "err");
}

// ── teams overview ─────────────────────────────────────────────────────────────
async function renderTeams() {
  app.innerHTML = `<h1 class="page">Teams</h1><div id="teamlist"><p class="loading">Loading…</p></div>
    <div class="card">
      <h2>Create a team</h2>
      <p class="desc">A team groups servers under one roof and lets you invite others with a role.</p>
      <form id="ct" class="inline"><input type="text" id="ctn" placeholder="Team name" maxlength="80" required /><button type="submit">Create</button></form>
    </div>`;
  document.getElementById("ct").onsubmit = async e => {
    e.preventDefault();
    const r = await api("/api/teams", jsonPost({ name: document.getElementById("ctn").value.trim() }));
    if (r.ok) { me = await (await fetch("/api/me")).json(); location.hash = `#team/${encodeURIComponent(r.body.id)}`; }
    else toast(r.body.error || "could not create team", "err");
  };
  const r = await api("/api/teams", {});
  const list = document.getElementById("teamlist");
  if (!r.ok) return (list.innerHTML = errBox(r.body));
  if (!r.body.length) { list.innerHTML = `<p class="empty">You're not in any team yet. Create one below or accept an invite.</p>`; return; }
  list.innerHTML = r.body.map(t => `
    <a class="teamcard" href="#team/${encodeURIComponent(t.id)}">
      <div class="tc-name">${esc(t.name)} ${roleBadge(t.role)}</div>
      <div class="tc-meta">${t.server_count} server${t.server_count === 1 ? "" : "s"} · ${t.member_count} member${t.member_count === 1 ? "" : "s"}</div>
    </a>`).join("");
}

// ── team detail ────────────────────────────────────────────────────────────────
async function renderTeamDetail(tid) {
  app.innerHTML = `<p class="loading">Loading…</p>`;
  const r = await api(`/api/teams/${encodeURIComponent(tid)}`, {});
  if (!r.ok) { app.innerHTML = errBox(r.body); return; }
  const t = r.body;
  const isOwner = t.role === "owner";
  const canEdit = t.role === "owner" || t.role === "admin";

  const members = t.members.map(m => memberRow(t, m, isOwner)).join("");
  const claimed = t.guilds.length
    ? t.guilds.map(g => `<div class="linkrow"><span>${platformDot(g.platform)} ${esc(g.name)}</span>${canEdit ? `<button class="ghost small" data-unclaim="${esc(g.id)}">Release</button>` : ""}</div>`).join("")
    : `<p class="desc">No servers claimed yet.</p>`;
  const claimable = me.unclaimed.filter(g => canEdit);
  const claimPicker = canEdit && claimable.length
    ? `<div class="claimpick"><select id="claimsel">${claimable.map(g => `<option value="${esc(g.id)}">${esc(g.name)}</option>`).join("")}</select><button class="small" id="claimbtn">Claim into team</button></div>`
    : (canEdit ? `<p class="desc">No unclaimed servers you administer.</p>` : "");

  app.innerHTML = `
    <p class="crumb"><a href="#teams">← Teams</a></p>
    <h1 class="page" id="tname">${esc(t.name)} ${roleBadge(t.role)}</h1>
    ${isOwner ? `<div class="inline" style="margin-bottom:16px"><input type="text" id="rn" value="${esc(t.name)}" maxlength="80" /><button class="small" id="rnbtn">Rename</button></div>` : ""}

    <div class="card"><h2>Servers</h2><div class="links">${claimed}</div>${claimPicker}</div>

    <div class="card"><h2>Members</h2>
      <table><thead><tr><th>Member</th><th>Role</th><th></th></tr></thead><tbody>${members}</tbody></table>
    </div>

    ${isOwner ? `<div class="card"><h2>Invites</h2>
      <form id="inv" class="inline">
        <select id="invrole">
          <option value="viewer">Viewer (read-only)</option>
          <option value="moderator">Moderator (strikes/jails, settings read-only)</option>
          <option value="admin">Admin (can edit settings)</option>
        </select>
        <input type="email" id="invemail" placeholder="Pin to email (optional)" />
        <button type="submit">Create invite</button>
      </form>
      <div id="invlist"></div>
    </div>` : ""}

    ${canEdit ? `<div class="card"><h2>API keys</h2>
      <p class="desc">Programmatic access to this team's servers through the public <code>/api/v1</code> API. A key acts only on servers this team has claimed. The secret is shown once — store it safely.</p>
      <form id="keyform" class="inline">
        <input type="text" id="keylabel" placeholder="Label (e.g. CI, dashboard sync)" maxlength="80" />
        <label class="chk"><input type="checkbox" id="keywrite" /> allow writes (config edits)</label>
        <button type="submit">Create key</button>
      </form>
      <div id="newkey"></div>
      <div id="keylist"></div>
    </div>` : ""}

    ${isOwner ? `<div class="card danger"><h2>Danger zone</h2>
      <button class="danger-btn" id="delteam">Delete team</button>
      <p class="desc">Releases all claimed servers (their moderation settings are untouched) and removes all members.</p>
    </div>` : ""}`;

  // rename
  const rnbtn = document.getElementById("rnbtn");
  if (rnbtn) rnbtn.onclick = async () => {
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}`, jsonMethod("PATCH", { name: document.getElementById("rn").value.trim() }));
    if (r2.ok) renderTeamDetail(tid); else toast(r2.body.error || "rename failed", "err");
  };
  // claim / unclaim
  const claimbtn = document.getElementById("claimbtn");
  if (claimbtn) claimbtn.onclick = async () => {
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/guilds`, jsonPost({ guild: document.getElementById("claimsel").value }));
    if (r2.ok) { me = await (await fetch("/api/me")).json(); renderTeamDetail(tid); } else toast(r2.body.error || "claim failed", "err");
  };
  app.querySelectorAll("[data-unclaim]").forEach(b => b.onclick = async () => {
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/guilds/${encodeURIComponent(b.dataset.unclaim)}`, { method: "DELETE" });
    if (r2.ok) { me = await (await fetch("/api/me")).json(); renderTeamDetail(tid); } else toast(r2.body.error || "release failed", "err");
  });
  // member actions
  app.querySelectorAll("[data-role]").forEach(sela => sela.onchange = async () => {
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/members/${encodeURIComponent(sela.dataset.role)}`, jsonMethod("PATCH", { role: sela.value }));
    if (!r2.ok) { toast(r2.body.error || "could not change role", "err"); renderTeamDetail(tid); }
  });
  app.querySelectorAll("[data-remove]").forEach(b => b.onclick = async () => {
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/members/${encodeURIComponent(b.dataset.remove)}`, { method: "DELETE" });
    if (r2.ok) { if (b.dataset.self === "1") { me = await (await fetch("/api/me")).json(); location.hash = "#teams"; } else renderTeamDetail(tid); }
    else toast(r2.body.error || "could not remove", "err");
  });
  app.querySelectorAll("[data-transfer]").forEach(b => b.onclick = async () => {
    if (!confirm("Transfer ownership? You'll become an admin.")) return;
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/transfer`, jsonPost({ account_id: b.dataset.transfer }));
    if (r2.ok) renderTeamDetail(tid); else toast(r2.body.error || "transfer failed", "err");
  });
  app.querySelectorAll("[data-impersonate]").forEach(b => b.onclick = () => {
    startImpersonation(
      `/api/teams/${encodeURIComponent(tid)}/members/${encodeURIComponent(b.dataset.impersonate)}/impersonate`,
      b.dataset.impName || b.dataset.impersonate
    );
  });
  // invites
  const invForm = document.getElementById("inv");
  if (invForm) {
    invForm.onsubmit = async e => {
      e.preventDefault();
      const body = { role: document.getElementById("invrole").value };
      const em = document.getElementById("invemail").value.trim();
      if (em) body.email = em;
      const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/invites`, jsonPost(body));
      if (r2.ok) { toast("Invite created", "ok"); loadInvites(tid); document.getElementById("invemail").value = ""; }
      else toast(r2.body.error || "could not create invite", "err");
    };
    loadInvites(tid);
  }
  // API keys
  const keyForm = document.getElementById("keyform");
  if (keyForm) {
    keyForm.onsubmit = async e => {
      e.preventDefault();
      const body = { label: document.getElementById("keylabel").value.trim(), write: document.getElementById("keywrite").checked };
      const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/keys`, jsonPost(body));
      if (r2.ok) {
        showNewKey(r2.body);
        document.getElementById("keylabel").value = "";
        document.getElementById("keywrite").checked = false;
        loadKeys(tid);
      } else toast(r2.body.error || "could not create key", "err");
    };
    loadKeys(tid);
  }
  // delete
  const del = document.getElementById("delteam");
  if (del) del.onclick = async () => {
    if (!confirm(`Delete “${t.name}”? This can't be undone.`)) return;
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}`, { method: "DELETE" });
    if (r2.ok) { me = await (await fetch("/api/me")).json(); location.hash = "#teams"; } else toast(r2.body.error || "delete failed", "err");
  };
}

// Render the one-time plaintext key with a copy button and a can't-see-it-again
// warning. The server returns `key` only from POST; a reload will never show it.
function showNewKey(k) {
  const box = document.getElementById("newkey");
  if (!box) return;
  box.innerHTML = `<div class="keyreveal">
    <p><b>New key created.</b> Copy it now — it won't be shown again.</p>
    <div class="keycopy"><code id="nk">${esc(k.key)}</code><button class="small" id="nkcopy">Copy</button></div>
  </div>`;
  document.getElementById("nkcopy").onclick = () => {
    navigator.clipboard?.writeText(k.key).then(() => toast("Copied", "ok"), () => toast("Copy failed", "err"));
  };
}

async function loadKeys(tid) {
  const box = document.getElementById("keylist");
  if (!box) return;
  const r = await api(`/api/teams/${encodeURIComponent(tid)}/keys`, {});
  if (!r.ok) { box.innerHTML = ""; return; }
  if (!r.body.length) { box.innerHTML = `<p class="desc">No keys yet.</p>`; return; }
  box.innerHTML = r.body.map(k => {
    const scopes = k.scopes.includes("write") ? "read + write" : "read-only";
    const used = k.last_used_unix ? `last used ${fmtCell("last_used_unix", k.last_used_unix)}` : "never used";
    return `<div class="linkrow">
      <span><code>${esc(k.prefix)}…</code> ${k.label ? `· ${esc(k.label)} ` : ""}<span class="pill">${scopes}</span> <span class="desc">${used}</span></span>
      <button class="ghost small" data-revoke="${esc(k.id)}">Revoke</button>
    </div>`;
  }).join("");
  box.querySelectorAll("[data-revoke]").forEach(b => b.onclick = async () => {
    if (!confirm("Revoke this key? Any integration using it stops working immediately.")) return;
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/keys/${encodeURIComponent(b.dataset.revoke)}`, { method: "DELETE" });
    if (r2.ok) { toast("Revoked", "ok"); loadKeys(tid); } else toast(r2.body.error || "revoke failed", "err");
  });
}

function memberRow(t, m, isOwner) {
  const you = m.is_you ? ` <span class="pill">you</span>` : "";
  let roleCell;
  if (m.role === "owner") roleCell = roleBadge("owner");
  else if (isOwner) roleCell = `<select data-role="${esc(m.account_id)}">
      <option value="admin" ${m.role === "admin" ? "selected" : ""}>admin</option>
      <option value="moderator" ${m.role === "moderator" ? "selected" : ""}>moderator</option>
      <option value="viewer" ${m.role === "viewer" ? "selected" : ""}>viewer</option></select>`;
  else roleCell = roleBadge(m.role);
  let action = "";
  // Team owner may impersonate any other member (see what they see / can edit).
  const canImpersonate = isOwner && !m.is_you && !me.impersonation;
  if (m.role !== "owner" && isOwner) {
    action = `${canImpersonate ? `<button class="ghost small" data-impersonate="${esc(m.account_id)}" data-imp-name="${esc(m.display_name || m.account_id)}">View as</button> ` : ""}<button class="ghost small" data-transfer="${esc(m.account_id)}">Make owner</button> <button class="ghost small" data-remove="${esc(m.account_id)}">Remove</button>`;
  } else if (m.is_you && m.role !== "owner") {
    action = `<button class="ghost small" data-remove="${esc(m.account_id)}" data-self="1">Leave</button>`;
  } else if (canImpersonate) {
    action = `<button class="ghost small" data-impersonate="${esc(m.account_id)}" data-imp-name="${esc(m.display_name || m.account_id)}">View as</button>`;
  }
  return `<tr><td>${esc(m.display_name || m.account_id)}${you}</td><td>${roleCell}</td><td class="row-actions">${action}</td></tr>`;
}

async function loadInvites(tid) {
  const box = document.getElementById("invlist");
  const r = await api(`/api/teams/${encodeURIComponent(tid)}/invites`, {});
  if (!r.ok) { box.innerHTML = ""; return; }
  if (!r.body.length) { box.innerHTML = `<p class="desc">No pending invites.</p>`; return; }
  const base = location.origin;
  box.innerHTML = r.body.map(i => `
    <div class="linkrow">
      <span>${roleBadge(i.role)}${i.email ? ` · ${esc(i.email)}` : ""} <code class="invurl">${base}/?invite=${esc(i.token)}</code></span>
      <span><button class="ghost small" data-copy="${esc(i.token)}">Copy</button> <button class="ghost small" data-revoke="${esc(i.token)}">Revoke</button></span>
    </div>`).join("");
  box.querySelectorAll("[data-copy]").forEach(b => b.onclick = () => { navigator.clipboard?.writeText(`${base}/?invite=${b.dataset.copy}`); toast("Invite link copied", "ok"); });
  box.querySelectorAll("[data-revoke]").forEach(b => b.onclick = async () => {
    const r2 = await api(`/api/teams/${encodeURIComponent(tid)}/invites/${encodeURIComponent(b.dataset.revoke)}`, { method: "DELETE" });
    if (r2.ok) loadInvites(tid); else toast(r2.body.error || "could not revoke", "err");
  });
}

// ── operator panel (bot owner only) ─────────────────────────────────────────────
let adminTab = "overview";
let adminPanels = null; // cached GET /api/admin/panels

async function renderAdmin() {
  if (!me.user.is_operator) { location.hash = "#home"; return; }
  if (adminPanels === null) {
    const r = await api("/api/admin/panels", {});
    adminPanels = r.ok && Array.isArray(r.body) ? r.body : [];
  }
  const builtins = [["overview", "Overview"], ["leads", "Leads"], ["accounts", "Accounts"], ["teams", "Teams"], ["servers", "Servers"]];
  const tabs = builtins.concat(adminPanels.map(p => ["panel:" + p.id, p.title]));
  app.innerHTML = `
    <h1 class="page">Operator</h1>
    <p class="desc">Instance-wide view + abuse controls. Only bot owners see this.</p>
    <div class="tabs">${tabs.map(([key, label]) => `<button class="tab ${adminTab === key ? "active" : ""}" data-atab="${esc(key)}">${esc(label)}</button>`).join("")}</div>
    <div id="admincontent"><p class="loading">Loading…</p></div>`;
  app.querySelectorAll("[data-atab]").forEach(b => b.onclick = () => { adminTab = b.dataset.atab; renderAdmin(); });
  const c = document.getElementById("admincontent");
  if (adminTab.startsWith("panel:")) return adminPanel(c, adminTab.slice(6));
  if (adminTab === "leads") return adminLeads(c);
  if (adminTab === "accounts") return adminAccounts(c);
  if (adminTab === "teams") return adminTeamsView(c);
  if (adminTab === "servers") return adminServers(c);
  return adminOverview(c);
}

let leadFilterStatus = "";
let leadSearch = "";
let openLeadId = null;
let leadListFocus = 0;
let leadKbAbort = null;

/** Bind leads keyboard shortcuts; abort previous listener when re-rendering. */
function bindLeadKeyboard(handler) {
  if (leadKbAbort) leadKbAbort.abort();
  leadKbAbort = new AbortController();
  document.addEventListener("keydown", e => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) return;
    const t = e.target;
    const typing = t && (
      t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable
    );
    if (typing) {
      if (e.key === "Escape") { t.blur(); e.preventDefault(); }
      return;
    }
    handler(e);
  }, { signal: leadKbAbort.signal });
}

function leadTypingTarget() {
  const t = document.activeElement;
  return t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable);
}

async function adminLeads(c) {
  if (openLeadId) return adminLeadDetail(c, openLeadId);
  const qs = new URLSearchParams();
  if (leadFilterStatus) qs.set("status", leadFilterStatus);
  if (leadSearch) qs.set("q", leadSearch);
  qs.set("limit", "200");
  const r = await api("/api/admin/leads?" + qs.toString(), {});
  if (!r.ok) return (c.innerHTML = errBox(r.body));
  const leads = r.body.leads || [];
  const counts = r.body.counts || {};
  if (leadListFocus >= leads.length) leadListFocus = Math.max(0, leads.length - 1);
  const chips = ["", "new", "contacted", "qualified", "closed", "spam", "archived"].map(st => {
    const label = st || "all";
    const count = st
      ? (counts[st] || 0)
      : ["new", "contacted", "qualified", "closed", "spam"].reduce((a, k) => a + (counts[k] || 0), 0);
    return `<button type="button" class="ghost small lead-chip ${leadFilterStatus === st ? "active" : ""}" data-st="${esc(st)}">${esc(label)} (${count})</button>`;
  }).join(" ");
  const rows = leads.length
    ? leads.map((l, i) => {
        const unread = l.unread_inbound ? ` <span class="pill warn">unread</span>` : "";
        const sel = i === leadListFocus ? " lead-row-focus" : "";
        return `<tr class="clickable${sel}" data-id="${esc(l.id)}" data-idx="${i}" tabindex="-1">
          <td><strong>${esc(l.company)}</strong>${unread}<br><span class="desc">${esc(l.contact_name)} · ${esc(l.email)}</span></td>
          <td><span class="badge user">${esc(l.status)}</span></td>
          <td>${esc(l.use_case)}</td>
          <td>${esc(l.expected_volume || "—")}</td>
          <td>${fmtCell("created_unix", l.created_unix)}</td>
        </tr>`;
      }).join("")
    : `<tr><td colspan="5" class="empty">No leads yet. Public form: /contact on the marketing site.</td></tr>`;
  const smsNote = r.body.sms_enabled
    ? ` · SMS via <code>${esc(r.body.sms_provider || "?")}</code>`
    : "";
  c.innerHTML = `<div class="card">
    <h2>Enterprise Leads</h2>
    <p class="desc">Business inquiries from the contact form. Reply without leaving the dashboard${r.body.email_enabled ? "" : " · <strong>SMTP off</strong>"}${smsNote}${!r.body.email_enabled && !r.body.sms_enabled ? " — notes still work" : ""}.</p>
    <p class="desc lead-kb-hint"><kbd>j</kbd>/<kbd>k</kbd> move · <kbd>Enter</kbd> open · <kbd>/</kbd> search · <kbd>n</kbd> new · <kbd>r</kbd> refresh</p>
    <div class="row" style="gap:8px;flex-wrap:wrap;margin-bottom:12px">${chips}</div>
    <div class="row" style="gap:8px;margin-bottom:12px">
      <input id="lead-q" type="search" placeholder="Search company, email…" value="${esc(leadSearch)}" style="flex:1;min-width:180px" />
      <button type="button" class="ghost small" id="lead-search">Search</button>
    </div>
    <table>
      <thead><tr><th>Company</th><th>Status</th><th>Use case</th><th>Volume</th><th>Created</th></tr></thead>
      <tbody>${rows}</tbody>
    </table>
  </div>`;
  c.querySelectorAll(".lead-chip").forEach(b => b.onclick = () => {
    leadFilterStatus = b.dataset.st || "";
    leadListFocus = 0;
    adminLeads(c);
  });
  const searchBtn = c.querySelector("#lead-search");
  if (searchBtn) searchBtn.onclick = () => {
    leadSearch = (c.querySelector("#lead-q") || {}).value || "";
    leadListFocus = 0;
    adminLeads(c);
  };
  const qInput = c.querySelector("#lead-q");
  if (qInput) qInput.onkeydown = e => {
    if (e.key === "Enter") { e.preventDefault(); searchBtn?.click(); }
  };
  const openAt = idx => {
    const row = leads[idx];
    if (!row) return;
    openLeadId = row.id;
    adminLeads(c);
  };
  const paintFocus = () => {
    c.querySelectorAll("tr[data-id]").forEach(tr => {
      tr.classList.toggle("lead-row-focus", Number(tr.dataset.idx) === leadListFocus);
    });
    const focused = c.querySelector("tr.lead-row-focus");
    if (focused) focused.scrollIntoView({ block: "nearest" });
  };
  c.querySelectorAll("tr[data-id]").forEach(tr => {
    tr.onclick = () => {
      leadListFocus = Number(tr.dataset.idx) || 0;
      openLeadId = tr.dataset.id;
      adminLeads(c);
    };
  });
  bindLeadKeyboard(e => {
    if (adminTab !== "leads" || openLeadId) return;
    const key = e.key;
    if (key === "j" || key === "ArrowDown") {
      e.preventDefault();
      if (leads.length) { leadListFocus = Math.min(leads.length - 1, leadListFocus + 1); paintFocus(); }
    } else if (key === "k" || key === "ArrowUp") {
      e.preventDefault();
      if (leads.length) { leadListFocus = Math.max(0, leadListFocus - 1); paintFocus(); }
    } else if (key === "Enter") {
      e.preventDefault();
      openAt(leadListFocus);
    } else if (key === "/") {
      e.preventDefault();
      qInput?.focus();
      qInput?.select();
    } else if (key === "n") {
      e.preventDefault();
      leadFilterStatus = "new";
      leadListFocus = 0;
      adminLeads(c);
    } else if (key === "a") {
      e.preventDefault();
      leadFilterStatus = "";
      leadListFocus = 0;
      adminLeads(c);
    } else if (key === "r") {
      e.preventDefault();
      adminLeads(c);
    }
  });
}

async function adminLeadDetail(c, id) {
  const r = await api(`/api/admin/leads/${encodeURIComponent(id)}`, {});
  if (!r.ok) {
    openLeadId = null;
    return adminLeads(c);
  }
  const lead = r.body.lead;
  const messages = r.body.messages || [];
  const emailOn = !!r.body.email_enabled;
  const smsOn = !!r.body.sms_enabled && !!(lead.phone && String(lead.phone).trim());
  const smsProvider = r.body.sms_provider || "sms";
  const templates = r.body.templates || [];
  const acc = r.body.matched_account;
  const teamsR = await api("/api/admin/teams", {});
  const teams = teamsR.ok ? (teamsR.body || []) : [];
  const thread = messages.map(m => {
    const dir = m.direction === "outbound" ? "→" : m.direction === "system" ? "·" : "←";
    const ch = m.channel || "";
    const pid = m.provider_id ? ` · <code>${esc(m.provider_id)}</code>` : "";
    return `<div class="lead-msg">
      <div class="desc">${dir} <strong>${esc(ch)}</strong> · ${fmtCell("created_unix", m.created_unix)}${m.subject ? ` · ${esc(m.subject)}` : ""}${pid}</div>
      <pre class="lead-body">${esc(m.body)}</pre>
    </div>`;
  }).join("") || `<p class="empty">No messages.</p>`;
  const statusOpts = ["new", "contacted", "qualified", "closed", "spam", "archived"]
    .map(s => `<option value="${s}" ${lead.status === s ? "selected" : ""}>${s}</option>`)
    .join("");
  const tplOpts = templates.map(t =>
    `<option value="${esc(t.id)}" data-body="${esc(t.body)}" data-ch="${esc(t.channel || "")}">${esc(t.title)}</option>`
  ).join("");
  const accHtml = acc
    ? `<div class="field"><label>Dashboard account</label><span><span class="badge admin">linked</span> ${esc(acc.display_name || acc.id)} · ${esc(acc.email || "")} ${acc.disabled ? "(disabled)" : ""} <button type="button" class="ghost small" id="lead-goto-acc" data-aid="${esc(acc.id)}">Open Accounts</button></span></div>`
    : `<div class="field"><label>Dashboard account</label><span class="desc">No matching account for ${esc(lead.email)}</span></div>`;
  const teamOpts = teams.length
    ? teams.map(t => `<option value="${esc(t.id)}">${esc(t.name)} (${t.members} members)</option>`).join("")
    : `<option value="">No teams yet</option>`;
  c.innerHTML = `<div class="card">
    <button type="button" class="ghost small" id="lead-back">← Back to list</button>
    <p class="desc lead-kb-hint" style="margin-top:8px"><kbd>Esc</kbd>/<kbd>b</kbd> back · <kbd>s</kbd> save · <kbd>a</kbd> archive · <kbd>r</kbd> reply · <kbd>Ctrl</kbd>+<kbd>Enter</kbd> send</p>
    <div class="row" style="justify-content:space-between;align-items:flex-start;margin-top:12px">
      <div>
        <h2 style="margin:0">${esc(lead.company)}</h2>
        <p class="desc">${fmtCell("created_unix", lead.created_unix)} · <code>${esc(lead.id)}</code></p>
      </div>
      <div class="row" style="gap:8px">
        <button type="button" class="ghost small" id="lead-archive">Archive</button>
        <button type="button" class="ghost small danger" id="lead-del">Delete</button>
      </div>
    </div>
    <div class="grid2" style="margin-top:12px">
      <div class="field"><label>Contact</label><span>${esc(lead.contact_name)} · <a href="mailto:${esc(lead.email)}">${esc(lead.email)}</a></span></div>
      <div class="field"><label>Use case</label><span>${esc(lead.use_case)}</span></div>
      <div class="field"><label>Website</label><span>${lead.website ? `<a href="${esc(lead.website)}" target="_blank" rel="noopener">${esc(lead.website)}</a>` : "—"}</span></div>
      <div class="field"><label>Volume</label><span>${esc(lead.expected_volume || "—")}</span></div>
      <div class="field"><label>Phone</label><span>${esc(lead.phone || "—")}</span></div>
      <div class="field"><label>Source</label><span>${esc(lead.source || "site")}</span></div>
      ${accHtml}
    </div>
    <div class="field" style="margin-top:12px">
      <label>Status</label>
      <select id="lead-status">${statusOpts}</select>
    </div>
    <div class="field">
      <label>Admin notes (internal)</label>
      <textarea id="lead-notes" rows="3" placeholder="Internal notes — visible only here.">${esc(lead.admin_notes || "")}</textarea>
    </div>
    <button type="button" class="btn" id="lead-save">Save changes</button>
  </div>
  <div class="card">
    <h2>Thread</h2>
    ${thread}
  </div>
  <div class="card">
    <h2>Reply</h2>
    <p class="desc">Channels use pluggable providers (SMTP / SMS_PROVIDER). Placeholders in templates: {company} {name} {email} {use_case} {phone} {id}.</p>
    <div class="field">
      <label>Template</label>
      <select id="lead-tpl">
        <option value="">— free text —</option>
        ${tplOpts}
      </select>
    </div>
    <div class="field">
      <label>Channel</label>
      <select id="lead-ch">
        <option value="email" ${emailOn ? "" : "disabled"}>Email to ${esc(lead.email)}${emailOn ? "" : " (SMTP off)"}</option>
        <option value="sms" ${smsOn ? "" : "disabled"}>SMS to ${esc(lead.phone || "—")}${r.body.sms_enabled ? ` via ${esc(smsProvider)}` : " (SMS off)"}${r.body.sms_enabled && !lead.phone ? " — no phone on lead" : ""}</option>
        <option value="note">Internal note</option>
      </select>
    </div>
    <div class="field">
      <label>Subject (email)</label>
      <input id="lead-subj" type="text" placeholder="Re: your ModShield inquiry (${esc(lead.company)})" />
    </div>
    <div class="field">
      <label>Message</label>
      <textarea id="lead-reply" rows="6" placeholder="Write your reply…"></textarea>
    </div>
    <button type="button" class="btn btn-primary" id="lead-send">Send</button>
  </div>
  <div class="card">
    <h2>Team invite</h2>
    <p class="desc">Create a dashboard invite pinned to <strong>${esc(lead.email)}</strong>${emailOn ? " and email the accept link" : " (SMTP off — copy the link after create)"}.</p>
    <div class="row" style="gap:8px;flex-wrap:wrap;align-items:flex-end">
      <div class="field" style="flex:1;min-width:160px">
        <label>Team</label>
        <select id="lead-inv-team" ${teams.length ? "" : "disabled"}>${teamOpts}</select>
      </div>
      <div class="field">
        <label>Role</label>
        <select id="lead-inv-role">
          <option value="viewer">Viewer</option>
          <option value="admin">Admin</option>
        </select>
      </div>
      <button type="button" class="btn" id="lead-inv-send" ${teams.length ? "" : "disabled"}>Invite</button>
    </div>
    <div id="lead-inv-result" class="desc" style="margin-top:10px"></div>
  </div>`;
  const goBack = () => { openLeadId = null; adminLeads(c); };
  const saveLead = async () => {
    const r2 = await api(`/api/admin/leads/${encodeURIComponent(id)}`, {
      method: "PATCH",
      body: JSON.stringify({
        status: c.querySelector("#lead-status").value,
        admin_notes: c.querySelector("#lead-notes").value,
      }),
    });
    if (r2.ok) toast("Saved", "ok"); else toast(r2.body.error || "failed", "err");
  };
  const archiveLead = async () => {
    const r2 = await api(`/api/admin/leads/${encodeURIComponent(id)}`, {
      method: "PATCH",
      body: JSON.stringify({ status: "archived" }),
    });
    if (r2.ok) { toast("Archived", "ok"); openLeadId = null; adminLeads(c); }
    else toast(r2.body.error || "failed", "err");
  };
  const sendReply = async () => {
    const channel = c.querySelector("#lead-ch").value;
    const body = c.querySelector("#lead-reply").value;
    const subject = c.querySelector("#lead-subj").value;
    if (!body.trim()) return toast("Write a message", "err");
    const r2 = await api(`/api/admin/leads/${encodeURIComponent(id)}/messages`, {
      method: "POST",
      body: JSON.stringify({ channel, body, subject }),
    });
    if (r2.ok) {
      const okMsg = channel === "email" ? "Email sent" : channel === "sms" ? "SMS sent" : "Note saved";
      toast(okMsg, "ok");
      adminLeadDetail(c, id);
    } else toast(r2.body.error || "failed", "err");
  };
  c.querySelector("#lead-back").onclick = goBack;
  c.querySelector("#lead-save").onclick = saveLead;
  c.querySelector("#lead-archive").onclick = archiveLead;
  c.querySelector("#lead-del").onclick = async () => {
    if (!confirm("Permanently delete this lead and its thread?")) return;
    const r2 = await api(`/api/admin/leads/${encodeURIComponent(id)}`, { method: "DELETE" });
    if (r2.ok) { openLeadId = null; adminLeads(c); } else toast(r2.body.error || "failed", "err");
  };
  const gotoAcc = c.querySelector("#lead-goto-acc");
  if (gotoAcc) gotoAcc.onclick = () => {
    adminTab = "accounts";
    renderAdmin();
  };
  const tplSel = c.querySelector("#lead-tpl");
  if (tplSel) tplSel.onchange = () => {
    const opt = tplSel.selectedOptions[0];
    if (!opt || !opt.value) return;
    const body = opt.getAttribute("data-body") || "";
    const filled = body
      .replaceAll("{company}", lead.company || "")
      .replaceAll("{name}", lead.contact_name || "")
      .replaceAll("{email}", lead.email || "")
      .replaceAll("{use_case}", lead.use_case || "")
      .replaceAll("{phone}", lead.phone || "")
      .replaceAll("{id}", lead.id || "");
    c.querySelector("#lead-reply").value = filled;
    const ch = opt.getAttribute("data-ch") || "";
    if (ch === "email" || ch === "sms" || ch === "note") {
      const chEl = c.querySelector("#lead-ch");
      if (chEl && !chEl.querySelector(`option[value="${ch}"]`)?.disabled) chEl.value = ch;
    }
  };
  c.querySelector("#lead-send").onclick = sendReply;
  const replyEl = c.querySelector("#lead-reply");
  if (replyEl) replyEl.onkeydown = e => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      sendReply();
    }
  };
  const invBtn = c.querySelector("#lead-inv-send");
  if (invBtn) invBtn.onclick = async () => {
    const teamId = c.querySelector("#lead-inv-team")?.value;
    const role = c.querySelector("#lead-inv-role")?.value || "viewer";
    if (!teamId) return toast("Pick a team", "err");
    invBtn.disabled = true;
    const r2 = await api(`/api/admin/leads/${encodeURIComponent(id)}/invite`, {
      method: "POST",
      body: JSON.stringify({ team_id: teamId, role }),
    });
    invBtn.disabled = false;
    const box = c.querySelector("#lead-inv-result");
    if (r2.ok) {
      toast(r2.body.email_sent ? "Invite emailed" : "Invite created", "ok");
      if (box) {
        box.innerHTML = `Invite link: <code class="invurl">${esc(r2.body.url)}</code>
          <button type="button" class="ghost small" id="lead-inv-copy">Copy</button>
          ${r2.body.email_sent ? ` · mailed to ${esc(r2.body.email)}` : " · SMTP off — share the link manually"}`;
        const copy = c.querySelector("#lead-inv-copy");
        if (copy) copy.onclick = () => {
          navigator.clipboard?.writeText(r2.body.url);
          toast("Invite link copied", "ok");
        };
      }
      // Refresh thread so the system note appears
      setTimeout(() => adminLeadDetail(c, id), 400);
    } else {
      toast(r2.body.error || "invite failed", "err");
      if (box) box.textContent = r2.body.error || "failed";
    }
  };
  bindLeadKeyboard(e => {
    if (adminTab !== "leads" || openLeadId !== id) return;
    const key = e.key;
    if (key === "Escape" || key === "b") {
      e.preventDefault();
      goBack();
    } else if (key === "s") {
      e.preventDefault();
      saveLead();
    } else if (key === "a") {
      e.preventDefault();
      archiveLead();
    } else if (key === "r") {
      e.preventDefault();
      c.querySelector("#lead-reply")?.focus();
    } else if (key === "e") {
      const ch = c.querySelector("#lead-ch");
      if (ch && !ch.querySelector('option[value="email"]')?.disabled) { ch.value = "email"; e.preventDefault(); }
    } else if (key === "m") {
      const ch = c.querySelector("#lead-ch");
      if (ch) { ch.value = "note"; e.preventDefault(); }
    }
  });
  // Ctrl+Enter also when focus is outside textarea (bindLeadKeyboard skips ctrl)
  if (leadKbAbort) {
    document.addEventListener("keydown", e => {
      if (adminTab !== "leads" || openLeadId !== id) return;
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && !leadTypingTarget()) {
        e.preventDefault();
        sendReply();
      }
    }, { signal: leadKbAbort.signal });
  }
}

async function adminPanel(c, id) {
  const meta = (adminPanels || []).find(p => p.id === id);
  if (!meta) return (c.innerHTML = errBox({ error: "unknown panel" }));
  if (meta.kind === "iframe") {
    const sandbox = meta.sandbox || "allow-scripts allow-same-origin allow-forms allow-popups";
    c.innerHTML = `<iframe class="panel-frame" src="${esc(meta.url)}" sandbox="${esc(sandbox)}" referrerpolicy="no-referrer" loading="lazy"></iframe>
      <p class="desc">If this stays blank, the target site blocks being framed (its <code>X-Frame-Options</code> / <code>frame-ancestors</code>).</p>`;
    return;
  }
  const r = await api(`/api/admin/panels/${encodeURIComponent(id)}/data`, {});
  if (!r.ok) return (c.innerHTML = errBox(r.body));
  renderPanelTable(c, r.body);
}

// Dumb renderer — the server shaped {columns,rows} (or {raw}). Every upstream
// value passes through esc()/fmtCell — the product endpoint is not fully trusted.
function renderPanelTable(c, body) {
  if (body.raw !== undefined) return (c.innerHTML = `<div class="card"><pre class="panel-raw">${esc(JSON.stringify(body.raw, null, 2))}</pre></div>`);
  const cols = body.columns || [];
  if (!body.rows || !body.rows.length) return (c.innerHTML = `<div class="card"><p class="empty">No data.</p></div>`);
  c.innerHTML = `<div class="card" style="overflow-x:auto"><table>
    <thead><tr>${cols.map(h => `<th>${prettify(h)}</th>`).join("")}</tr></thead>
    <tbody>${body.rows.map(row => `<tr>${cols.map(h => `<td>${panelCell(row[h])}</td>`).join("")}</tr>`).join("")}</tbody>
  </table></div>`;
}

function panelCell(v) {
  if (v !== null && typeof v === "object") return `<code>${esc(JSON.stringify(v).slice(0, 120))}</code>`;
  return fmtCell("", v);
}

async function adminOverview(c) {
  const r = await api("/api/admin/overview", {});
  if (!r.ok) return (c.innerHTML = errBox(r.body));
  const o = r.body;
  const stat = (label, val) => `<div class="stat"><div class="stat-v">${val}</div><div class="stat-l">${label}</div></div>`;
  c.innerHTML = `
    <div class="stats">
      ${stat("Accounts", o.accounts)}${stat("Operators", o.operators)}${stat("Disabled", o.disabled_accounts)}
      ${stat("Teams", o.teams)}${stat("Claimed servers", o.servers)}${stat("Active sessions", o.active_sessions)}
    </div>
    <p class="desc">Email delivery: <b>${o.email_enabled ? "on" : "off"}</b></p>`;
}

async function adminAccounts(c) {
  const r = await api("/api/admin/accounts", {});
  if (!r.ok) return (c.innerHTML = errBox(r.body));
  if (!r.body.length) return (c.innerHTML = `<div class="card"><p class="empty">No accounts.</p></div>`);
  c.innerHTML = `<div class="card"><table>
    <thead><tr><th>Account</th><th>Providers</th><th>Teams</th><th>Created</th><th></th></tr></thead>
    <tbody>${r.body.map(adminAccountRow).join("")}</tbody></table></div>`;
  c.querySelectorAll("[data-kill]").forEach(b => b.onclick = async () => {
    const r2 = await api(`/api/admin/accounts/${encodeURIComponent(b.dataset.kill)}/kill-sessions`, { method: "POST" });
    if (r2.ok) toast(`Killed ${r2.body.killed} session(s)`, "ok"); else toast(r2.body.error || "failed", "err");
  });
  c.querySelectorAll("[data-toggle]").forEach(b => b.onclick = async () => {
    const disable = b.dataset.state === "0";
    const r2 = await api(`/api/admin/accounts/${encodeURIComponent(b.dataset.toggle)}/disabled`, jsonMethod("PUT", { disabled: disable }));
    if (r2.ok) renderAdmin(); else toast(r2.body.error || "failed", "err");
  });
  c.querySelectorAll("[data-impersonate]").forEach(b => b.onclick = () => {
    startImpersonation(
      `/api/admin/accounts/${encodeURIComponent(b.dataset.impersonate)}/impersonate`,
      b.dataset.impName || b.dataset.impersonate
    );
  });
}

function adminAccountRow(a) {
  const opBadge = a.is_operator ? ` <span class="badge admin">operator</span>` : "";
  const disBadge = a.disabled ? ` <span class="pill warn">disabled</span>` : "";
  const premBadge = a.premium ? ` <span class="badge admin">Premium</span>` : ` <span class="badge user">Free</span>`;
  const mail = a.email ? ` · ${esc(a.email)}` : "";
  const who = `${esc(a.display_name || a.id)}${mail}${opBadge}${disBadge}${premBadge}`;
  const provs = a.providers.map(p => platformDot(p)).join(" ") || "—";
  const teams = a.teams.map(t => `${esc(t.name)} (${esc(t.role)})`).join(", ") || "—";
  const kill = `<button class="ghost small" data-kill="${esc(a.id)}">Kill sessions</button>`;
  const toggle = a.is_operator ? "" : ` <button class="ghost small" data-toggle="${esc(a.id)}" data-state="${a.disabled ? "1" : "0"}">${a.disabled ? "Enable" : "Disable"}</button>`;
  const self = me && me.user && me.user.id === a.id;
  const canImp = !a.is_operator && !a.disabled && !self && !me.impersonation;
  const impBtn = canImp
    ? ` <button class="ghost small" data-impersonate="${esc(a.id)}" data-imp-name="${esc(a.display_name || a.id)}">Impersonate</button>`
    : "";
  return `<tr><td>${who}</td><td>${provs}</td><td>${teams}</td><td>${fmtCell("created_unix", a.created_unix)}</td><td class="row-actions">${kill}${toggle}${impBtn}</td></tr>`;
}

async function adminTeamsView(c) {
  const r = await api("/api/admin/teams", {});
  if (!r.ok) return (c.innerHTML = errBox(r.body));
  if (!r.body.length) return (c.innerHTML = `<div class="card"><p class="empty">No teams.</p></div>`);
  c.innerHTML = `<div class="card"><table>
    <thead><tr><th>Team</th><th>Owner</th><th>Members</th><th>Servers</th><th>Created</th><th></th></tr></thead>
    <tbody>${r.body.map(t => `<tr>
      <td>${esc(t.name)}</td><td>${esc(t.owner_name || t.owner_account_id)}</td>
      <td>${t.members}</td><td>${t.servers}</td><td>${fmtCell("created_unix", t.created_unix)}</td>
      <td><button class="ghost small" data-del="${esc(t.id)}">Delete</button></td></tr>`).join("")}</tbody></table></div>`;
  c.querySelectorAll("[data-del]").forEach(b => b.onclick = async () => {
    if (!confirm("Force-delete this team? Releases its servers and removes all members.")) return;
    const r2 = await api(`/api/admin/teams/${encodeURIComponent(b.dataset.del)}`, { method: "DELETE" });
    if (r2.ok) { await refreshMe(); renderAdmin(); } else toast(r2.body.error || "failed", "err");
  });
}

async function adminServers(c) {
  const r = await api("/api/admin/servers", {});
  if (!r.ok) return (c.innerHTML = errBox(r.body));
  if (!r.body.length) return (c.innerHTML = `<div class="card"><p class="empty">No claimed servers.</p></div>`);
  c.innerHTML = `<div class="card"><table>
    <thead><tr><th>Server</th><th>Platform</th><th>Team</th><th>Claimed</th></tr></thead>
    <tbody>${r.body.map(sv => `<tr><td>${esc(sv.name || sv.guild)}</td><td>${platformDot(sv.platform)}</td><td>${esc(sv.team_name)}</td><td>${fmtCell("claimed_unix", sv.claimed_unix)}</td></tr>`).join("")}</tbody></table></div>`;
}

// ── invite accept ──────────────────────────────────────────────────────────────
async function renderInviteAccept(token) {
  userbox.innerHTML = me ? undefined : "";
  if (me) renderChrome();
  const r = await api(`/api/invites/${encodeURIComponent(token)}`, {});
  if (!r.ok) {
    app.innerHTML = `<div class="login"><h1>Invite unavailable</h1><p>${esc(r.body.error || "This invite is invalid or has expired.")}</p><p><a href="/">Go to the dashboard →</a></p></div>`;
    return;
  }
  const inv = r.body;
  if (!me) {
    app.innerHTML = `
      <div class="login">
        <h1>Join “${esc(inv.team_name)}”</h1>
        <p>You've been invited as <b>${esc(inv.role)}</b>. Log in or create an account to accept.</p>
        ${loginFormHtml(authMode === "register")}
      </div>`;
    wireLoginForm();
    return;
  }
  app.innerHTML = `
    <div class="login">
      <h1>Join “${esc(inv.team_name)}”</h1>
      <p>You've been invited as <b>${esc(inv.role)}</b>.</p>
      <button id="acc">Accept invite</button>
      <p class="switch"><a href="/">No thanks</a></p>
      <span class="msg err" id="am"></span>
    </div>`;
  document.getElementById("acc").onclick = async () => {
    const r2 = await api(`/api/invites/${encodeURIComponent(token)}/accept`, { method: "POST" });
    if (r2.ok) { me = await (await fetch("/api/me")).json(); history.replaceState(null, "", "/"); location.hash = `#team/${encodeURIComponent(r2.body.team_id)}`; toast("Joined the team ✓", "ok"); }
    else document.getElementById("am").textContent = r2.body.error || "could not accept";
  };
}

// ── helpers ────────────────────────────────────────────────────────────────────
function api(path, opts) {
  return fetch(path, opts).then(async res => {
    let body = null;
    try { body = await res.json(); } catch { body = {}; }
    return { ok: res.ok, status: res.status, body: body || {} };
  }).catch(() => ({ ok: false, status: 0, body: { error: "network error" } }));
}
function jsonPost(body) { return { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }; }
function jsonMethod(method, body) { return { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }; }

function mountTgWidget(containerId, authUrl) {
  const el = document.getElementById(containerId);
  if (!el) return;
  el.innerHTML = ""; // re-mount cleanly
  const s = document.createElement("script");
  s.async = true;
  s.src = "https://telegram.org/js/telegram-widget.js?22";
  s.setAttribute("data-telegram-login", pub.telegram_bot_username);
  s.setAttribute("data-size", "large");
  s.setAttribute("data-radius", "8");
  // Force English so the widget matches the rest of the dashboard UI
  // (browser locale would otherwise show e.g. German "Mit Telegram anmelden").
  s.setAttribute("data-lang", "en");
  s.setAttribute("data-auth-url", authUrl);
  s.setAttribute("data-request-access", "write");
  el.appendChild(s);
}

function toast(msg, kind) {
  let el = document.getElementById("toast");
  if (!el) { el = document.createElement("div"); el.id = "toast"; document.body.appendChild(el); }
  el.className = "toast " + (kind || "");
  el.textContent = msg;
  el.style.display = "block";
  clearTimeout(el._t);
  el._t = setTimeout(() => { el.style.display = "none"; }, 3800);
}
function stripQuery() { history.replaceState(null, "", location.pathname + location.hash); }

function providerLinkButtons(linked) {
  // Temporarily hide already-linked keys in pub so oauthProviderButtons filters them
  const saved = { discord: pub.discord, google: pub.google, github: pub.github, apple: pub.apple };
  for (const k of Object.keys(saved)) {
    if (linked.has(k)) pub[k] = false;
  }
  const html = oauthProviderButtons("link");
  Object.assign(pub, saved);
  const parts = [];
  if (html) parts.push(html);
  if (pub.telegram_bot_username && !linked.has("telegram")) {
    parts.push(`<div class="prov-tg-wrap" id="tg-link"></div>`);
  }
  return parts;
}

function emailVerifyBits(u) {
  if (!u.email) return "";
  if (u.email_verified) return `<span class="pill ok">verified</span>`;
  const resend = pub.email ? ` <a href="#" id="resend">resend link</a>` : "";
  return `<span class="pill warn">unverified</span>${resend}`;
}

function roleBadge(role) { return `<span class="badge ${esc(role)}">${esc(role)}</span>`; }
function accountTypeLabel(t) {
  return {
    owner: "Team owner",
    admin: "Team admin",
    member: "Team member",
    user: "User",
  }[t] || "User";
}
function verifyMsg(v) { return { ok: "Email verified ✓", expired: "That verification link has expired.", invalid: "That verification link is invalid." }[v] || ""; }
function linkErrMsg(e) { return { elsewhere: "That provider is already linked to another account.", session: "Please log in again.", save: "Could not link — try again.", verify: "Telegram login could not be verified." }[e] || "Linking failed."; }

function fmtCell(h, v) {
  if (v === null || v === undefined) return "—";
  if (h.endsWith("_unix")) return esc(new Date(v * 1000).toLocaleString());
  if (h.endsWith("_id") || h === "id") return `<code>${esc(String(v))}</code>`;
  return esc(String(v));
}
function guildIcon(g) {
  if (g.icon && g.platform !== "telegram" && g.platform !== "slack" && !String(g.id).startsWith("tg:") && !String(g.id).startsWith("slack:")) {
    return `<img src="https://cdn.discordapp.com/icons/${esc(g.id)}/${esc(g.icon)}.png?size=32" alt=""/>`;
  }
  return esc((g.name[0] || "?").toUpperCase());
}
function platformTag(g) {
  const id = String(g.id);
  if (g.platform === "telegram" || id.startsWith("tg:")) return `<span class="tag tg" title="Telegram">TG</span>`;
  if (g.platform === "slack" || id.startsWith("slack:")) return `<span class="tag sl" title="Slack">SL</span>`;
  return `<span class="tag dc" title="Discord">DC</span>`;
}
function platformDot(p) {
  if (p === "telegram") return `<span class="tag tg">TG</span>`;
  if (p === "slack") return `<span class="tag sl">SL</span>`;
  return `<span class="tag dc">DC</span>`;
}
function errBox(e) { return `<div class="card"><p class="msg err">${esc((e && e.error) || "Error")}</p></div>`; }
function prettify(k) { return k.replace(/_/g, " ").replace(/\b\w/g, c => c.toUpperCase()); }
function cap(s) { return s[0].toUpperCase() + s.slice(1); }
function esc(s) { return String(s).replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c])); }

// Test the production bundle without an account, a running bot or a Discord connection.
// Every request is intercepted, including the first HTML navigation.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { gzipSync } from "node:zlib";
import { extname, resolve, sep } from "node:path";
import { chromium } from "playwright-core";

const origin = "http://localhost:5173";
const root = resolve("dist");
const guild = {id: "123", name: "Design community", platform: "Discord"};
const team = {id: "7", name: "Community team", role: "owner", members: [], guilds: [guild], owner_account_id: "1"};
const user = {id:"1", name:"Morgan", providers:[], email: "member@example.test", email_verified:true, account_type:"email", is_operator:false};
const config = {
  tickets: { enabled:true, queue: {
    enabled:true, team_category_id:"101", user_category_id:"102", owner_category_id:"",
    move_priority_tickets:false, staff_role_ids:["12"], escalation_role_ids:[], internal_prefixes:["//"],
  }},
};
const values = [1,3,2,5,4,8,7];
const timeline = {days:7,labels:values.map((_,i) => "2026-01-0" + (i+1))};
const series = {total:30,daily_new:values,cumulative:[1,4,6,11,15,23,30],new_7d:30,new_30d:30};
const activity = {enabled:true,messages_total:30,voice_seconds_total:0,joins:0,leaves:0,net:0,
  messages_daily:values,joins_daily:values,leaves_daily:values,net_daily:values,
  top_messagers:[],top_voice:[],top_helpers:[],top_channels:[]};
const guildMetrics = {...timeline,activity,insights_max_days:30,
  moderation:{cases_total:30,cases_in_window:30,human_cases:30,automated_cases:0,active_strikes:0,
    active_jails:0,by_action:{warn:30},top_moderators:[],cases_daily:values},
  kpis:{cases:30,strikes:0,jails:0,messages:30,joins:0,leaves:0,net:0,voice_hours:0}};
const instanceMetrics = {...timeline,accounts:series,teams:series,servers:series,leads:series,
  kpis:{accounts:30,operators:1,disabled_accounts:0,teams:30,servers:30,active_sessions:1,leads:30},
  by_provider:{discord:30},by_platform:{discord:30},by_lead_status:{open:30},recent_accounts:[],recent_leads:[]};
// Non-default saved layouts, shaped like Axum's `{ source: "server", layout }` response.
const guildLayout = {source:"server", layout:{days:14, widgets:[
  {id:"g-voice", type:"voice", size:"sm"}, {id:"g-cases", type:"cases_trend", size:"lg"},
]}};
const adminLayout = {source:"server", layout:{days:90, widgets:[
  {id:"w-plat", type:"platforms", size:"sm"}, {id:"w-acc", type:"account_growth", size:"lg"},
]}};
let retryMetrics = true;
const metricDays = [];
const calls = [];
const errors = [];
let loggedIn = false;
// Paths that answer 503 once.
const outage = new Set();
let saved;
const assets = new Map();
const themeRequests = new Set();

let olderUnread = false;
let partialOrder;
let paginated = false;
let managerVerified = false;
// Query parameters of every alert list, counter and confirmation request.
const alertQueries = [];
const countQueries = [];
const alertPosts = [];
// Every alert request needs both: the new cursors and protected ticket warnings.
const alertOptIn = {cursor_version:"2", ticket_alerts:"1"};
// Only the confirmation of a single alert also announces that it sends the scope of a server alert.
const singleOptIn = {...alertOptIn, ack_scope:"1"};
// State of the "sparse" list: a Discord check is still open, the team role grants read access.
let openChecks = false;
let teamRole = false;
// Number of unread alerts on an older server after a rollback, undefined for the current server.
let oldUnread;
// Additional fields in the alert list and the counter of that older server.
let oldListFields = {};
let oldCountFields = {};
// The first server with pages filters by guild and refuses v2 cursors. The one before ignores both.
let oldPages = false;
// Six servers with an open ticket warning each, so that start positions 4 and 5 exist.
const rotatingServers = ["100", "101", "102", "103", "999123", "999124"];
const markedServers = new Set();
let freshStart = 4;
const protectedAlert = {
  id:"ticket", title:"Check ticket placement", scope:"guild:123",
  kind:"ticket_category_unconfirmed", can_acknowledge:true, severity:"warn", created_unix:1, read:false,
};
const ordinaryAlert = {...protectedAlert, id:"notice", title:"Notice", kind:"health_low"};
async function respond(route) {
  const request = route.request();
  const url = new URL(request.url());
  // Recorded before any answer, so requests to other origins and for missing files count too.
  if (/\/(assets\/theme-[^/]*|theme)\.js$/.test(url.pathname)) themeRequests.add(url.href);
  if (url.origin !== origin) return route.abort();
  const path = url.pathname;
  if (outage.delete(path)) return route.fulfill({status:503, json:{error:"unavailable"}});
  if (!path.startsWith("/api/")) {
    const file = resolve(root, "." + (request.resourceType() === "document" ? "/index.html" : path));
    assert.ok(file.startsWith(root + sep));
    const body = await readFile(file);
    const type = {".html":"text/html", ".js":"text/javascript", ".css":"text/css", ".svg":"image/svg+xml"}[extname(file)];
    if (extname(file) === ".js") assets.set(path, gzipSync(body).length);
    return route.fulfill({ contentType: type, body });
  }
  calls.push(path);
  const send = (json, status = 200) => route.fulfill({status, json});
  if (path === "/api/me") return loggedIn ? send({ user, teams: [team], unclaimed: [], email_enabled:true }) : send({error:"unauthorized"}, 401);
  if (path === "/api/pubconfig") return send({email:true, discord:true});
  if (path === "/api/auth/login") {
    const payload = request.postDataJSON();
    loggedIn = payload.email === user.email && payload.password === "test-password";
    return loggedIn ? send({}) : send({error:"Invalid login"}, 401);
  }
  if (path === "/api/logout") { loggedIn = false; return send({}); }
  if (path === "/api/me/name" && request.method() === "PUT") {
    user.name = request.postDataJSON().display_name;
    return send({});
  }
  if (/^\/api\/alerts(\/|$)/.test(path)) {
    const query = Object.fromEntries(url.searchParams);
    // Without both parameters the server hides protected warnings like for an old dashboard.
    for (const [name, value] of Object.entries(path.endsWith("/read") ? singleOptIn : alertOptIn)) {
      if (query[name] !== value) errors.push(`${request.method()} ${path} without ${name}=${value}`);
    }
    if (request.method() === "POST") alertPosts.push({path, ...query});
    else (path === "/api/alerts" ? alertQueries : countQueries).push(query);
  }
  // The older server never sends verification_version, not even together with a pending flag.
  if (oldUnread !== undefined && path === "/api/alerts/unread-count") return send({unread:oldUnread, ...oldCountFields});
  if (oldUnread !== undefined && path === "/api/alerts") {
    const list = {alerts:Array.from({length:oldUnread}, (_,i) => ({
      ...ordinaryAlert, id:"old-" + i, read:false, can_acknowledge:undefined,
    })), ...oldListFields};
    if (oldPages) {
      // Its cursors look like "1333:notice-9", so it fails to read "v2" as a time.
      const after = url.searchParams.get("after");
      if (after && !/^-?\d+:/.test(after)) return send({error:"invalid alert cursor"}, 400);
      const selected = url.searchParams.get("guild");
      if (selected) list.alerts = list.alerts.filter(a => a.scope === "guild:" + selected);
    }
    return send(list);
  }
  if (path === "/api/alerts/unread-count") {
    return send(paginated === "sparse"
      ? {unread:teamRole ? 1 : 0, verification_version:1, verification_pending:openChecks}
      : {unread:2, verification_version:1, verification_pending:false});
  }
  if (path === "/api/alerts" && paginated === "sparse") {
    // The pending state comes from the open check alone, even without a visible warning.
    const scope = "guild:999123";
    return send({alerts:teamRole ? [{...protectedAlert, scope, read:false, can_acknowledge:false, can_retry_check:openChecks}] : [],
      scopes:[scope], page_reset:false, verification_version:1, verification_pending:openChecks, verification_start:0,
      has_more:false, next_cursor:null, can_mark_all:false});
  }
  if (path === "/api/alerts" && paginated === "rotating") {
    // Every fresh list starts its access checks at the next position. A v2 cursor carries
    // that position, page one has no cursor and only gets it back through `start`.
    const selected = url.searchParams.get("guild");
    const servers = selected ? [selected] : rotatingServers;
    const after = url.searchParams.get("after");
    const cursor = after?.match(/^v2:(\d+):visible:(.+)$/);
    const start = Number(cursor?.[1] ?? url.searchParams.get("start") ?? freshStart++ % servers.length);
    // The team role shows every warning. Only the server at the start position is verified
    // in this request, the others still need a check.
    const warnings = servers.map((id, i) => {
      const read = markedServers.has(id);
      return {...protectedAlert, id:"ticket-" + id, scope:"guild:" + id, created_unix:1400 - i,
        read, can_acknowledge:!read && i === start, can_retry_check:!read && i !== start};
    });
    const rows = [...warnings, ...Array.from({length:101}, (_,i) => ({
      ...ordinaryAlert, scope:"guild:999123", id:"notice-" + i, created_unix:1333 - i,
      read:true, can_acknowledge:false, can_retry_check:false,
    }))];
    const offset = cursor ? rows.findIndex(a => a.created_unix + ":" + a.id === cursor[2]) + 1 : 0;
    const alerts = rows.slice(offset, offset + 100);
    const more = rows.length > offset + 100;
    const end = alerts.at(-1);
    return send({alerts, scopes:rotatingServers.map(id => "guild:" + id), page_reset:!!after && !cursor,
      verification_version:1, verification_pending:servers.some((_, i) => i !== start), verification_start:start, has_more:more,
      next_cursor:more ? `v2:${start}:visible:${end.created_unix}:${end.id}` : null,
      can_mark_all:rows.some(a => !a.read && a.can_acknowledge)});
  }
  if (path === "/api/alerts" && paginated === "revoked") {
    // Discord refused access to server 999123 and no team shows it. No answer lists it any more,
    // not even the one to a request for that server. Server 100 still has two pages.
    const rows = url.searchParams.get("guild") === "999123" ? [] : Array.from({length:101}, (_,i) => ({
      ...ordinaryAlert, scope:"guild:100", id:"other-" + i, title:"Other notice", created_unix:1333 - i,
      read:true, can_acknowledge:false, can_retry_check:false,
    }));
    const after = url.searchParams.get("after");
    const offset = rows.findIndex(a => `v2:0:revoked:${a.created_unix}:${a.id}` === after) + 1;
    const alerts = rows.slice(offset, offset + 100);
    const more = rows.length > offset + 100;
    const end = alerts.at(-1);
    return send({alerts, scopes:["guild:100"], page_reset:!!after && !offset,
      verification_version:1, verification_pending:false, verification_start:0, has_more:more,
      next_cursor:more ? `v2:0:revoked:${end.created_unix}:${end.id}` : null, can_mark_all:false});
  }
  if (path === "/api/alerts" && paginated) {
    const scoped = url.searchParams.get("guild") === "999123";
    const after = url.searchParams.get("after");
    const scope = "guild:999123";
    const teamViewer = paginated === "team";
    const granted = !teamViewer && scoped && managerVerified;
    const pending = teamViewer ? protectedAlert.can_retry_check : !granted;
    const rows = Array.from({length:paginated === "paging" ? 101 : 100}, (_,i) => ({
      ...ordinaryAlert, scope, id:"notice-" + i, created_unix:1333 - i,
      read:true, can_acknowledge:false, can_retry_check:false,
    }));
    if (teamViewer) {
      // The team role grants visibility on both lists while Discord is down.
      rows.push({...protectedAlert, scope, can_retry_check:pending, can_acknowledge:false});
    } else if (granted) {
      // Only a live Discord grant can reveal this newer warning.
      rows.unshift({...protectedAlert, scope, created_unix:1400, can_retry_check:false, can_acknowledge:true});
    }
    const prefix = teamViewer || granted ? "v2:0:visible:" : "v2:0:limited:";
    const reset = !!after && !after.startsWith(prefix);
    const start = after && !reset ? rows.findIndex(a => prefix + a.created_unix + ":" + a.id === after) + 1 : 0;
    const alerts = rows.slice(start, start + 100);
    const more = rows.length > start + 100;
    const end = alerts.at(-1);
    return send({alerts, scopes:["guild:100",scope], page_reset:reset,
      verification_version:1, verification_pending:pending, verification_start:0, has_more:more,
      next_cursor:more ? prefix + end.created_unix + ":" + end.id : null, can_mark_all:false});
  }
  if (path === "/api/alerts") return send({alerts:[protectedAlert, ordinaryAlert], verification_version:1, verification_pending:false, verification_start:3, can_mark_all:olderUnread || !ordinaryAlert.read || protectedAlert.can_acknowledge});
  if (path === "/api/alerts/notice/read" && request.method() === "POST") {
    // An ordinary server alert needs its exact scope like a warning. An account alert needs none.
    const {scope} = ordinaryAlert;
    if (scope.startsWith("guild:") && url.searchParams.get("scope") !== scope) return send({error:"Alert not found"}, 404);
    ordinaryAlert.read = true;
    return send({ok:true});
  }
  if (path === "/api/alerts/ticket/read" && request.method() === "POST") {
    // A protected warning needs its exact scope, anything else answers like a missing alert.
    const scope = paginated ? "guild:999123" : protectedAlert.scope;
    if (url.searchParams.get("scope") !== scope) return send({error:"Alert not found"}, 404);
    if (paginated === "sparse") {
      // An invisible alert answers like a missing one. 503 needs read access and an open check.
      if (!teamRole) return send({error:"Alert not found"}, 404);
      if (openChecks) return send({error:"Discord access check is still pending"}, 503);
    }
    if (protectedAlert.can_retry_check) {
      protectedAlert.read = true;
      protectedAlert.can_retry_check = false;
      return send({ok:true});
    }
    protectedAlert.can_acknowledge = false;
    return send({error:"You cannot acknowledge this alert"}, 403);
  }
  if (path === "/api/alerts/read-all" && request.method() === "POST") {
    if (paginated === "rotating") {
      // Only the verified server is marked, the other warnings stay unread.
      partialOrder = url.searchParams.get("start");
      markedServers.add(rotatingServers[Number(partialOrder)]);
      return send({ok:false, incomplete:true, marked:1});
    }
    if (olderUnread) {
      partialOrder = url.searchParams.get("start");
      olderUnread = false;
      return send({ok:false, incomplete:true, marked:1});
    }
    ordinaryAlert.read = true;
    olderUnread = false;
    return send({marked:1});
  }
  if (path === "/api/teams") return send([{...team, server_count:1, member_count:1}]);
  if (path === "/api/teams/7") return send(team);
  if (path === "/api/guilds/123/config") return send(config);
  if (path === "/api/guilds/123/config/tickets" && request.method() === "PUT") {
    saved = request.postDataJSON();
    config.tickets = saved;
    return send({});
  }
  if (path.endsWith("/discord/channels")) return send({channels:[
    {type:4,id:"101",name:"Team"}, {type:4,id:"102",name:"User"}, {type:4,id:"103",name:"Owner"},
    {type:0,id:"104",name:"Other channel"},
  ]});
  if (path.endsWith("/discord/roles")) return send({roles:[{id:"12",name:"Staff"}]});
  if (path.endsWith("/tickets")) return send([{id:1,label:"Example support case",opener_id:"55",status:"open",channel_id:"100",created_unix:1700000000}]);
  if (path.endsWith("/metrics")) metricDays.push(url.searchParams.get("days"));
  if (path === "/api/admin/metrics") return send(instanceMetrics);
  if (request.method() === "GET" && path === "/api/admin/dashboard-layout") return send(adminLayout);
  if (request.method() === "GET" && path.endsWith("/widget-layout")) return send(guildLayout);
  if (path.endsWith("/metrics")) {
    if (retryMetrics) { retryMetrics = false; return send({error:"No metrics available"}, 503); }
    return send(guildMetrics);
  }
  if (/\/(widget-layout|dashboard-layout|onboarding|health|structure-snapshot)$/.test(path)) return send({});
  if (request.method() !== "GET") errors.push("unexpected write " + path);
  return send([]);
}

const browser = await chromium.launch({executablePath:process.env.CHROMEBIN, headless:true});
const page = await browser.newPage({viewport:{width:1440,height:940}, reducedMotion:"reduce",serviceWorkers:"block"});
page.setDefaultTimeout(4500);
page.on("pageerror", e => errors.push(e.message));
await page.route("**/*", respond);
const heading = name => page.getByRole("heading",{name,exact:true}).first().waitFor();
const nav = name => page.getByRole("navigation",{name:"Dashboard"}).getByRole("link",{name:new RegExp("^"+name)}).click();
const shot = async name => {
  if (process.env.SCREEN_DIR) await page.screenshot({path:resolve(process.env.SCREEN_DIR, name + ".png")});
};
async function width(label) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  assert.ok(overflow <= 1, label + " overflow by " + overflow);
}
// Assert the saved server layout (widget count, widget, time range) rather than the default.
async function restoredLayout(days, widget) {
  await page.locator("main svg[role=img]").first().waitFor();
  await page.getByText(widget,{exact:true}).first().waitFor();
  assert.equal(await page.getByRole("button",{name:"Remove widget",exact:true}).count(), 2);
  assert.equal(await page.getByRole("button",{name:days + "d",exact:true}).getAttribute("aria-pressed"), "true");
  assert.equal(metricDays.at(-1), String(days));
}
const ticketsOption = /^Tickets .*Channels|^Tickets .*Community|^Tickets .*Settings/i;
const headerHas = text => page.waitForFunction(t => document.querySelector("header")?.textContent?.includes(t), text);
async function saveDisplayName(next) {
  await page.locator("#dn").fill(next);
  await Promise.all([
    page.waitForResponse(r => new URL(r.url()).pathname === "/api/me"),
    page.locator("#dn").press("Enter"),
  ]);
  await headerHas(next);
}

try {
  await page.goto(origin+"/");
  await page.getByPlaceholder("Email",{exact:true}).fill(user.email);
  await page.getByPlaceholder("Password",{exact:true}).fill("test-password");
  await page.getByRole("button",{name:"Log in with email"}).click();
  await heading("Servers");
  await shot("servers");
  assert.equal(await page.getByRole("link",{name:"Admin"}).count(),0);
  await page.goto(origin+"/admin");
  await heading("Servers");
  assert.equal(new URL(page.url()).pathname,"/");
  assert.ok(!calls.some(path => path.startsWith("/api/admin/")));
  assets.clear();
  await page.goto(origin+"/");
  await heading("Servers");
  assert.ok(![...assets.keys()].some(s => /AdminPage|ServerPage|GuildAnalytics/.test(s)));
  // The theme is part of the HTML, so it is added to the requested scripts.
  const sourceTheme = await readFile("public/theme.js");
  console.log("Home gzip bytes including theme", [...assets.values()].reduce((a,b)=>a+b,gzipSync(sourceTheme).length));

  // The page contains public/theme.js byte for byte, in a plain inline script right before the one
  // that applies the theme. The browser must see the same script, not one that ends early.
  const inlineTheme = `<script>${sourceTheme}</script>`;
  assert.ok((await readFile(resolve(root, "index.html"))).includes(inlineTheme), "inline theme differs from its source");
  const headScripts = await page.evaluate(() => [...document.head.querySelectorAll("script")].map(s => s.outerHTML));
  const themeIndex = headScripts.indexOf(inlineTheme.replace(/\r\n?/g, "\n"));
  assert.ok(themeIndex >= 0, "inline theme missing in the head");
  assert.equal(headScripts[themeIndex + 1], "<script>window.ModshieldTheme?.bootstrap();</script>");
  assert.deepEqual([...themeRequests], []);
  // The page uses the palette of the inline script.
  const [appliedBg, themeBg] = await page.evaluate(() => [
    document.documentElement.style.getPropertyValue("--bg"), window.ModshieldTheme?.resolve().colors.bg,
  ]);
  assert.ok(themeBg, "theme script did not run");
  assert.equal(appliedBg, themeBg);

  // A saved preset must apply right in the inline bootstrap. This tab has its own storage and gets
  // only the built head, every other request fails. So no client code can apply the preset later.
  const probe = await browser.newPage({serviceWorkers:"block"});
  try {
    const [head] = (await readFile(resolve(root, "index.html"), "utf8")).split("</head>");
    await probe.route("**/*", route => route.request().resourceType() === "document"
      ? route.fulfill({contentType:"text/html", body:head}) : route.abort());
    await probe.addInitScript(() =>
      localStorage.setItem("modshield_ui_theme", JSON.stringify({mode:"preset", presetId:"daylight"})));
    await probe.goto(origin + "/");
    const [savedBg, daylightBg] = await probe.evaluate(() => [
      document.documentElement.style.getPropertyValue("--bg"),
      window.ModshieldTheme?.catalog.presets.daylight.colors.bg,
    ]);
    assert.notEqual(daylightBg, themeBg, "the probe needs a preset that differs from the default");
    assert.equal(savedBg, daylightBg);
  } finally {
    await probe.close();
  }

  await page.getByLabel("Tickets for Design community").click();
  await page.getByText("Example support case").first().waitFor();
  await page.reload();
  await page.getByText("Example support case").first().waitFor();
  await page.keyboard.press("Control+k");
  await page.getByRole("dialog").getByRole("combobox").fill("tickets");
  await page.getByRole("option",{name:ticketsOption}).first().click();
  const owner = page.locator("select#queue_owner_category_id");
  await owner.waitFor();
  assert.equal(await owner.locator("option").count(),4);
  await owner.selectOption("103");
  const prefixes = page.locator("textarea#queue_internal_prefixes");
  assert.equal(await prefixes.inputValue(), "//");
  await prefixes.fill("//\n  ##  \n");
  await page.getByRole("button",{name:"Save Tickets"}).click();
  await page.getByText("Saved",{exact:true}).first().waitFor();
  assert.equal(saved.queue.owner_category_id, "103");
  assert.deepEqual(saved.queue.staff_role_ids, ["12"]);
  assert.deepEqual(saved.queue.internal_prefixes, ["//", "##"]);
  await page.waitForFunction(() => document.getElementById("queue_internal_prefixes")?.value === "//\n##");
  await shot("queue");
  await page.setViewportSize({width:390,height:844});
  await width("ticket queue");
  await shot("queue-mobile");
  await page.getByRole("navigation",{name:"Server sections"}).getByRole("button",{name:/^analytics$/i}).click();
  await page.waitForFunction(() => document.body.innerText.includes("No metrics available"));
  await page.getByRole("button",{name:"Refresh",exact:true}).click();
  await restoredLayout(14, "Voice activity");
  await page.reload();
  await restoredLayout(14, "Voice activity");
  await width("mobile analytics");
  await page.setViewportSize({width:320,height:710});
  await width("compact analytics");
  await page.setViewportSize({width:390,height:844});
  await page.getByRole("button",{name:"Edit widgets"}).click();
  await page.getByRole("button",{name:"Add widget"}).click();
  await page.getByRole("dialog").waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({state:"hidden"});
  await page.goBack();
  await owner.waitFor();

  // A hashless settings URL selects Backup & recovery for writers, including after Back.
  const sectionNav = page.getByRole("navigation",{name:"Settings sections"});
  const tools = sectionNav.getByRole("button",{name:"Backup & recovery",exact:true});
  const toolsActive = async () => {
    await page.getByText("Config templates",{exact:true}).first().waitFor();
    await owner.waitFor({state:"detached"});
    assert.equal(await tools.getAttribute("aria-current"), "page");
  };
  await page.getByRole("navigation",{name:"Server sections"}).getByRole("button",{name:/^settings$/i}).click();
  assert.equal(new URL(page.url()).hash, "");
  await toolsActive();
  await page.keyboard.press("Control+k");
  await page.getByRole("dialog").getByRole("combobox").fill("tickets");
  await page.getByRole("option",{name:ticketsOption}).first().click();
  await owner.waitFor();
  await page.goBack();
  assert.equal(new URL(page.url()).hash, "");
  await toolsActive();
  await page.goForward();
  await owner.waitFor();
  await page.goto(origin + "/servers/123#not-a-section");
  await toolsActive();

  // Read-only members get the first section, never Backup & recovery.
  team.role = "member";
  await page.goto(origin + "/servers/123");
  await sectionNav.locator("[aria-current=page]").first().waitFor();
  assert.equal(await tools.count(), 0);
  assert.equal(await page.getByText("Config templates",{exact:true}).count(), 0);
  team.role = "owner";
  await page.goto(origin + "/servers/123");
  await toolsActive();
  await nav("Teams");
  await heading("Teams");
  await page.goto(origin + "/teams/7");
  await heading("Team settings");
  await nav("Account");
  await heading("Account");

  // Same-account session refresh keeps the mounted view and its drafts.
  const newPassword = page.getByLabel("New password",{exact:true});
  await newPassword.fill("draft-password");
  await saveDisplayName("Morgan Lee");
  assert.equal(await newPassword.inputValue(), "draft-password");
  assert.equal(new URL(page.url()).pathname, "/account");
  // A refresh that returns a different account resets the view.
  user.id = "2";
  await saveDisplayName("Riley");
  await page.waitForFunction(() => document.querySelector("input[aria-label='New password']")?.value === "");
  user.id = "1";
  await saveDisplayName("Morgan");
  await heading("Account");
  await nav("Alerts");
  await heading("Alerts");
  const pending = page.getByRole("button",{name:"Mark read", exact:true});
  // A protected warning is confirmed with its own scope, URL-encoded.
  const [confirmation] = await Promise.all([
    page.waitForRequest(r => new URL(r.url()).pathname === "/api/alerts/ticket/read"),
    pending.first().click(),
  ]);
  assert.match(confirmation.url(), /[?&]scope=guild%3A123(&|$)/);
  await page.getByText("You cannot acknowledge this alert",{exact:true}).waitFor();
  assert.deepEqual(alertPosts.at(-1), {path:"/api/alerts/ticket/read", ...singleOptIn, scope:"guild:123"});
  assert.equal(await pending.count(), 2);
  // A refresh after the server refused a stale permission removes only the
  // protected control. The ordinary notification can still be marked read.
  await page.getByRole("button",{name:"Refresh",exact:true}).click();
  await pending.nth(1).waitFor({state:"detached"});
  assert.equal(await pending.count(), 1);
  assert.match(await pending.first().locator("xpath=ancestor::li[1]").innerText(), /Notice/);
  const markAll = page.getByRole("button",{name:"Mark all read", exact:true});
  await markAll.click();
  await pending.first().waitFor({state:"detached"});
  assert.equal(await pending.count(), 0);
  assert.equal(await markAll.isDisabled(), true);
  olderUnread = true;
  await page.getByRole("button",{name:"Refresh",exact:true}).click();
  await markAll.click();
  await page.waitForFunction(() => {
    const buttons = [...document.querySelectorAll("button")];
    const named = text => buttons.find(b => b.textContent.trim() === text);
    return named("Mark all read")?.disabled && named("Refresh")?.disabled === false;
  });
  assert.equal(olderUnread,false);
  assert.equal(partialOrder,"3");
  assert.deepEqual(alertPosts.at(-1), {path:"/api/alerts/read-all", ...alertOptIn, start:"3"});
  const incompleteNotice = page.getByText(/Alerts there may still be unread/);
  await incompleteNotice.waitFor();
  // The reload after a partial update keeps the start position of that update.
  assert.deepEqual(alertQueries.at(-1), {limit:"100", ...alertOptIn, start:"3"});
  const retryCheck = page.getByRole("button",{name:"Verify access and mark read",exact:true});
  assert.equal(await retryCheck.count(),0);
  assert.match(await page.getByText("Check ticket placement",{exact:true}).locator("xpath=ancestor::li[1]").innerText(), /unread/i);
  paginated = "manager";
  const refreshAlerts = page.getByRole("button",{name:"Refresh",exact:true});
  await refreshAlerts.click();
  const serverFilter = page.getByRole("combobox",{name:"Server",exact:true});
  await serverFilter.waitFor();
  await incompleteNotice.waitFor({state:"detached"});
  const warningTitle = page.getByText("Check ticket placement",{exact:true});
  const nextAlerts = page.getByRole("button",{name:"Older alerts",exact:true});
  const previousAlerts = page.getByRole("button",{name:"Newer alerts",exact:true});
  const pendingAccess = page.getByText("Discord access could not be verified. Refresh to try again.",{exact:true});
  assert.equal(await page.getByText("Notice",{exact:true}).count(),100);
  assert.equal(await warningTitle.count(),0);
  assert.equal(await nextAlerts.count(),0);
  // The open check is reported in the overview too, although no warning is visible.
  await page.getByText(/Select a server to check it separately/).waitFor();
  await serverFilter.selectOption("999123");
  await pendingAccess.waitFor();
  assert.equal(await warningTitle.count(),0);
  assert.equal(await nextAlerts.count(),0);
  managerVerified = true;
  await refreshAlerts.click();
  await pendingAccess.waitFor({state:"detached"});
  await warningTitle.waitFor();
  assert.equal(await pending.count(),1);

  // The pending list also has an older page. A successful check during
  // navigation returns page one with the newly visible warning at the top.
  paginated = "paging";
  managerVerified = false;
  await refreshAlerts.click();
  await pendingAccess.waitFor();
  assert.equal(await warningTitle.count(),0);
  managerVerified = true;
  await nextAlerts.click();
  await warningTitle.waitFor();
  assert.ok(await previousAlerts.isDisabled());
  await page.getByText("Page 1",{exact:true}).waitFor();
  await nextAlerts.click();
  await page.getByText("Page 2",{exact:true}).waitFor();
  assert.equal(await warningTitle.count(),0);
  await refreshAlerts.click();
  await warningTitle.waitFor();
  assert.ok(await previousAlerts.isDisabled());

  // Runs an action and returns the query of the list request it caused.
  const alertQuery = async action => {
    await Promise.all([
      page.waitForResponse(r => new URL(r.url()).pathname === "/api/alerts"),
      action(),
    ]);
    return alertQueries.at(-1);
  };
  const pageOne = page.getByText("Page 1",{exact:true});
  const pageTwo = page.getByText("Page 2",{exact:true});
  const freshList = {limit:"100", ...alertOptIn};
  const secondPage = {...freshList, after:"v2:4:visible:1240:notice-93"};
  // The warning of server 999123 is verified at position 4 and still unchecked at position 5.
  const serverWarning = page.getByRole("listitem").filter({has:warningTitle, hasText:"guild:999123"});
  const verifiedWarning = serverWarning.getByRole("button",{name:"Mark read",exact:true});
  const uncheckedWarning = serverWarning.getByRole("button",{name:"Verify access and mark read",exact:true});

  // Going back to page one hands over the start position of the open list. Without it
  // the server would check the next server and this warning would lose its verified state.
  paginated = "rotating";
  assert.deepEqual(await alertQuery(() => serverFilter.selectOption("")), freshList);
  await page.getByText(/Select a server to check it separately/).waitFor();
  await verifiedWarning.waitFor();
  assert.deepEqual(await alertQuery(() => nextAlerts.click()), secondPage);
  await pageTwo.waitFor();
  assert.equal(await warningTitle.count(),0);
  assert.deepEqual(await alertQuery(() => previousAlerts.click()), {...freshList, start:"4"});
  await pageOne.waitFor();
  await verifiedWarning.waitFor();
  assert.ok(await previousAlerts.isDisabled());

  // Browser Back from another view opens a fresh page one without the old cursor.
  assert.deepEqual(await alertQuery(() => nextAlerts.click()), secondPage);
  await pageTwo.waitFor();
  await nav("Account");
  await heading("Account");
  assert.deepEqual(await alertQuery(() => page.goBack()), freshList);
  await pageOne.waitFor();
  await uncheckedWarning.waitFor();
  assert.ok(await previousAlerts.isDisabled());

  // A partial Mark all read keeps the position. Choosing a server drops the notice and
  // the position, and the button stays off because it would cover every server.
  assert.deepEqual(await alertQuery(() => markAll.click()), {...freshList, start:"5"});
  assert.equal(partialOrder,"5");
  await incompleteNotice.waitFor();
  assert.deepEqual(await alertQuery(() => serverFilter.selectOption("999123")), {...freshList, guild:"999123"});
  await verifiedWarning.waitFor();
  assert.equal(await incompleteNotice.count(),0);
  assert.equal(await markAll.isDisabled(),true);

  // When loading the chosen server fails, the select, the next Refresh and Mark all read
  // must agree on that server. Otherwise the button would cover every server again.
  assert.deepEqual(await alertQuery(() => serverFilter.selectOption("")), freshList);
  await page.getByText(/Select a server to check it separately/).waitFor();
  assert.equal(await markAll.isEnabled(),true);
  outage.add("/api/alerts");
  await serverFilter.selectOption("999123");
  await page.getByText("unavailable",{exact:true}).waitFor();
  assert.equal(await serverFilter.inputValue(),"999123");
  assert.equal(await markAll.isDisabled(),true);
  assert.deepEqual(await alertQuery(() => refreshAlerts.click()), {...freshList, guild:"999123"});
  await verifiedWarning.waitFor();
  assert.equal(await serverFilter.inputValue(),"999123");
  assert.equal(await markAll.isDisabled(),true);

  // A team viewer sees an older warning on both lists, but the action
  // must still verify the current permission before marking it read.
  paginated = "team";
  protectedAlert.can_retry_check = true;
  await serverFilter.selectOption("");
  await page.getByText(/Select a server to check it separately/).waitFor();
  await nextAlerts.click();
  await retryCheck.waitFor();
  await serverFilter.selectOption("999123");
  await pendingAccess.waitFor();
  await nextAlerts.click();
  await retryCheck.waitFor();
  assert.ok(await pendingAccess.isVisible());
  await previousAlerts.click();
  await retryCheck.waitFor({state:"detached"});
  await nextAlerts.click();
  await retryCheck.waitFor();
  const priorViewport = page.viewportSize();
  await page.setViewportSize({width:320,height:710});
  await width("alert retry 320px");
  const kindBox = await page.getByText("ticket_category_unconfirmed", {exact:true}).boundingBox();
  const actionBox = await retryCheck.boundingBox();
  assert.ok(kindBox && actionBox && kindBox.y + kindBox.height <= actionBox.y);
  for (const rect of [kindBox, actionBox]) {
    assert.ok(rect.x >= 0 && rect.x + rect.width <= 321);
  }
  assert.equal(await markAll.isDisabled(),true);
  await retryCheck.click();
  await retryCheck.waitFor({state:"detached"});
  await pendingAccess.waitFor({state:"detached"});
  assert.equal(protectedAlert.read,true);
  assert.deepEqual(alertPosts.at(-1), {path:"/api/alerts/ticket/read", ...singleOptIn, scope:"guild:999123"});
  await page.setViewportSize(priorViewport);

  // An open check without any visible warning must not look like an empty inbox, neither in
  // the overview nor for the selected server. The counter says that it is incomplete.
  const dashboardNav = page.getByRole("navigation",{name:"Dashboard"});
  // Waits until aria-describedby of the Alerts link resolves to this text, "" means no description.
  const alertsDescription = expected => page.waitForFunction(text => {
    const link = document.querySelector('nav[aria-label="Dashboard"] a[href="/alerts"]');
    const ids = (link?.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(Boolean);
    return !!link && ids.map(id => document.getElementById(id)?.textContent.trim() ?? "").join(" ") === text;
  }, expected);
  const emptyInbox = page.getByText("No alerts yet",{exact:true});
  paginated = "sparse";
  openChecks = true;
  await page.goto(origin + "/alerts");
  await page.getByText(/Select a server to check it separately/).waitFor();
  assert.equal(await emptyInbox.count(),0);
  await alertsDescription("Alert count incomplete");
  // The status must not replace the name of the link.
  assert.equal(await dashboardNav.getByRole("link",{name:/^Alerts/}).count(),1);
  assert.deepEqual(countQueries.at(-1), alertOptIn);
  await serverFilter.selectOption("999123");
  await pendingAccess.waitFor();
  assert.equal(await emptyInbox.count(),0);
  // Once the check is done, the same empty list really is empty.
  openChecks = false;
  await refreshAlerts.click();
  await emptyInbox.waitFor();
  assert.equal(await pendingAccess.count(),0);

  // The team role shows the warning while the check is open, so the confirmation can be
  // repeated. After the role is removed the stale entry answers like a missing one.
  teamRole = true;
  openChecks = true;
  await page.goto(origin + "/alerts");
  // The known part of the count stays in the link name, the description adds the status.
  await dashboardNav.getByRole("link",{name:/^Alerts\s*1/}).waitFor();
  await alertsDescription("Alert count incomplete");
  await retryCheck.click();
  await page.getByText("Discord access check is still pending",{exact:true}).waitFor();
  assert.equal(await retryCheck.count(),1);
  // No server is selected here, so the scope comes from the alert itself.
  assert.deepEqual(alertPosts.at(-1), {path:"/api/alerts/ticket/read", ...singleOptIn, scope:"guild:999123"});
  teamRole = false;
  openChecks = false;
  await retryCheck.click();
  await page.getByText("Alert not found",{exact:true}).waitFor();
  await refreshAlerts.click();
  await emptyInbox.waitFor();
  assert.equal(await warningTitle.count(),0);

  // An older server does not say whether its answer is complete. Some send false even when a
  // check is unfinished, like the real list of ac2d80c9. Without the version marker that confirms
  // neither the list nor the counter. Zero must not look like an empty inbox, and a known number
  // is only a lower bound.
  const overviewPending = page.getByText(/Select a server to check it separately/);
  const unconfirmedAccess = page.getByText("This server version cannot confirm ticket access. Refresh to try again.",{exact:true});
  // Without a usable filter, neither a select nor any text may offer to choose a server.
  const noServerChoice = async () => {
    assert.equal(await serverFilter.count(),0);
    assert.equal(await page.getByText(/select a server/i).count(),0);
  };
  for (const fields of [{}, {verification_pending:false}]) {
    oldListFields = oldCountFields = fields;
    for (const [count, name] of [[0, /^Alerts\s*…$/], [3, /^Alerts\s*3\+$/]]) {
      oldUnread = count;
      await page.goto(origin + "/alerts");
      await unconfirmedAccess.waitFor();
      await noServerChoice();
      assert.equal(await emptyInbox.count(),0);
      assert.equal(await pending.count(),count);
      await dashboardNav.getByRole("link",{name}).waitFor();
      await alertsDescription("Alert count incomplete");
    }
  }
  // The notice after a partial Mark all read follows the same rule.
  olderUnread = true;
  assert.deepEqual(await alertQuery(() => markAll.click()), freshList);
  await incompleteNotice.waitFor();
  await unconfirmedAccess.waitFor();
  await noServerChoice();

  // The current server confirms an empty list explicitly.
  oldUnread = undefined;
  await page.goto(origin + "/alerts");
  await emptyInbox.waitFor();
  assert.equal(await overviewPending.count(),0);
  assert.equal(await unconfirmedAccess.count(),0);
  // With an open check but no server to choose, only a refresh is suggested.
  const isAlertList = url => url.pathname === "/api/alerts";
  await page.route(isAlertList, route => route.fulfill({json:{
    alerts:[], scopes:["account:1"], verification_version:1, verification_pending:true,
  }}), {times:1});
  await refreshAlerts.click();
  await pendingAccess.waitFor();
  await noServerChoice();
  assert.equal(await unconfirmedAccess.count(),0);
  assert.equal(await emptyInbox.count(),0);
  // An answer without a list is an error.
  await page.route(isAlertList,
    route => route.fulfill({json:{verification_version:1, verification_pending:false}}), {times:1});
  await refreshAlerts.click();
  await page.getByText("Failed to load alerts",{exact:true}).waitFor();
  assert.equal(await emptyInbox.count(),0);

  // The server is rolled back under an open tab. One older server ignores guild and after, the
  // other one filters by guild and refuses the v2 cursor with 400. Both send every scope and no
  // version marker. The view must return to the overview. It must not show these alerts under
  // the chosen server or on an older page, and the refused cursor must not remain as an error.
  const oldScopes = ["guild:100", "guild:999123"];
  const plainOverview = async () => {
    for (const scope of oldScopes) await page.getByText("Old notice " + scope,{exact:true}).waitFor();
    // Long enough for repeated reloads to show up in alertQueries.
    await page.waitForTimeout(500);
    await unconfirmedAccess.waitFor();
    await noServerChoice();
    assert.equal(await nextAlerts.count() + await previousAlerts.count(),0);
    assert.equal(await page.getByText("invalid alert cursor",{exact:true}).count(),0);
  };
  for (const pages of [false, true]) {
    // Next page of a chosen server, a server chosen in the overview, next page of the overview.
    for (const [withGuild, withCursor] of [[true, true], [true, false], [false, true]]) {
      oldUnread = undefined;
      paginated = "paging";
      await page.goto(origin + "/alerts");
      await serverFilter.waitFor();
      if (withGuild && withCursor) {
        await serverFilter.selectOption("999123");
        await warningTitle.waitFor();
      }
      oldPages = pages;
      oldUnread = oldScopes.length;
      oldListFields = {scopes:["account:1", ...oldScopes], alerts:oldScopes.map(scope => ({
        ...ordinaryAlert, id:"old-" + scope, title:"Old notice " + scope, scope, read:false, can_acknowledge:undefined,
      })), ...(pages && {can_mark_all:true, has_more:false, next_cursor:null, verification_pending:false})};
      const first = alertQueries.length;
      await (withCursor ? nextAlerts.click() : serverFilter.selectOption("999123"));
      await plainOverview();
      const [sent, ...reloads] = alertQueries.slice(first);
      assert.equal(sent.guild, withGuild ? "999123" : undefined);
      assert.equal(/^v2:/.test(sent.after ?? ""), withCursor);
      // Exactly one reload follows, without the server and the cursor.
      assert.deepEqual(reloads, [freshList]);
      // The server is also gone from the next request.
      assert.deepEqual(await alertQuery(() => refreshAlerts.click()), freshList);
    }
  }
  // Opening the overview on the old server takes a single request.
  const opened = alertQueries.length;
  await page.goto(origin + "/alerts");
  await plainOverview();
  assert.deepEqual(alertQueries.slice(opened), [freshList]);
  oldUnread = undefined;
  oldPages = false;

  // Any other error of the next page stays visible without a reload. If the overview is refused
  // too, its error is shown and it is not loaded again.
  for (const [status, error, reloads] of [
    [503, "unavailable", []],
    [400, "bad request", []],
    [400, "invalid alert cursor", [freshList]],
  ]) {
    await page.goto(origin + "/alerts");
    await nextAlerts.waitFor();
    const refused = [];
    const refuse = route => {
      refused.push(Object.fromEntries(new URL(route.request().url()).searchParams));
      return route.fulfill({status, json:{error}});
    };
    await page.route(isAlertList, refuse);
    await nextAlerts.click();
    const message = page.getByText(error,{exact:true});
    await message.waitFor();
    await page.waitForTimeout(500);
    assert.equal(await message.count(),1);
    assert.match(refused[0].after, /^v2:/);
    assert.deepEqual(refused.slice(1), reloads);
    await page.unroute(isAlertList, refuse);
  }

  // The chosen server is gone from the answer after a refresh, on its next page, or right when it
  // is chosen. The view must return to all servers by itself instead of showing an empty inbox
  // and asking for the lost server again.
  const otherNotice = page.getByText("Other notice",{exact:true});
  for (const action of ["refresh", "next page", "choose"]) {
    paginated = "paging";
    await page.goto(origin + "/alerts");
    await serverFilter.waitFor();
    if (action !== "choose") {
      await serverFilter.selectOption("999123");
      await warningTitle.waitFor();
    }
    if (action === "refresh") {
      await nextAlerts.click();
      await pageTwo.waitFor();
      // A failed request says nothing about the access, so the server stays chosen. The outage
      // answer isn't recorded, an automatic reload after it would be.
      const failed = alertQueries.length;
      outage.add("/api/alerts");
      await refreshAlerts.click();
      await page.getByText("unavailable",{exact:true}).waitFor();
      await page.waitForTimeout(500);
      assert.equal(await serverFilter.inputValue(),"999123");
      assert.deepEqual(alertQueries.slice(failed), []);
    }
    paginated = "revoked";
    const first = alertQueries.length;
    if (action === "refresh") await refreshAlerts.click();
    else if (action === "next page") await nextAlerts.click();
    else await serverFilter.selectOption("999123");
    await otherNotice.first().waitFor();
    await page.waitForTimeout(500);
    const [sent, ...reloads] = alertQueries.slice(first);
    assert.equal(sent.guild, "999123");
    assert.equal(/^v2:/.test(sent.after ?? ""), action === "next page");
    // Exactly one reload follows, without the server and the cursor.
    assert.deepEqual(reloads, [freshList]);
    assert.equal(await serverFilter.inputValue(),"");
    assert.deepEqual(await serverFilter.locator("option").allTextContents(), ["All servers", "100"]);
    assert.equal(await otherNotice.count(),100);
    assert.equal(await emptyInbox.count(),0);
    await pageOne.waitFor();
    assert.ok(await previousAlerts.isDisabled());
    // The pages start over for all servers, and Refresh stays there.
    assert.deepEqual(await alertQuery(() => nextAlerts.click()), {...freshList, after:"v2:0:revoked:1234:other-99"});
    await pageTwo.waitFor();
    assert.deepEqual(await alertQuery(() => refreshAlerts.click()), freshList);
    await pageOne.waitFor();
    assert.equal(await serverFilter.inputValue(),"");
  }

  // A complete count shows its number without the incomplete status.
  paginated = false;
  ordinaryAlert.read = false;
  await page.goto(origin + "/alerts");
  await dashboardNav.getByRole("link",{name:/^Alerts\s*2$/}).waitFor();
  await alertsDescription("");

  // Clicks Mark read on the alert with this text and returns every confirmation sent for it.
  const confirmAlert = async text => {
    const first = alertPosts.length;
    await Promise.all([
      page.waitForResponse(r => new URL(r.url()).pathname === "/api/alerts/notice/read"),
      page.getByRole("listitem").filter({hasText:text}).getByRole("button",{name:"Mark read",exact:true}).click(),
    ]);
    return alertPosts.slice(first);
  };
  // An ordinary server alert is confirmed with its own scope, just like a ticket warning.
  const noticeRead = {path:"/api/alerts/notice/read", ...singleOptIn};
  assert.deepEqual(await confirmAlert("health_low"), [{...noticeRead, scope:"guild:123"}]);
  await pending.waitFor({state:"detached"});
  // An account alert belongs to no server and is confirmed without a scope.
  Object.assign(ordinaryAlert, {title:"Account notice", kind:"notice", scope:"account:1", read:false});
  await refreshAlerts.click();
  assert.deepEqual(await confirmAlert("account:1"), [noticeRead]);
  await pending.waitFor({state:"detached"});
  await nav("Servers");
  await heading("Servers");
  await width("servers");
  await shot("servers-mobile");
  user.is_operator = true;
  await page.setViewportSize({width:1440,height:940});
  await page.goto(origin + "/admin");
  await heading("Instance control");
  await restoredLayout(90, "Server platforms");
  await page.reload();
  await heading("Instance control");
  await restoredLayout(90, "Server platforms");
  await shot("operator");

  await page.getByRole("tab",{name:"Accounts", exact:true}).click();
  await heading("Accounts");
  await page.getByRole("button",{name:"Log out"}).click();
  await page.getByPlaceholder("Email",{exact:true}).waitFor();
  assert.equal(loggedIn, false);
  assert.deepEqual(errors,[]);
  // No later view requested a theme script either.
  assert.deepEqual([...themeRequests], []);
  console.log("Dashboard browser checks passed");
} catch (error) {
  console.error("At",page.url(), "errors", errors.slice(0,4), "recent calls",calls.slice(-8));
  console.error((await page.locator("body").innerText()).slice(0,500));
  await shot("dashboard-error");
  throw error;
} finally {
  await browser.close();
}

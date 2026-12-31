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
const guildMetrics = {...timeline,activity,
  moderation:{cases_total:30,cases_in_window:30,human_cases:30,automated_cases:0,active_strikes:0,
    active_jails:0,by_action:{warn:30},top_moderators:[],cases_daily:values},
  kpis:{cases:30,strikes:0,jails:0,messages:30,joins:0,leaves:0,net:0,voice_hours:0}};
const instanceMetrics = {...timeline,accounts:series,teams:series,servers:series,leads:series,
  kpis:{accounts:30,operators:1,disabled_accounts:0,teams:30,servers:30,active_sessions:1,leads:30},
  by_provider:{discord:30},by_platform:{discord:30},by_lead_status:{open:30},recent_accounts:[],recent_leads:[]};
let retryMetrics = true;
const calls = [];
const errors = [];
let loggedIn = false;
let saved;
const assets = new Map();

async function respond(route) {
  const request = route.request();
  const url = new URL(request.url());
  if (url.origin !== origin) return route.abort();
  const path = url.pathname;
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
  if (path === "/api/alerts/unread-count") return send({unread:2});
  if (path === "/api/alerts") return send({alerts:[]});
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
  if (path === "/api/admin/metrics") return send(instanceMetrics);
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
  console.log("Home gzip bytes including theme", [...assets.values()].reduce((a,b)=>a+b,0));
  await page.getByLabel("Tickets for Design community").click();
  await page.getByText("Example support case").first().waitFor();
  await page.reload();
  await page.getByText("Example support case").first().waitFor();
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox").fill("tickets");
  await page.getByRole("option",{name:/^Tickets .*Channels|^Tickets .*Community|^Tickets .*Settings/i}).first().click();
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
  await page.locator("main svg[role=img]").first().waitFor();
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
  await nav("Teams");
  await heading("Teams");
  await page.goto(origin + "/teams/7");
  await heading("Team settings");
  await nav("Account");
  await heading("Account");
  await nav("Alerts");
  await heading("Alerts");
  await nav("Servers");
  await heading("Servers");
  await width("servers");
  await shot("servers-mobile");
  user.is_operator = true;
  await page.setViewportSize({width:1440,height:940});
  await page.goto(origin + "/admin");
  await heading("Instance control");
  await page.locator("main svg[role=img]").first().waitFor();
  await shot("operator");

  await page.getByRole("tab",{name:"Accounts", exact:true}).click();
  await heading("Accounts");
  await page.getByRole("button",{name:"Log out"}).click();
  await page.getByPlaceholder("Email",{exact:true}).waitFor();
  assert.equal(loggedIn, false);
  assert.deepEqual(errors,[]);
  console.log("Dashboard browser checks passed");
} catch (error) {
  console.error("At",page.url(), "errors", errors.slice(0,4), "recent calls",calls.slice(-8));
  console.error((await page.locator("body").innerText()).slice(0,500));
  await shot("dashboard-error");
  throw error;
} finally {
  await browser.close();
}

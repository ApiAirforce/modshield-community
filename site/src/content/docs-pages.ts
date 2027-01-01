/**
 * Full English docs body content keyed by slug ("" = overview).
 * Kept separate from nav so we can grow pages without touching the sidebar tree.
 */

export type DocPage = {
  title: string;
  description: string;
  /** Plain text for client-side search */
  searchText: string;
  /** HTML body fragments as markdown-ish sections rendered in the template */
  sections: { h: string; html: string }[];
};

/** Strip HTML + collapse whitespace for full-text search. */
function plain(html: string): string {
  return html
    .replace(/<script[\s\S]*?<\/script>/gi, " ")
    .replace(/<style[\s\S]*?<\/style>/gi, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/&nbsp;/gi, " ")
    .replace(/&amp;/gi, "&")
    .replace(/&lt;/gi, "<")
    .replace(/&gt;/gi, ">")
    .replace(/&quot;/gi, '"')
    .replace(/&#39;|&apos;/gi, "'")
    .replace(/\s+/g, " ")
    .trim();
}

function page(
  title: string,
  description: string,
  sections: { h: string; html: string }[],
): DocPage {
  const searchText = [title, description, ...sections.map((s) => `${s.h} ${plain(s.html)}`)]
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
  return { title, description, searchText, sections };
}

export const DOC_PAGES: Record<string, DocPage> = {
  "": page(
    "Documentation",
    "Everything you need to set up ModShield, tune moderation, grow your community, and automate with the API.",
    [
      {
        h: "Welcome",
        html: `<p><strong>ModShield</strong> is hosted moderation for <strong>Discord</strong>, <strong>Telegram</strong>, and <strong>Slack</strong> — one engine, one dashboard, nothing to deploy. These docs cover setup, every feature, teams, billing, and the public REST API.</p>
<ul>
<li><a href="/docs/getting-started">Getting started</a> — invite, login, first filters</li>
<li><a href="/docs/dashboard">Web dashboard</a> — configure without slash commands</li>
<li><a href="/features">Feature overviews</a> — product pages for moderation and community tools</li>
<li><a href="/docs/features/link-filter">Feature setup guides</a> — configure filters, jail, AI, tickets, and more</li>
<li><a href="/docs/api">REST API</a> — automate what the dashboard does</li>
</ul>`,
      },
      {
        h: "How docs are organised",
        html: `<p>Use the <strong>sidebar</strong> to jump between sections. The search box filters pages by title and content. Product UI and API examples are in English; the marketing site is available in many languages.</p>`,
      },
    ],
  ),

  "getting-started": page(
    "Getting started",
    "Add ModShield and turn on protection in minutes.",
    [
      {
        h: "1. Add the bot",
        html: `<p>Invite ModShield to your Discord server with the <strong>bot</strong> and <strong>applications.commands</strong> scopes (the invite link from the site or dashboard includes both). For Telegram, add the bot to your group as an <strong>admin</strong> with permission to delete messages and restrict members (supergroups for mute/jail).</p>`,
      },
      {
        h: "2. Open the dashboard",
        html: `<p>Sign in at the <a href="/#">dashboard</a> with Discord, Telegram, or email. Every server you administer (and the bot is in) appears in the list. Group them into a <a href="/docs/teams">team</a> when you want to invite other mods.</p>`,
      },
      {
        h: "3. Enable filters",
        html: `<p>Open a server → Settings. Start with <a href="/docs/features/link-filter">Link filter</a> and <a href="/docs/features/flood-filter">Flood filter</a>, set a <a href="/docs/features/cases">mod-log channel</a>, then layer automod, raid, and jail as needed. Everything is <strong>off by default</strong> until you enable it.</p>`,
      },
      {
        h: "Slash commands",
        html: `<p>Admins can also configure via Discord slash commands. If commands do not appear, re-invite the bot with the <code>applications.commands</code> scope. Global registration can take up to about an hour.</p>`,
      },
    ],
  ),

  dashboard: page(
    "Web dashboard",
    "Configure every per-server setting and review cases from the browser.",
    [
      {
        h: "What you can do",
        html: `<p>The dashboard is the primary control plane for ModShield: toggle features, edit thresholds, browse cases/strikes/jails, manage teams and API keys, and (when configured) upgrade to Premium.</p>
<ul>
<li>Per-server config sections (same validation as slash commands)</li>
<li><strong>Setup</strong> — onboarding checklist with skip / mark done</li>
<li><strong>Health</strong> — server health score and issues (slash access, setup gaps)</li>
<li><strong>Analytics</strong> — customizable widgets (messages, member flow, mod charts)</li>
<li><strong>Cases</strong> — workflow status, staff notes, CSV export</li>
<li><strong>Config templates</strong>, backup/clone, structure recovery</li>
<li><strong>Audit</strong> — who changed which config section</li>
<li><strong>Alerts</strong> and <strong>weekly digests</strong> (see linked docs)</li>
<li><strong>Ctrl/⌘K</strong> command palette — jump to servers, tabs, and settings sections</li>
<li>Account settings, themes, linked providers, <a href="/docs/billing">billing</a></li>
</ul>`,
      },
      {
        h: "Access",
        html: `<p>You see a server if you have <strong>Manage Server</strong> on Discord (or admin on Telegram) and the bot is present — or if a team has claimed the server and your role allows access.</p>`,
      },
      {
        h: "Keyboard",
        html: `<p>Press <kbd>Ctrl</kbd>+<kbd>K</kbd> (Windows) or <kbd>⌘</kbd>+<kbd>K</kbd> (Mac) anywhere in the dashboard to open the command palette. Type a server name, “cases”, “link filter”, etc., then Enter.</p>`,
      },
    ],
  ),

  "dashboard/analytics-alerts": page(
    "Analytics, health & alerts",
    "Widgets, server health scores, and the notifications inbox.",
    [
      {
        h: "Server analytics",
        html: `<p>Open a server → <strong>Analytics</strong>. Add widgets from the catalog (categories + search), resize, drag to reorder, and remove with <strong>×</strong> or the ⋯ menu. Charts support hover tooltips and drag-to-zoom. Layout is saved per account for that server.</p>
<p>Free tier limits the day window; Premium unlocks longer ranges (same policy as insights APIs).</p>`,
      },
      {
        h: "Health",
        html: `<p>Server → <strong>Health</strong> shows a 0–100 score and grade from setup progress, slash-command access, recent case volume, and strikes. Fix items from the issue list (e.g. re-invite the bot with <code>applications.commands</code> if slash commands show Missing Access).</p>`,
      },
      {
        h: "Alerts",
        html: `<p>Header → <strong>Alerts</strong> (badge = unread). Operators get new <a href="/contact">enterprise leads</a>, slash Missing Access, and low-health signals. You also receive weekly digests here when enabled. Mark read or mark all read from the page.</p>`,
      },
      {
        h: "Operator analytics",
        html: `<p>Instance operators (configured in hosting <code>owner_ids</code>) open <strong>Admin</strong> for instance-wide widgets: account growth, premium snapshot, top servers, leads pipeline, and more.</p>`,
      },
    ],
  ),

  "dashboard/digests-templates": page(
    "Digests & config templates",
    "Weekly reports and reusable server configs.",
    [
      {
        h: "Weekly digests",
        html: `<p><strong>Account → Weekly digest</strong>. Opt in, pick weekday and hour (UTC), then Save. Delivery:</p>
<ul>
<li>Always an item in <strong>Alerts</strong></li>
<li>Email when the host has SMTP and your account has an email address</li>
<li>Optional Discord <strong>incoming webhook</strong> URL (discord.com webhooks only)</li>
</ul>
<p>Use <strong>Preview</strong> and <strong>Send now</strong> anytime. Automatic sends run about hourly and at most once every ~6 days.</p>`,
      },
      {
        h: "Config templates",
        html: `<p>Server → Settings → <strong>Config templates</strong>. Save the current server’s settings under a name, then apply that template to another server you can manage. Channel and role IDs are per-server — re-map them after apply (same as clone).</p>
<p>You can still <strong>export/import JSON</strong> or clone from another live server in the same Tools area.</p>`,
      },
    ],
  ),

  teams: page(
    "Teams & roles",
    "Share access without handing out the server owner account.",
    [
      {
        h: "Roles",
        html: `<ul>
<li><strong>Owner</strong> — full team control, membership, invites, transfer</li>
<li><strong>Admin</strong> — edit config, claim servers, API keys</li>
<li><strong>Moderator</strong> — view settings; act on cases/strikes/jails (forgive, unjail). No config edits, claims, or keys</li>
<li><strong>Viewer</strong> — read-only</li>
</ul>
<p>Invite people by single-use link (optional email pin). Claiming a server attaches it to the team so viewers and moderators can still see it even without platform admin rights.</p>`,
      },
      {
        h: "API keys",
        html: `<p>Team owners and admins can mint scoped <a href="/docs/api/authentication">API keys</a> for automation. Keys only act on servers the team has claimed.</p>`,
      },
    ],
  ),

  billing: page(
    "Plans & billing",
    "Hosted free tier includes full core moderation. Premium via DeloPay when you need more AI headroom.",
    [
      {
        h: "Plans",
        html: `<ul>
<li><strong>Free</strong> — full core moderation; community plugins with soft caps (e.g. 5 social watches, 5 schedules, 3 stickies; Insights up to 7 days)</li>
<li><strong>Premium</strong> — <strong>$2.99/month</strong> or <strong>$29.99/year</strong> (USD): higher AI daily budget (500 vs 50 calls/day), anti-nuke <code>auto_snapshot</code>, higher community caps, Insights up to 90 days, premium badge</li>
</ul>
<p>Upgrade from the dashboard under <strong>Account → Billing</strong>. Checkout is hosted by <strong>DeloPay</strong>; card data never hits ModShield. Premium is tied to your <strong>account</strong>; team owners/admins unlock Premium for claimed servers.</p>`,
      },
      {
        h: "Renewals & cancel",
        html: `<p>When DeloPay returns a mandate, ModShield can renew off-session before the period ends. Cancel renewal anytime in the dashboard — you keep Premium until <code>current_period_end</code>. Failed renewals mark the sub past_due (short grace) then Free.</p>`,
      },
      {
        h: "Operator setup",
        html: `<p>Set <code>DELOPAY_API_KEY</code>, <code>DELOPAY_WEBHOOK_SECRET</code>, and <code>DELOPAY_BASE_URL</code> on the bot host. Point the DeloPay shop webhook at <code>https://app.modshield.xyz/api/billing/webhook</code> (HMAC-SHA512).</p>`,
      },
    ],
  ),

  // ── Moderation features ───────────────────────────────────────────────────
  "features/link-filter": page(
    "Link & invite filter",
    "Stop advertising and foreign Discord invites the moment they land.",
    [
      { h: "What it does", html: `<p>Deletes messages with non-whitelisted links, counts strikes, DMs the author, and can jail repeat offenders. Discord invites are resolved to their real guild; vanity shorteners like dsc.gg are followed when possible.</p>` },
      { h: "Configure", html: `<p>Dashboard → Link filter, or slash <code>/whitelist</code> / <code>/setfilter</code>. Whitelist apex domains or <code>*.cdn.example.com</code>. Strikes decay on a window you set. Exempt roles, channels, or specific (user, channel) pairs.</p>` },
      { h: "Platforms", html: `<p>Discord and Telegram (same allowlist rules; enforcement differs by platform).</p>` },
    ],
  ),
  "features/threat-urls": page(
    "Threat-URL intel",
    "Block phishing and brand-abuse links even when they would pass a simple whitelist mindset.",
    [
      {
        h: "What it does",
        html: `<p>Scans message links for known-bad hosts, admin blocklist entries, and Discord/Steam lookalike domains (e.g. <code>dlscord.com</code>, fake nitro sites). Deletes the message, optionally DMs the author, opens a Case note, and can count strikes toward jail. Independent of the link filter whitelist — enable either or both.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Threat-URL intel</strong>. Turn <code>enabled</code> on. Optional: <code>extra_blocklist</code>, <code>allowlist</code> (false positives), lookalike toggles, strike threshold, exemptions.</p>`,
      },
      { h: "Platforms", html: `<p>Discord (primary). Off by default.</p>` },
    ],
  ),
  "features/reports": page(
    "Member reports",
    "Let members flag users to staff with /report.",
    [
      {
        h: "What it does",
        html: `<p>Anyone can run <code>/report user reason</code> when the plugin is enabled. Staff get an embed in <code>staff_channel_id</code>. Optional Case note on the reported user + mod-log. Cooldown per reporter reduces spam.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Member reports</strong>. Set <code>enabled</code>, <code>staff_channel_id</code>, optional <code>min_reason_chars</code>, <code>cooldown_secs</code>, <code>log_case</code>.</p>`,
      },
    ],
  ),
  "features/watchlist": page(
    "Watchlist",
    "Flag users; get alerts when they join or speak.",
    [
      {
        h: "What it does",
        html: `<p>Staff mark a user as watched. When they <strong>join</strong> or <strong>send a message</strong>, ModShield posts to <code>alert_channel_id</code> (5‑minute cooldown per kind). Optional outbound webhook event <code>watch</code>.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Watchlist</strong>, or slash <code>/watch add|remove|list</code>. Enabling requires an alert channel (or a mod-log channel as fallback when using slash).</p>`,
      },
    ],
  ),
  "features/webhooks": page(
    "Outbound webhooks",
    "POST JSON events to your automation stack.",
    [
      {
        h: "What it does",
        html: `<p>When enabled, ModShield POSTs JSON to your HTTPS URL for: <code>case</code>, <code>antinuke</code>, <code>report</code>, <code>threat</code>, <code>watch</code>. Empty <code>events</code> list = all. Optional <code>secret</code> → header <code>X-ModShield-Signature: sha256=…</code> (HMAC-SHA256 of body).</p>`,
      },
      {
        h: "Payload shape",
        html: `<pre><code>{"event":"case","guild_id":"…","ts":1710000000,"data":{…}}</code></pre>
<p>Works with Discord webhook URLs (embeds not auto-formatted — use a bridge if you need Discord embeds) or any HTTP receiver (Zapier, n8n, custom).</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Outbound webhooks</strong>. Set <code>enabled</code>, <code>url</code>, optional <code>secret</code> and <code>events</code> array.</p>`,
      },
    ],
  ),
  "features/flood-filter": page(
    "Flood & raid filter",
    "Catch burst spam, cross-channel spam, and identical-content spam.",
    [
      { h: "What it does", html: `<p>Sliding window per user: trips on channel spread, message burst, or optional identical content. Removes the whole burst with bulk delete where possible, then strike / jail according to policy.</p>` },
      { h: "Configure", html: `<p>Dashboard → Flood / raid filter. Tune thresholds, action, scope (all messages / attachments / links), and exemptions. Optional persisted trip memory so a restart does not forgive an active raider.</p>` },
    ],
  ),
  "features/automod": page(
    "Content automod",
    "Blocklists, caps, mentions, emoji spam, zalgo, duplicates, and attachment rules.",
    [
      {
        h: "Attachments",
        html: `<p>Optional rules (all <code>0</code> / empty = off):</p>
<ul>
<li><code>block_extensions</code> — e.g. <code>exe</code>, <code>bat</code>, <code>dll</code> (no leading dot required)</li>
<li><code>max_attachment_bytes</code> — max size per file</li>
<li><code>max_attachments</code> — max files per message</li>
</ul>
<p>Trips use the same action path as text rules (delete / strike / timeout / jail).</p>`,
      },
      { h: "Rules", html: `<p>Blocklist modes: substring, whole-word, or regex (compiled once, size-limited). Plus caps ratio, mention spam, emoji spam, zalgo, and duplicate-message tracking.</p>` },
      { h: "Actions", html: `<p>Each rule maps to delete / warn / timeout / jail with the shared strike and case pipeline. Exempt roles and channels as usual.</p>` },
    ],
  ),
  "features/jail": page(
    "Escape-proof jail",
    "Snapshot roles, strip them, restore on release — survives leave/rejoin.",
    [
      { h: "How it works", html: `<p>On jail, ModShield stores the member's roles, removes them, and assigns the jail role. Leaving and rejoining re-applies the jail. Timed sentences expire automatically. On Telegram, the same logic drives a supergroup restriction.</p>` },
      { h: "Configure", html: `<p>Set jail role (and optional channel). Used by filters as an escalation action and by moderators directly.</p>` },
    ],
  ),
  "features/raid": page(
    "Raid protection",
    "Join gate and join-velocity lockdown.",
    [
      { h: "Join gate", html: `<p>Kick, ban, or quarantine accounts that are too new or have no avatar (thresholds you set).</p>` },
      { h: "Velocity lockdown", html: `<p>When joins exceed a rate, lockdown latches and screens arrivals until you lift it.</p>` },
    ],
  ),
  "features/antinuke": page(
    "Anti-nuke",
    "Stop a rogue or compromised admin mass-deleting or mass-banning.",
    [
      { h: "What it does", html: `<p>Watches the audit log for mass channel/role deletes or mass bans. When a non-trusted actor trips the threshold, their roles are stripped and you are alerted. Dry-run mode available. Owner and trusted actors are exempt.</p>` },
      { h: "Safety", html: `<p>Fails closed on uncertainty — better to miss a borderline case than strip a real admin on a guess.</p>` },
      {
        h: "Structure recovery",
        html: `<p>Optional rolling snapshots of roles and channels so you can recreate what a nuke deleted.</p>
<ul>
<li>Enable <code>auto_snapshot</code> on the Anti-nuke section (dashboard) — saving with anti-nuke + auto_snapshot on queues an immediate snapshot, then refreshes about every 6 hours.</li>
<li>Or take a snapshot on demand: dashboard → Settings → <strong>Structure recovery</strong> → <em>Take snapshot now</em>.</li>
<li>After a trip, restore with <em>Restore missing roles/channels</em> (best-effort: recreates missing names; does not undo renames or permission overwrites).</li>
<li>On a trip, the bot alerts if a snapshot is available (it never captures post-nuke — that would lock in the damage).</li>
</ul>
<p>Bot needs <strong>Manage Roles</strong> and <strong>Manage Channels</strong>, and its role must sit above roles it recreates.</p>`,
      },
      {
        h: "Config clone",
        html: `<p>Dashboard → Settings → <strong>Config backup &amp; clone</strong>: copy all sections from another server you can read onto the current server (write access required). Channel and role snowflakes are not remapped — re-set IDs on the target. Same engine as JSON export/import.</p>`,
      },
    ],
  ),
  "features/ai-moderation": page(
    "AI moderation",
    "Context-aware classification when rules are not enough.",
    [
      { h: "Behaviour", html: `<p>Optional LLM judge with your per-server policy prompt. Conservative thresholds; <strong>fails open</strong> if the model is down or over budget. Pre-filter skips short messages; daily call cap bounds cost.</p>` },
      { h: "Premium", html: `<p>Free accounts are capped at a lower daily AI budget; Premium raises the ceiling. See <a href="/docs/billing">billing</a>.</p>` },
    ],
  ),
  "features/cases": page(
    "Mod-log & cases",
    "Numbered cases and a public mod-log channel for every action.",
    [
      { h: "Cases", html: `<p>Ban, kick, timeout, warn, note, and automated actions write a numbered case. Warns can auto-escalate to timeout, jail, or ban on your policy. Appeals also open a note case when a member starts an appeal.</p>` },
      {
        h: "Dashboard workflow",
        html: `<p>Server → <strong>Cases</strong>. Each case can be tracked as <code>open</code>, <code>reviewing</code>, or <code>closed</code>, with optional staff notes and assignee id (not posted to Discord). Filter by status, edit in the case dialog, or <strong>Export CSV</strong> for offline review.</p>`,
      },
      { h: "Mod-log channel events", html: `<p>Dashboard → <strong>Mod-log &amp; escalation</strong> (or slash <code>/setmodlog</code>). Optional flags (all off by default):</p>
<ul>
<li><code>log_joins</code> / <code>log_leaves</code> — short join/leave lines</li>
<li><code>log_message_deletes</code> — delete notice; includes author + snippet when the message was in the gateway cache</li>
<li><code>log_role_changes</code> — roles added/removed on members</li>
</ul>` },
      { h: "Analytics", html: `<p>Server → <strong>Analytics</strong> for charts and widgets (cases over time, actions mix, community activity when enabled). Premium raises the day window (same policy as insights APIs).</p>` },
      { h: "Commands", html: `<p>Slash suite: <code>/ban</code> <code>/kick</code> <code>/timeout</code> <code>/warn</code> <code>/note</code> <code>/cases</code> <code>/case</code> <code>/setmodlog</code> <code>/setescalation</code>.</p>` },
    ],
  ),

  "features/verification": page(
    "Verification",
    "Reaction gate: members react on a panel to receive a verified role.",
    [
      {
        h: "Overview",
        html: `<p>Discord-only join unlock. New members can receive an optional <strong>unverified</strong> role; reacting on the panel grants <strong>verified_role_id</strong> and strips the unverified role. Off by default.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Verification</strong>.</p>
<ul>
<li>Set <code>verified_role_id</code> (required when enabled)</li>
<li><strong>Auto panel:</strong> set <code>channel_id</code>, leave <code>message_id</code> empty — the bot posts <code>panel_text</code> and reacts with <code>emoji</code> (default ✅)</li>
<li><strong>Existing message:</strong> set <code>message_id</code> (and emoji) yourself</li>
<li>Optional: <code>unverified_role_id</code>, <code>strip_on_unreact</code></li>
</ul>
<p>Product overview: <a href="/features/verification">Verification</a>.</p>`,
      },
    ],
  ),

  "features/appeals": page(
    "Appeals",
    "Ban/jail appeals via a panel reaction — private channel plus a case note.",
    [
      {
        h: "Overview",
        html: `<p>Members react with 📝 on the appeals panel. ModShield opens a private channel under your category (same shape as tickets). A <strong>case note</strong> is recorded for audit. Staff use <code>!close</code> in the channel. Discord only; off by default.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Appeals</strong>. Set <code>category_id</code> and <code>panel_channel_id</code>; leave <code>panel_message_id</code> empty to auto-post the panel. Optional <code>support_role_id</code> and <code>log_channel_id</code>.</p>
<p>Product overview: <a href="/features/appeals">Appeals</a>.</p>`,
      },
    ],
  ),

  // ── Community ─────────────────────────────────────────────────────────────
  "features/leveling": page(
    "Leveling & XP",
    "Reward chat with levels and role rewards on Discord and Telegram.",
    [
      { h: "Overview", html: `<p>Members earn XP for messages (cooldown-aware). Level-up messages and stacked or single role rewards are configurable. Off by default.</p>` },
      { h: "Configure", html: `<p>Dashboard → Leveling. Enable the plugin, set XP cooldown, optional level-up channel/messages, and map levels to reward roles. Product overview: <a href="/features/leveling">Leveling &amp; XP</a>.</p>` },
    ],
  ),
  "features/community-insights": page(
    "Community activity",
    "Message counts, voice hours, member growth — without storing message content.",
    [
      {
        h: "Overview",
        html: `<p>When enabled, ModShield records <strong>daily aggregates</strong> only: how many messages each member sent, voice time, and joins/leaves. No message content is stored for analytics. Free tier Insights lookback is 7 days; Premium up to 90.</p>
<ul>
<li><code>/stats [user] [days]</code> — your (or another member's) activity</li>
<li><code>/top messages|voice|helpers [days]</code> — leaderboard</li>
<li><code>/privacy optout|optin|status</code> — per-member opt-out of message/voice counting</li>
<li><code>/thanks @user</code> — thread owner or staff credits a helper (optional helper score)</li>
</ul>
<p>Dashboard → server → <strong>Insights</strong> shows moderation insights plus community activity when the plugin is on. Settings → <strong>Community activity</strong> toggles tracking.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → Settings → Community activity. Set <code>enabled</code>, <code>track_messages</code>, <code>track_voice</code>, <code>track_joins</code>, optional ignore channel/role lists, optional <code>member_count_channel_id</code> (renames a channel to <code>Members: N</code>), and default lookback days.</p>
<p>Helper score (optional): set <code>helpers_enabled</code>, <code>thanks_emoji</code> (default 🙏), <code>helpers_threads_only</code>, and optional <code>helper_role_rewards</code> (JSON list of <code>{min_helps, role_id}</code>). One thank per thread.</p>
<p><strong>Telegram:</strong> message and join counts use the same activity store when the plugin is on for <code>tg:…</code> guilds.</p>
<p><strong>Leveling:</strong> enable <code>voice_xp_enabled</code> on the Leveling section to grant XP from Discord voice sessions (per-minute, session cap).</p>
<p><strong>AI cost brake:</strong> on AI moderation, <code>only_first_message</code> runs the classifier only until a member has any tracked activity message.</p>
<p>Staff: <code>/auditroles</code> lists roles with elevated Discord permissions.</p>
<p>API: <code>GET /api/v1/servers/{id}/community-insights?days=7</code> (Bearer key, read scope).</p>`,
      },
    ],
  ),
  "features/reaction-roles": page(
    "Reaction roles",
    "Self-assign roles by reacting to a message.",
    [
      { h: "Overview", html: `<p>Bind emoji → role on a message. Discord only. Off by default.</p>` },
      { h: "Configure", html: `<p>Dashboard → Reaction roles. Point at a panel message and add emoji/role pairs. Bot needs Manage Roles below the roles it grants. Overview: <a href="/features/reaction-roles">Reaction roles</a>.</p>` },
    ],
  ),
  "features/welcome": page(
    "Welcome & goodbye",
    "Greet joiners, note leavers, auto-roles.",
    [
      { h: "Overview", html: `<p>Templates with <code>{user}</code> and <code>{server}</code>. Works on Discord and Telegram. Off by default.</p>` },
      { h: "Configure", html: `<p>Dashboard → Welcome. Set channels, templates, and optional join auto-roles. Overview: <a href="/features/welcome">Welcome &amp; goodbye</a>.</p>` },
    ],
  ),
  "features/custom-commands": page(
    "Custom commands",
    "Your own !commands and keyword auto-responses.",
    [
      { h: "Overview", html: `<p>Prefix commands and keyword triggers with placeholders. Discord and Telegram. Off by default.</p>` },
      { h: "Configure", html: `<p>Dashboard → Custom commands. Add prefix or keyword triggers and response templates. Overview: <a href="/features/custom-commands">Custom commands</a>.</p>` },
    ],
  ),
  "features/social-alerts": page(
    "Social alerts",
    "Announce new YouTube uploads and Reddit posts — no API key required.",
    [
      { h: "Overview", html: `<p>Watch channels/subreddits and post with templates. Discord and Telegram. Off by default.</p>` },
      { h: "Configure", html: `<p>Dashboard → Social alerts. Add YouTube or Reddit watches, destination channel, and template. Overview: <a href="/features/social-alerts">Social alerts</a>.</p>` },
    ],
  ),
  "features/scheduled": page(
    "Scheduled messages",
    "Recurring announcements or one-shot timers.",
    [
      { h: "Overview", html: `<p>Recurring intervals or <code>once_at_unix</code> one-shots. Discord and Telegram. Off by default.</p>` },
      { h: "Configure", html: `<p>Dashboard → Scheduled messages. Choose channel, body, and interval or one-shot time. Overview: <a href="/features/scheduled">Scheduled messages</a>.</p>` },
    ],
  ),
  "features/temp-voice": page(
    "Temp voice",
    "Join-to-create channels with owner controls.",
    [
      { h: "Overview", html: `<p>Hub channel creates private VCs. Owners use <code>!vc name</code>, <code>!vc limit</code>, <code>!vc lock</code>, <code>!vc unlock</code>. Discord only.</p>` },
      { h: "Configure", html: `<p>Dashboard → Temp voice. Set hub voice channel and category for spawned rooms. Bot needs Manage Channels. Overview: <a href="/features/temp-voice">Temp voice</a>.</p>` },
    ],
  ),
  "features/giveaways": page(
    "Giveaways",
    "Reaction-entry giveaways with fair draws and re-roll.",
    [
      { h: "Overview", html: `<p>Dashboard-started giveaways: prize, channel, winners, end time. 🎉 entry. Re-roll excludes prior winners. Discord only.</p>` },
      { h: "Configure", html: `<p>Dashboard → Giveaways. Create a giveaway with prize, channel, winner count, and end time. Re-roll from the same UI when needed. Overview: <a href="/features/giveaways">Giveaways</a>.</p>` },
    ],
  ),
  "features/starboard": page(
    "Starboard",
    "Repost messages that hit an emoji threshold.",
    [
      { h: "Overview", html: `<p>Configurable emoji and threshold. Board post updates or drops when stars fall. Discord only.</p>` },
      { h: "Configure", html: `<p>Dashboard → Starboard. Pick emoji, threshold, and board channel. Overview: <a href="/features/starboard">Starboard</a>.</p>` },
    ],
  ),
  "features/tickets": page(
    "Tickets",
    "Support tickets from a panel reaction.",
    [
      { h: "Overview", html: `<p>🎫 opens a private channel under a category. <code>!close</code> closes it. Optional support role and log channel. With transcripts on, a plain-text history file is posted to the log channel (up to 500 messages).</p>` },
      { h: "Who may open", html: `<p>Optional <code>allowed_role_ids</code>: if set, the opener must hold at least one of those Discord roles. Empty = anyone who can react may open. Denied users get <code>deny_message</code> in the panel channel.</p>` },
      { h: "Priority by role", html: `<p><code>priority_rules</code> map Discord roles to placement. When multiple rules match, the <strong>highest</strong> <code>priority</code> wins. Each rule may set <code>name_prefix</code> (channel name), <code>category_id</code>, <code>support_role_id</code>, and a short <code>label</code>. Open message placeholders: <code>{user}</code>, <code>{priority}</code>, <code>{label}</code>.</p>
<pre><code>[
  {"role_id":"ROLE_VIP","priority":100,"name_prefix":"vip","label":"VIP","category_id":"","support_role_id":""},
  {"role_id":"ROLE_PARTNER","priority":50,"name_prefix":"p","label":"Partner"}
]</code></pre>` },
      { h: "Staff inbox", html: `<p>Open tickets appear under Dashboard → Server → <strong>Tickets</strong> (same guild). Staff can filter by status, claim (assignee), set <code>open</code> / <code>claimed</code> / <code>waiting</code> / <code>closed</code>, and add notes. Conversation stays in Discord; <code>!close</code> marks the row closed. Tickets opened before this feature only appear if re-opened after deploy.</p>` },
      { h: "Queue routing", html: `<p>Optional and off by default. Each open ticket gets a queue status, and the ticket channel can move to a category for that status. Existing ticket settings keep working unchanged.</p>
<ul>
<li><strong>Waiting for Team</strong> — the ticket is created or the opener replies</li>
<li><strong>Waiting for User</strong> — ticket staff post a public reply</li>
<li><strong>Waiting for Owner</strong> — only when authorized staff run <code>!ticket status owner</code>. Normal messages never leave it. Only authorized staff can release it with <code>!ticket status team</code> or <code>user</code>.</li>
</ul>
<p>Not counted: bots, webhooks, system messages, members who are neither the opener nor staff, messages starting with an ignored prefix (<code>//</code> by default) or <code>!</code>, messages removed by moderation filters, and tickets closed in Discord or the dashboard. The queue status is separate from claim and close.</p>` },
      { h: "Queue setup", html: `<ol>
<li>Create one category per status you want to route (skip any you don't want moved). The bot needs <strong>Manage Channels</strong> there and in the normal ticket category.</li>
<li>Dashboard → Settings → Tickets: enable queue routing and choose a different category for Team, User and Owner. In the classic editor, set the <code>queue</code> JSON:</li>
</ol>
<pre><code>{
  "enabled": true,
  "team_category_id": "CATEGORY_TEAM",
  "user_category_id": "CATEGORY_USER",
  "owner_category_id": "CATEGORY_OWNER",
  "staff_role_ids": ["ROLE_STAFF"],
  "escalation_role_ids": ["ROLE_LEAD"],
  "move_priority_tickets": false,
  "internal_prefixes": ["//"]
}</code></pre>
<p><strong>Who may do what:</strong> staff are <code>staff_role_ids</code>, the ticket support role(s) and the server owner. Moving into or out of Waiting for Owner needs a role in <code>escalation_role_ids</code> (empty = server owner only). Authority is checked when the command runs.</p>
<p><strong>Commands</strong> (staff only, inside the ticket): <code>!ticket status</code> shows the status; <code>!ticket status team|user|owner</code> sets it. Repeating the current status moves the ticket back into its category, for example after you fixed a category.</p>
<p>If Discord cannot confirm a move and the bot cannot post a warning in the ticket, check <strong>Alerts</strong> in the dashboard. Find the channel by ID in Discord and use the status command above to correct its queue. Check again if an earlier move may still be pending. Reading the category or acknowledging the alert does not resolve an incident. A manual move can look identical to a delayed edit. Repairs can correct the current category. Unconfirmed edits and incidents from before tracking began stay flagged while the Discord channel can still be routed. Closing and reopening a dashboard record does not cancel a pending edit.</p>
<p>Ticket warnings require a current team role or verified Discord management access. Team viewers can read warnings. Select a server in <strong>Alerts</strong> to check access separately, then choose <strong>Older alerts</strong> to see older entries. Bulk acknowledgement is available in All servers.</p>
<p>The Alerts inbox and ticket links require the Svelte dashboard. Classic has no Alerts inbox. If you self-host, run <code>npm ci</code> and <code>npm run build</code> in <code>dashboard-web</code>, deploy <code>dashboard-web/dist</code> in the bot’s working directory, set <code>DASHBOARD_UI=next</code> and restart the bot.</p>
<p><strong>Placement:</strong> moving only changes the category. Channel permissions are never edited or synced. Categories must belong to the same server. If the Team category can't take a new ticket (for example, it is full), the ticket opens in the normal category. Tickets under a priority rule with their own category stay there unless <code>move_priority_tickets</code> is on. Tickets opened before routing was enabled are not moved automatically.</p>` },
      { h: "Configure", html: `<p>Dashboard → Settings → Tickets. Set panel, category, support role, allow-list, priority rules, log channel, transcripts, and optional queue routing. Overview: <a href="/features/tickets">Tickets</a>.</p>` },
    ],
  ),

  "features/sticky": page(
    "Sticky messages",
    "Re-post a fixed message after each human message in a channel.",
    [
      {
        h: "Overview",
        html: `<p>Keep rules or info at the bottom of a channel without manual pins. After every non-bot message, ModShield deletes the previous sticky bot message and posts <code>content</code> again. Discord only; off by default.</p>`,
      },
      {
        h: "Configure",
        html: `<p>Dashboard → <strong>Sticky messages</strong>:</p>
<ol>
<li>Turn <code>enabled</code> on</li>
<li>Use <strong>Add sticky</strong> (channel ID + message) for each channel — or edit the <code>entries</code> JSON</li>
<li>Save. Adding the same channel again updates its content.</li>
</ol>
<p><code>last_message_id</code> is updated by the bot after each re-post. Max 50 channels; content max 2000 characters.</p>
<p>Product overview: <a href="/features/sticky">Sticky messages</a>.</p>`,
      },
    ],
  ),

  // ── Platforms & API ───────────────────────────────────────────────────────
  "platforms/discord": page(
    "Discord",
    "Primary gateway: slash commands, reactions, voice, full moderation suite.",
    [
      { h: "Invite scopes", html: `<p>Always include <code>bot</code> and <code>applications.commands</code>. Missing the commands scope causes slash registration errors.</p>` },
      { h: "Permissions", html: `<p>Manage messages, roles, channels, timeouts, bans — match the features you enable. Prefer least privilege.</p>` },
    ],
  ),
  "platforms/telegram": page(
    "Telegram",
    "Same moderation brain in groups and private assistant chats.",
    [
      {
        h: "Groups",
        html: `<p>Bot must be admin (delete + ban-users). Mute/jail needs a <strong>supergroup</strong>. Config is per <code>tg:{chat_id}</code> in the dashboard.</p>
<ul>
<li><strong>Pipeline:</strong> flood → automod (text + attachments) → threat-URL → AI → link filter</li>
<li><strong>Cases + mod-log:</strong> enforcement writes Case notes; set mod-log to a chat id for posts</li>
<li><strong>Reports:</strong> <code>/report &lt;reason&gt;</code> as a reply, or <code>/report &lt;user_id&gt; &lt;reason&gt;</code></li>
<li><strong>Watchlist:</strong> <code>/watch add|remove|list</code> — alerts on join/message to a staff chat id</li>
<li><strong>Admin commands:</strong> <code>/modstatus</code>, <code>/setfilter</code>, <code>/setthreat</code>, <code>/setflood</code>, <code>/setautomod</code>, <code>/blocklist</code>, <code>/strikes</code>, …</li>
<li><strong>Community:</strong> leveling, welcome, custom commands, social alerts, scheduled messages</li>
<li><strong>Webhooks:</strong> case / threat / report / watch events when outbound webhooks are enabled</li>
</ul>
<p>Discord-only plugins (reaction roles, tickets, anti-nuke, role jail) do not apply.</p>`,
      },
      { h: "Private", html: `<p>Optional assistant skills (/ask, /link, /balance) when integration keys are configured.</p>` },
    ],
  ),
  "platforms/slack": page(
    "Slack",
    "Full workspace moderation: HTTP Events, Socket Mode, slash commands, and the same core filters as Discord.",
    [
      {
        h: "What is included",
        html: `<p>Guild key: <code>slack:{TEAM_ID}</code> (workspace-wide). Channel IDs for exemptions and destinations.</p>
<ul>
<li><strong>Filters:</strong> link, threat-URL, flood, automod (text + attachments)</li>
<li><strong>Community:</strong> leveling (/rank, /levels), welcome/goodbye on channel join/leave, custom commands</li>
<li><strong>Reports:</strong> <code>/report @user reason</code> → staff channel with Mark handled / Acknowledge buttons</li>
<li><strong>Watchlist:</strong> <code>/watch add|remove|list</code> — alerts on channel join/message</li>
<li><strong>Scheduled messages + social alerts</strong> post into Slack channels when the guild is <code>slack:…</code></li>
<li><strong>Cases:</strong> recorded + optional mod-log + outbound webhooks (<code>case</code> / <code>threat</code> / <code>report</code> / <code>watch</code>)</li>
<li><strong>Slash + in-channel admin commands</strong> (see below)</li>
<li><strong>Delivery:</strong> HTTP Events API and/or Socket Mode</li>
</ul>
<p><strong>Not ported (Discord-only by design):</strong> anti-nuke / structure snapshots, reaction roles, temp voice, tickets, Discord role jail.</p>
<p><strong>Multi-workspace:</strong> one Slack app + optional <code>SLACK_EXTRA_BOT_TOKENS=T1:xoxb-…,T2:xoxb-…</code> for per-install bot tokens (shared signing secret / Socket Mode).</p>`,
      },
      {
        h: "Enforcement mapping",
        html: `<ul>
<li><strong>Delete</strong> → <code>chat.delete</code></li>
<li><strong>Warn</strong> → <code>chat.postEphemeral</code></li>
<li><strong>Jail / timeout</strong> → <code>conversations.kick</code> + strike</li>
<li><strong>Mod-log</strong> → post to configured channel ID</li>
</ul>
<p>Workspace admins / owners are never moderated.</p>`,
      },
      {
        h: "Slash commands",
        html: `<p>Register these in the Slack app (same Request URL as events, or the dedicated commands URL):</p>
<ul>
<li><code>/report</code> · <code>/watch</code> · <code>/modstatus</code> · <code>/modhelp</code></li>
<li><code>/setfilter</code> · <code>/whitelist</code> · <code>/setflood</code> · <code>/setautomod</code> · <code>/blocklist</code> · <code>/setthreat</code></li>
<li><code>/strikes</code> · <code>/rank</code> · <code>/levels</code></li>
</ul>
<p>Admins can also use in-channel <code>!modstatus</code>, <code>!watch</code>, <code>!setfilter enabled=true</code>, etc. Members: <code>!report @user reason</code>.</p>
<p>Command Request URL: <code>https://YOUR_DASHBOARD/api/slack/commands</code> · Interactivity: <code>…/api/slack/interactions</code></p>`,
      },
      {
        h: "HTTP setup",
        html: `<ol>
<li>Create a Slack app at <a href="https://api.slack.com/apps">api.slack.com/apps</a></li>
<li>Bot scopes: <code>chat:write</code>, <code>channels:history</code>, <code>groups:history</code>, <code>channels:read</code>, <code>groups:read</code>, <code>users:read</code>, kick/manage scopes as needed, <code>commands</code></li>
<li>Event Subscriptions URL: <code>…/api/slack/events</code> — events: <code>message.channels</code>, <code>message.groups</code>, <code>member_joined_channel</code>, <code>member_left_channel</code>, <code>app_mention</code></li>
<li>Slash Commands URL: <code>…/api/slack/commands</code></li>
<li>Interactivity Request URL: <code>…/api/slack/interactions</code> (report buttons)</li>
<li>Env: <code>SLACK_BOT_TOKEN</code>, <code>SLACK_SIGNING_SECRET</code></li>
<li><code>[slack] enabled = true</code> in config.toml</li>
<li>Invite the bot into channels; configure in the dashboard (<strong>SL</strong> tag)</li>
</ol>`,
      },
      {
        h: "Socket Mode (no public URL)",
        html: `<p>Generate an <strong>App-Level Token</strong> with <code>connections:write</code> → set <code>SLACK_APP_TOKEN=xapp-…</code>. Enable Socket Mode in the app. The bot opens a WebSocket via <code>apps.connections.open</code> and receives events, slash commands, and interactivity without exposing HTTP (HTTP routes still work if the dashboard is public).</p>`,
      },
      {
        h: "Standalone Slack bind (ops)",
        html: `<p>If Slack HTTP is bound separately from the main dashboard, it listens on <code>[slack].bind</code> (default <code>127.0.0.1:8091</code>). Reverse-proxy <code>/api/slack/*</code> there. On the public hosted product this is already handled for you.</p>`,
      },
    ],
  ),
  api: page(
    "REST API",
    "Automate configuration and read mod-log data with team-scoped keys.",
    [
      {
        h: "Overview",
        html: `<p>The public API is the same engine as the dashboard — JSON over HTTPS with Bearer team keys. Start with <a href="/docs/api/authentication">authentication</a> and the <a href="/docs/api/endpoints">endpoint reference</a>.</p>
<p>Base URL for the hosted product: <code>https://app.modshield.xyz/api/v1</code> (or the dashboard host shown in your account).</p>`,
      },
    ],
  ),
  "api/authentication": page(
    "API authentication",
    "Team API keys as Bearer tokens.",
    [
      {
        h: "Keys",
        html: `<p>Create a key in the dashboard: team → <em>API keys</em> → label + read-only or read-write. Format <code>mb_&lt;id&gt;_&lt;secret&gt;</code>, shown once.</p>
<pre><code>Authorization: Bearer mb_&lt;id&gt;_&lt;secret&gt;</code></pre>
<ul>
<li><strong>read</strong> — all GET routes</li>
<li><strong>write</strong> — PUT config (only if allowed when minting)</li>
</ul>
<p>Keys only see servers the team has claimed. Revoke anytime.</p>`,
      },
    ],
  ),
  "api/endpoints": page(
    "API endpoints",
    "v1 route table relative to the API base.",
    [
      {
        h: "Routes",
        html: `<div class="table-wrap"><table>
<thead><tr><th>Method</th><th>Path</th><th>Scope</th><th>Description</th></tr></thead>
<tbody>
<tr><td><code>GET</code></td><td><code>/me</code></td><td>read</td><td>Calling key: team, scopes, server count</td></tr>
<tr><td><code>GET</code></td><td><code>/servers</code></td><td>read</td><td>Claimed servers for the key's team</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/config</code></td><td>read</td><td>Full moderation config</td></tr>
<tr><td><code>PUT</code></td><td><code>/servers/{id}/config/{section}</code></td><td>write</td><td>Replace one section (validated like the dashboard)</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/config/export</code></td><td>read</td><td>Full export envelope</td></tr>
<tr><td><code>POST</code></td><td><code>/servers/{id}/config/import</code></td><td>write</td><td>Import export JSON</td></tr>
<tr><td><code>POST</code></td><td><code>/servers/{id}/config/clone</code></td><td>write</td><td>Body <code>{"from":"&lt;guild&gt;"}</code></td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/config/audit</code></td><td>read</td><td>Recent config changes</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/structure-snapshot</code></td><td>read</td><td>Snapshot metadata</td></tr>
<tr><td><code>POST</code></td><td><code>/servers/{id}/structure-snapshot</code></td><td>write</td><td>Capture now</td></tr>
<tr><td><code>POST</code></td><td><code>/servers/{id}/structure-snapshot/restore</code></td><td>write</td><td>Restore missing roles/channels</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/onboarding</code></td><td>read</td><td>Setup checklist progress</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/insights</code></td><td>read</td><td>Moderation insights (?days=)</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/community-insights</code></td><td>read</td><td>Community activity: messages, voice, joins (?days=)</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/cases</code></td><td>read</td><td>Recent cases (?limit=)</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/strikes</code></td><td>read</td><td>Strike counts</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/jails</code></td><td>read</td><td>Active jails</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/cases/{case_id}</code></td><td>read</td><td>Single case</td></tr>
<tr><td><code>GET</code></td><td><code>/servers/{id}/cases?user_id=</code></td><td>read</td><td>Filter cases by user</td></tr>
<tr><td><code>POST</code></td><td><code>/servers/{id}/actions/{action}</code></td><td>write</td><td><code>note</code> · <code>warn</code> · <code>timeout</code> · <code>kick</code> · <code>ban</code> · <code>unban</code> · <code>unjail</code></td></tr>
<tr><td><code>POST</code></td><td><code>/servers/{id}/webhooks/test</code></td><td>write</td><td>Enqueue a test webhook event</td></tr>
</tbody>
</table></div>
<p>Errors are JSON <code>{"error":"…"}</code> with 401 / 403 / 404 / 400 / 402 as appropriate. The envelope is additive within v1.</p>`,
      },
      {
        h: "Moderation actions",
        html: `<p>Body JSON:</p>
<pre><code>{
  "user_id": "&lt;platform user id&gt;",
  "reason": "optional",
  "minutes": 10,
  "delete_message_days": 0
}</code></pre>
<ul>
<li><strong>Discord:</strong> full note / warn / timeout / kick / ban (bot needs hierarchy + permissions)</li>
<li><strong>Telegram:</strong> note/warn (case only); timeout = mute; kick = ban+unban; ban = banChatMember</li>
<li><strong>Slack:</strong> note/warn (case + mod-log); kick/timeout record a case (workspace remove is admin-side)</li>
</ul>
<p>Response includes <code>case_id</code>, <code>applied</code>, <code>platform</code>, <code>detail</code>. Actor is recorded as <code>key:&lt;key_id&gt;</code>.</p>`,
      },
      {
        h: "Example",
        html: `<pre><code>curl -H "Authorization: Bearer mb_&lt;id&gt;_&lt;secret&gt;" \\
  https://YOUR_HOST/api/v1/servers

curl -X POST -H "Authorization: Bearer mb_…" -H "Content-Type: application/json" \\
  -d '{"user_id":"123","reason":"spam","minutes":30}' \\
  https://YOUR_HOST/api/v1/servers/GUILD_ID/actions/timeout</code></pre>`,
      },
    ],
  ),
};

export function getDocPage(slug: string): DocPage | undefined {
  return DOC_PAGES[slug];
}

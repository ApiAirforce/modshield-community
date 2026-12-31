<script lang="ts">
  import { Building2, Mail, Server, Users } from "@lucide/svelte";

  import { AreaChart, BarChart, ShareBars } from "@/components/charts";
  import { Badge } from "@/components/ui";
  import { cn } from "@/lib/utils";
  import AdminKpiStrip from "@/views/admin/AdminKpiStrip.svelte";
  import {
    fmtMoney,
    fmtPct,
    fmtUnix,
    fmtVoice,
    shareItems,
    type Metrics,
  } from "@/views/admin/adminMetrics";

  let { type, m }: { type: string; m: Metrics } = $props();

  const topServers = $derived(m.top_servers || []);
  const topMax = $derived(Math.max(1, ...topServers.map((s) => s.messages)));

  const growthRows = $derived([
    { label: "Accounts", new7: m.accounts.new_7d, pct: m.accounts.growth_7d_pct, icon: Users },
    { label: "Servers", new7: m.servers.new_7d, pct: m.servers.growth_7d_pct, icon: Server },
    { label: "Leads", new7: m.leads.new_7d, pct: m.leads.growth_7d_pct, icon: Mail },
    { label: "Teams", new7: m.teams.new_7d, pct: null as number | null | undefined, icon: Building2 },
  ]);

  const healthRows = $derived.by(() => {
    const h = m.health;
    if (!h) return [];
    return [
      { label: "Email", ok: h.email_enabled, detail: h.email_enabled ? "SMTP on" : "off" },
      { label: "Billing", ok: h.billing_enabled, detail: h.billing_enabled ? "DeloPay on" : "off" },
      { label: "Sessions", ok: h.active_sessions > 0, detail: `${h.active_sessions} active` },
      { label: "Operators", ok: h.operators > 0, detail: String(h.operators) },
      { label: "Open leads", ok: true, detail: String(h.open_leads) },
      {
        label: "Disabled accts",
        ok: h.disabled_accounts === 0,
        detail: String(h.disabled_accounts),
      },
    ];
  });

  const premiumItems = $derived(
    m.premium
      ? [
          { label: "active", value: m.premium.active, color: "#f1c40f" },
          { label: "past due", value: m.premium.past_due, color: "#e67e22" },
          { label: "canceled", value: m.premium.canceled, color: "#969ba3" },
        ].filter((x) => x.value > 0)
      : [],
  );

  // Charts need non-negative values: net flow is clamped to positive days.
  const netAbs = $derived((m.activity?.net_daily || []).map((n) => Math.max(0, n)));
</script>

{#if type === "kpi"}
  <AdminKpiStrip {m} />
{:else if type === "account_growth"}
  <div>
    <div class="mb-2 flex flex-wrap items-end justify-between gap-2">
      <div>
        <div class="text-2xl font-semibold tabular-nums">{m.accounts.total}</div>
        <div class="text-xs text-muted-foreground">
          +{m.accounts.new_30d} last 30d · +{m.accounts.new_7d} last 7d{m.accounts.growth_7d_pct !=
          null
            ? ` · WoW ${fmtPct(m.accounts.growth_7d_pct)}`
            : ""}
        </div>
      </div>
    </div>
    <AreaChart
      labels={m.labels}
      series={[{ values: m.accounts.cumulative, color: "var(--accent)", label: "Accounts" }]}
      cumulative
      height={190}
    />
  </div>
{:else if type === "signups_daily"}
  <div>
    <div class="mb-2 text-xs text-muted-foreground">New accounts per day · {m.days}d window</div>
    <BarChart labels={m.labels} values={m.accounts.daily_new} color="var(--accent)" height={180} />
  </div>
{:else if type === "teams_servers"}
  <AreaChart
    labels={m.labels}
    series={[
      { values: m.teams.cumulative, color: "#3ba55d", label: "Teams" },
      { values: m.servers.cumulative, color: "#f0b232", label: "Servers" },
    ]}
    cumulative
    height={200}
  />
{:else if type === "leads_trend"}
  <div>
    <div class="mb-2 flex items-end justify-between">
      <div class="text-2xl font-semibold tabular-nums">{m.leads.total}</div>
      <div class="text-xs text-muted-foreground">
        +{m.leads.new_7d} / 7d · {m.leads.open ?? 0} open
      </div>
    </div>
    <AreaChart
      labels={m.labels}
      series={[{ values: m.leads.cumulative, color: "#e67e22", label: "Leads" }]}
      height={170}
    />
  </div>
{:else if type === "message_volume"}
  {#if !m.activity}
    <p class="text-sm text-muted-foreground">No activity data yet.</p>
  {:else}
    {const act = $derived(m.activity)}
    <div>
      <div class="mb-2 flex flex-wrap items-end justify-between gap-2">
        <div>
          <div class="text-2xl font-semibold tabular-nums">
            {act.messages_total.toLocaleString()}
          </div>
          <div class="text-xs text-muted-foreground">
            messages · {act.guilds_scanned}/{act.guilds_total} servers{act.voice_seconds_total > 0
              ? ` · voice ${fmtVoice(act.voice_seconds_total)}`
              : ""}
          </div>
        </div>
      </div>
      <BarChart labels={m.labels} values={act.messages_daily} color="#1abc9c" height={180} />
    </div>
  {/if}
{:else if type === "member_flow"}
  {#if !m.activity}
    <p class="text-sm text-muted-foreground">No activity data yet.</p>
  {:else}
    {const act = $derived(m.activity)}
    <div>
      <div class="mb-2 flex flex-wrap gap-4 text-sm">
        <div>
          <div class="text-xs text-muted-foreground">Joins</div>
          <div class="font-semibold tabular-nums text-emerald-400">+{act.joins_total}</div>
        </div>
        <div>
          <div class="text-xs text-muted-foreground">Leaves</div>
          <div class="font-semibold tabular-nums text-red-400">−{act.leaves_total}</div>
        </div>
        <div>
          <div class="text-xs text-muted-foreground">Net</div>
          <div
            class={cn(
              "font-semibold tabular-nums",
              act.net_total >= 0 ? "text-emerald-400" : "text-red-400",
            )}
          >
            {act.net_total >= 0 ? "+" : ""}{act.net_total}
          </div>
        </div>
      </div>
      <AreaChart
        labels={m.labels}
        series={[
          { values: act.joins_daily, color: "#3ba55d", label: "Joins" },
          { values: act.leaves_daily, color: "#e2555a", label: "Leaves" },
          { values: netAbs, color: "var(--accent)", label: "Net (positive)" },
        ]}
        height={180}
      />
    </div>
  {/if}
{:else if type === "top_servers"}
  <ul class="space-y-2.5">
    {#if topServers.length === 0}
      <li class="text-sm text-muted-foreground">No server activity.</li>
    {:else}
      {#each topServers as s, i (s.guild)}
        <li
          class="group rounded-md px-1.5 py-1.5 transition-colors hover:bg-secondary/60"
          title={`${s.name || s.guild} · ${s.messages.toLocaleString()} messages · joins ${s.joins ?? 0} · leaves ${s.leaves ?? 0}`}
        >
          <div class="mb-1 flex items-center justify-between gap-2 text-sm">
            <span class="min-w-0 truncate font-medium">
              <span class="mr-1.5 text-muted-foreground">#{i + 1}</span>{s.name || s.guild}
              {#if s.platform}
                <span class="ml-1.5 text-[10px] capitalize text-muted-foreground">{s.platform}</span>
              {/if}
            </span>
            <span class="shrink-0 text-xs tabular-nums text-muted-foreground">
              {s.messages.toLocaleString()} msgs
            </span>
          </div>
          <div class="h-1.5 overflow-hidden rounded-full bg-secondary">
            <div
              class="h-full rounded-full bg-primary/80 transition-all group-hover:bg-primary"
              style:width={`${(s.messages / topMax) * 100}%`}
            ></div>
          </div>
          <div
            class="mt-1 max-h-0 overflow-hidden text-[10px] text-muted-foreground opacity-0 transition-all group-hover:max-h-6 group-hover:opacity-100"
          >
            +{s.joins ?? 0} joins · −{s.leaves ?? 0} leaves
          </div>
        </li>
      {/each}
    {/if}
  </ul>
{:else if type === "premium"}
  {#if !m.premium}
    <p class="text-sm text-muted-foreground">No billing data.</p>
  {:else}
    {const p = $derived(m.premium)}
    <div class="space-y-3">
      <div class="grid grid-cols-2 gap-3">
        <div class="rounded-lg border border-border bg-secondary/30 p-3">
          <div class="text-xs text-muted-foreground">Active Premium</div>
          <div class="mt-1 text-2xl font-semibold tabular-nums">{p.active}</div>
        </div>
        <div class="rounded-lg border border-border bg-secondary/30 p-3">
          <div class="text-xs text-muted-foreground">Est. MRR</div>
          <div class="mt-1 text-2xl font-semibold tabular-nums">{fmtMoney(p.mrr_cents)}</div>
        </div>
      </div>
      <ShareBars items={premiumItems} />
      {#if !p.billing_enabled}
        <p class="text-xs text-muted-foreground">DeloPay billing is off on this instance.</p>
      {/if}
    </div>
  {/if}
{:else if type === "growth_rates"}
  <ul class="divide-y divide-border/60">
    {#each growthRows as r (r.label)}
      {const Icon = $derived(r.icon)}
      <li class="flex items-center justify-between gap-2 py-2.5 text-sm">
        <span class="inline-flex items-center gap-2 font-medium">
          <span class="text-muted-foreground"><Icon class="h-3.5 w-3.5" /></span>
          {r.label}
        </span>
        <span class="flex items-center gap-3 tabular-nums">
          <span class="text-muted-foreground">+{r.new7} / 7d</span>
          <span
            class={cn(
              "min-w-[3.5rem] text-right text-xs font-semibold",
              (r.pct ?? 0) > 0
                ? "text-emerald-400"
                : (r.pct ?? 0) < 0
                  ? "text-red-400"
                  : "text-muted-foreground",
            )}
          >
            {fmtPct(r.pct)}
          </span>
        </span>
      </li>
    {/each}
    <li class="pt-2 text-[11px] text-muted-foreground">
      WoW % needs a ≥14d window (use 30d or 90d).
    </li>
  </ul>
{:else if type === "health"}
  {#if m.health}
    <ul class="space-y-2">
      {#each healthRows as r (r.label)}
        <li class="flex items-center justify-between text-sm">
          <span class="inline-flex items-center gap-2">
            <span class={cn("h-2 w-2 rounded-full", r.ok ? "bg-emerald-500" : "bg-amber-500")}
            ></span>
            {r.label}
          </span>
          <span class="text-xs text-muted-foreground">{r.detail}</span>
        </li>
      {/each}
    </ul>
  {/if}
{:else if type === "providers"}
  <ShareBars items={shareItems(m.by_provider)} />
{:else if type === "platforms"}
  <ShareBars items={shareItems(m.by_platform)} />
{:else if type === "lead_status"}
  <ShareBars items={shareItems(m.by_lead_status)} />
{:else if type === "recent_accounts"}
  <ul class="divide-y divide-border/60">
    {#if m.recent_accounts.length === 0}
      <li class="py-3 text-sm text-muted-foreground">No accounts.</li>
    {:else}
      {#each m.recent_accounts as a (a.id)}
        <li class="flex items-center justify-between gap-2 py-2 text-sm">
          <div class="min-w-0">
            <div class="truncate font-medium">
              {a.display_name || a.id.slice(0, 8)}
              {#if a.disabled}
                <Badge class="ml-1.5" variant="warn">disabled</Badge>
              {/if}
            </div>
            <div class="truncate text-xs text-muted-foreground">
              {a.email || (a.providers || []).join(", ") || a.id.slice(0, 12)}
            </div>
          </div>
          <span class="shrink-0 text-xs text-muted-foreground">{fmtUnix(a.created_unix)}</span>
        </li>
      {/each}
    {/if}
  </ul>
{:else if type === "recent_leads"}
  <ul class="divide-y divide-border/60">
    {#if m.recent_leads.length === 0}
      <li class="py-3 text-sm text-muted-foreground">No leads.</li>
    {:else}
      {#each m.recent_leads as l (l.id)}
        <li class="flex items-center justify-between gap-2 py-2 text-sm">
          <div class="min-w-0">
            <div class="truncate font-medium">
              {l.company || l.contact_name || l.id.slice(0, 8)}
            </div>
            <div class="text-xs capitalize text-muted-foreground">{l.status || "—"}</div>
          </div>
          <span class="shrink-0 text-xs text-muted-foreground">{fmtUnix(l.created_unix)}</span>
        </li>
      {/each}
    {/if}
  </ul>
{/if}

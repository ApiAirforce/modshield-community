<script lang="ts">
  import { Ban, Building2, Crown, Mail, MessageSquare, Server, Shield, Users } from "@lucide/svelte";

  import { KpiTile } from "@/components/charts";
  import { fmtMoney, fmtPct, type Metrics } from "@/views/admin/adminMetrics";

  let { m }: { m: Metrics } = $props();

  const openLeads = $derived(m.kpis.open_leads ?? m.leads.open ?? 0);
</script>

<div class="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-8">
  <KpiTile
    label="Accounts"
    value={m.kpis.accounts}
    hint={`+${m.accounts.new_7d} / 7d`}
    icon={Users}
    spark={m.accounts.cumulative}
    color="var(--accent)"
    detail={[
      { label: "New (7d)", value: `+${m.accounts.new_7d}` },
      { label: "New (30d)", value: `+${m.accounts.new_30d}` },
      { label: "WoW", value: fmtPct(m.accounts.growth_7d_pct) },
    ]}
  />
  <KpiTile
    label="Operators"
    value={m.kpis.operators}
    icon={Shield}
    color="#9b59b6"
    detail={[{ label: "Configured owners", value: String(m.kpis.operators) }]}
  />
  <KpiTile
    label="Disabled"
    value={m.kpis.disabled_accounts}
    icon={Ban}
    color="#e2555a"
    detail={[
      {
        label: "Share",
        value:
          m.kpis.accounts > 0
            ? `${((m.kpis.disabled_accounts / m.kpis.accounts) * 100).toFixed(0)}%`
            : "—",
      },
    ]}
  />
  <KpiTile
    label="Teams"
    value={m.kpis.teams}
    hint={`+${m.teams.new_7d} / 7d`}
    icon={Building2}
    spark={m.teams.cumulative}
    color="#3ba55d"
    detail={[
      { label: "New (7d)", value: `+${m.teams.new_7d}` },
      { label: "New (30d)", value: `+${m.teams.new_30d}` },
    ]}
  />
  <KpiTile
    label="Servers"
    value={m.kpis.servers}
    hint={`+${m.servers.new_7d} / 7d`}
    icon={Server}
    spark={m.servers.cumulative}
    color="#f0b232"
    detail={[
      { label: "New (7d)", value: `+${m.servers.new_7d}` },
      { label: "WoW", value: fmtPct(m.servers.growth_7d_pct) },
    ]}
  />
  <KpiTile
    label="Messages"
    value={m.kpis.messages_total ?? m.activity?.messages_total ?? 0}
    hint={`${m.days}d window`}
    icon={MessageSquare}
    spark={m.activity?.messages_daily}
    color="#1abc9c"
    detail={[
      {
        label: "Guilds scanned",
        value: `${m.activity?.guilds_scanned ?? 0}/${m.activity?.guilds_total ?? 0}`,
      },
      {
        label: "Voice",
        value: m.activity ? `${(m.activity.voice_seconds_total / 3600).toFixed(1)}h` : "—",
      },
    ]}
  />
  <KpiTile
    label="Premium"
    value={m.kpis.premium_active ?? m.premium?.active ?? 0}
    icon={Crown}
    color="#f1c40f"
    detail={[
      { label: "Est. MRR", value: fmtMoney(m.premium?.mrr_cents ?? 0) },
      { label: "Past due", value: String(m.premium?.past_due ?? 0) },
    ]}
  />
  <KpiTile
    label="Leads"
    value={m.kpis.leads}
    hint={`${openLeads} open`}
    icon={Mail}
    spark={m.leads.cumulative}
    color="#e67e22"
    detail={[
      { label: "Open", value: String(openLeads) },
      { label: "New (7d)", value: `+${m.leads.new_7d}` },
      { label: "WoW", value: fmtPct(m.leads.growth_7d_pct) },
    ]}
  />
</div>

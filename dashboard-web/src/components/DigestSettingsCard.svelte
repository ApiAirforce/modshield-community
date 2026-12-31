<script lang="ts" module>
  const WEEKDAYS = [
    { v: 1, l: "Monday" },
    { v: 2, l: "Tuesday" },
    { v: 3, l: "Wednesday" },
    { v: 4, l: "Thursday" },
    { v: 5, l: "Friday" },
    { v: 6, l: "Saturday" },
    { v: 7, l: "Sunday" },
  ];

  type DigestPrefs = {
    enabled?: boolean;
    weekday_utc?: number;
    hour_utc?: number;
    last_sent_unix?: number;
    email_enabled?: boolean;
    has_email?: boolean;
    discord_webhook_url?: string;
  };
</script>

<script lang="ts">
  import { onMount } from "svelte";

  import {
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
    Input,
    Label,
  } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { toast } from "@/lib/toast.svelte";

  let enabled = $state(false);
  let weekday = $state(1);
  let hour = $state(9);
  let lastSent = $state(0);
  let emailOn = $state(false);
  let hasEmail = $state(false);
  let webhook = $state("");
  let preview = $state<string | null>(null);
  let busy = $state(false);

  let seq = 0;
  let alive = true;

  async function load() {
    const my = ++seq;
    const r = await api<DigestPrefs>("/api/me/digest");
    if (!alive || my !== seq || !r.ok) return;
    enabled = !!r.body.enabled;
    weekday = Number(r.body.weekday_utc) || 1;
    const h = Number(r.body.hour_utc);
    hour = Number.isFinite(h) ? h : 9;
    lastSent = Number(r.body.last_sent_unix) || 0;
    emailOn = !!r.body.email_enabled;
    hasEmail = !!r.body.has_email;
    webhook = r.body.discord_webhook_url || "";
  }

  onMount(() => {
    void load();
    return () => {
      alive = false;
    };
  });

  async function save() {
    busy = true;
    const r = await api(
      "/api/me/digest",
      jsonMethod("PUT", {
        enabled,
        weekday_utc: weekday,
        hour_utc: hour,
        discord_webhook_url: webhook.trim(),
      }),
    );
    busy = false;
    if (!r.ok) {
      toast(r.body.error || "save failed", "err");
      return;
    }
    toast("Digest preferences saved", "ok");
    await load();
  }

  async function loadPreview() {
    busy = true;
    const r = await api<{ text?: string }>("/api/me/digest/preview");
    busy = false;
    if (!r.ok) {
      toast(r.body.error || "preview failed", "err");
      return;
    }
    preview = r.body.text || "";
  }

  async function sendNow() {
    if (
      !confirm(
        "Send a digest now? You’ll get an Alerts inbox item" +
          (emailOn && hasEmail ? " and an email if configured." : "."),
      )
    )
      return;
    busy = true;
    const r = await api("/api/me/digest/send", { method: "POST" });
    busy = false;
    if (!r.ok) {
      toast(r.body.error || "send failed", "err");
      return;
    }
    toast(
      r.body.emailed
        ? "Digest sent (alert + email attempt)"
        : "Digest posted to Alerts (email off or no address)",
      "ok",
    );
    await load();
  }
</script>

<Card>
  <CardHeader>
    <CardTitle>Weekly digest</CardTitle>
    <CardDescription>
      Summary of cases, messages and member flow across your team servers.
      Delivered as an Alerts item{emailOn
        ? " and email when you have an address on file"
        : ""}.
    </CardDescription>
  </CardHeader>
  <CardContent class="space-y-3">
    <label class="flex items-center gap-2 text-sm">
      <input
        type="checkbox"
        class="h-4 w-4 rounded border-border"
        bind:checked={enabled}
      />
      Enable automatic weekly digests
    </label>
    <div class="flex flex-wrap gap-3">
      <div class="space-y-1">
        <Label for="wd">Day (UTC)</Label>
        <select
          id="wd"
          class="flex h-9 rounded-md border border-input bg-background px-2 text-sm"
          value={weekday}
          onchange={(e) => (weekday = Number(e.currentTarget.value))}
        >
          {#each WEEKDAYS as d (d.v)}
            <option value={d.v}>{d.l}</option>
          {/each}
        </select>
      </div>
      <div class="space-y-1">
        <Label for="hr">Hour (UTC)</Label>
        <Input
          id="hr"
          type="number"
          min={0}
          max={23}
          class="w-20"
          value={String(hour)}
          oninput={(e: Event & { currentTarget: HTMLInputElement }) =>
            (hour = Number(e.currentTarget.value))}
        />
      </div>
    </div>
    {#if lastSent > 0}
      <p class="text-xs text-muted-foreground">
        Last sent: {new Date(lastSent * 1000).toLocaleString()}
      </p>
    {:else}
      <p class="text-xs text-muted-foreground">Never sent yet.</p>
    {/if}
    <div class="space-y-1">
      <Label for="wh">Discord webhook (optional)</Label>
      <Input
        id="wh"
        type="url"
        bind:value={webhook}
        placeholder="https://discord.com/api/webhooks/…"
        class="max-w-xl"
      />
      <p class="text-[11px] text-muted-foreground">
        Only discord.com webhook URLs are accepted. Digests post as a code block
        message.
      </p>
    </div>
    {#if !emailOn}
      <p class="text-xs text-amber-400">
        SMTP is off on this instance — digests still appear under Alerts.
      </p>
    {:else if !hasEmail}
      <p class="text-xs text-amber-400">
        Add an email above to also receive digests by mail.
      </p>
    {/if}
    <div class="flex flex-wrap gap-2">
      <Button type="button" size="sm" onclick={() => void save()} disabled={busy}>
        Save
      </Button>
      <Button
        type="button"
        size="sm"
        variant="outline"
        onclick={() => void loadPreview()}
        disabled={busy}
      >
        Preview
      </Button>
      <Button
        type="button"
        size="sm"
        variant="secondary"
        onclick={() => void sendNow()}
        disabled={busy}
      >
        Send now
      </Button>
    </div>
    {#if preview}
      <pre
        class="max-h-64 overflow-auto rounded-lg border border-border bg-secondary/40 p-3 text-xs whitespace-pre-wrap">{preview}</pre>
    {/if}
  </CardContent>
</Card>

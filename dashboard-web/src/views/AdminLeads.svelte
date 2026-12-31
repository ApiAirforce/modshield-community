<script lang="ts">
  import {
    Badge,
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
    Input,
  } from "@/components/ui";
  import { api, jsonMethod } from "@/lib/api";
  import { toast } from "@/lib/toast.svelte";

  type Lead = {
    id: string;
    company?: string;
    contact_name?: string;
    email?: string;
    status?: string;
    use_case?: string;
    expected_volume?: string;
    created_unix?: number;
    unread_inbound?: boolean;
    phone?: string;
  };

  type LeadMessage = {
    direction?: string;
    channel?: string;
    body?: string;
    subject?: string;
    created_unix?: number;
  };

  const STATUSES = ["new", "contacted", "qualified", "closed", "spam", "archived"];
  const CHIPS = ["", ...STATUSES];
  const ALL_COUNT_KEYS = ["new", "contacted", "qualified", "closed", "spam"];

  let status = $state("");
  let q = $state("");
  let leads = $state<Lead[]>([]);
  let counts = $state<Record<string, number>>({});
  let openId = $state<string | null>(null);
  let detail = $state<Record<string, unknown> | null>(null);
  let posting = $state(false);

  let listSeq = 0;
  let detailSeq = 0;

  async function load(st: string, query: string) {
    const seq = ++listSeq;
    const qs = new URLSearchParams();
    if (st) qs.set("status", st);
    if (query) qs.set("q", query);
    qs.set("limit", "200");
    const r = await api<{ leads?: Lead[]; counts?: Record<string, number> }>(
      `/api/admin/leads?${qs}`,
    );
    if (seq !== listSeq) return;
    if (r.ok) {
      leads = r.body.leads || [];
      counts = r.body.counts || {};
    }
  }

  async function loadDetail(id: string, onError: "close" | "ignore") {
    const seq = ++detailSeq;
    const r = await api<Record<string, unknown>>(`/api/admin/leads/${encodeURIComponent(id)}`);
    if (seq !== detailSeq || openId !== id) return;
    if (r.ok) detail = r.body;
    else if (onError === "close") {
      toast(r.body.error || "failed", "err");
      openId = null;
    }
  }

  // Reload list whenever filters change while the list is visible.
  $effect(() => {
    const st = status;
    const query = q;
    if (openId) return;
    void load(st, query);
  });

  // Load the detail when a lead is opened.
  $effect(() => {
    const id = openId;
    if (!id) {
      detailSeq++;
      detail = null;
      return;
    }
    void loadDetail(id, "close");
  });

  const lead = $derived(((detail?.lead as Lead | undefined) || {}) as Lead & Record<string, unknown>);
  const messages = $derived((detail?.messages || []) as LeadMessage[]);

  function chipCount(st: string): number {
    return st ? counts[st] || 0 : ALL_COUNT_KEYS.reduce((a, k) => a + (counts[k] || 0), 0);
  }

  function fmtDate(u?: number): string {
    return u ? new Date(u * 1000).toLocaleString() : "";
  }

  async function setLeadStatus(id: string, st: string) {
    const r = await api(`/api/admin/leads/${encodeURIComponent(id)}`, jsonMethod("PATCH", { status: st }));
    if (r.ok) {
      toast(`Status → ${st}`, "ok");
      if (openId === id && detail) {
        detail = { ...detail, lead: { ...lead, status: st } };
      }
    } else toast(r.body.error || "failed", "err");
  }

  async function onPost(e: SubmitEvent) {
    e.preventDefault();
    const id = openId;
    if (!id || posting) return;
    const form = e.currentTarget as HTMLFormElement;
    const fd = new FormData(form);
    const body = String(fd.get("body") || "").trim();
    const channel = String(fd.get("channel") || "note");
    if (!body) return;
    posting = true;
    const r = await api(
      `/api/admin/leads/${encodeURIComponent(id)}/messages`,
      jsonMethod("POST", { body, channel }),
    );
    posting = false;
    if (r.ok) {
      toast("Sent", "ok");
      form.reset();
      await loadDetail(id, "ignore");
    } else toast(r.body.error || "failed", "err");
  }

  function onRowKey(e: KeyboardEvent, id: string) {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      openId = id;
    }
  }
</script>

{#if openId && detail}
  {const currentId = $derived(openId as string)}
  <div class="space-y-3">
    <Button type="button" variant="outline" size="sm" onclick={() => (openId = null)}>
      ← Back to list
    </Button>
    <Card>
      <CardHeader>
        <CardTitle>{lead.company || lead.id}</CardTitle>
        <CardDescription>
          {lead.contact_name} · {lead.email} ·
          <Badge variant="default">{lead.status || "?"}</Badge>
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-2 text-sm">
        <p>
          <span class="text-muted-foreground">Use case:</span>
          {String(lead.use_case || "—")}
        </p>
        <p>
          <span class="text-muted-foreground">Volume:</span>
          {String(lead.expected_volume || "—")}
        </p>
        <div class="flex flex-wrap gap-2 pt-2">
          {#each STATUSES as st (st)}
            <Button
              type="button"
              size="sm"
              variant={lead.status === st ? "default" : "outline"}
              aria-pressed={lead.status === st}
              onclick={() => void setLeadStatus(currentId, st)}
            >
              {st}
            </Button>
          {/each}
        </div>
      </CardContent>
    </Card>
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Thread</CardTitle>
      </CardHeader>
      <CardContent class="space-y-3">
        {#if messages.length === 0}
          <p class="text-sm text-muted-foreground">No messages yet.</p>
        {:else}
          {#each messages as m, i (i)}
            <div class="rounded-md border border-border px-3 py-2 text-sm">
              <div class="text-xs text-muted-foreground">
                {m.direction === "outbound" ? "→" : "←"}
                {m.channel} · {fmtDate(m.created_unix)}{m.subject ? ` · ${m.subject}` : ""}
              </div>
              <pre class="mt-1 whitespace-pre-wrap font-sans text-sm">{m.body || ""}</pre>
            </div>
          {/each}
        {/if}
        <form class="space-y-2 border-t border-border pt-3" onsubmit={onPost}>
          <select
            name="channel"
            aria-label="Channel"
            class="h-9 rounded-md border border-input bg-background px-2 text-sm"
          >
            <option value="note" selected>Internal note</option>
            <option value="email">Email</option>
            <option value="sms">SMS</option>
          </select>
          <textarea
            name="body"
            required
            rows={3}
            aria-label="Message"
            placeholder="Message or note…"
            class="w-full rounded-md border border-input bg-background px-3 py-2 text-sm"
          ></textarea>
          <Button type="submit" size="sm" disabled={posting}>Post</Button>
        </form>
      </CardContent>
    </Card>
  </div>
{:else}
  <Card>
    <CardHeader>
      <CardTitle>Enterprise leads</CardTitle>
      <CardDescription>
        Contact-form inquiries. Full keyboard UI remains on classic /legacy if needed.
      </CardDescription>
    </CardHeader>
    <CardContent class="space-y-3">
      <div class="flex flex-wrap gap-1.5">
        {#each CHIPS as st (st || "all")}
          <Button
            type="button"
            size="sm"
            variant={status === st ? "default" : "outline"}
            aria-pressed={status === st}
            onclick={() => (status = st)}
          >
            {st || "all"} ({chipCount(st)})
          </Button>
        {/each}
      </div>
      <div class="flex gap-2">
        <Input
          bind:value={q}
          placeholder="Search company, email…"
          aria-label="Search leads"
          class="max-w-sm"
        />
        <Button type="button" size="sm" onclick={() => void load(status, q)}>Search</Button>
      </div>
      <div class="overflow-x-auto">
        <table class="w-full text-sm">
          <thead>
            <tr class="border-b border-border text-left text-muted-foreground">
              <th class="py-2">Company</th>
              <th class="py-2">Status</th>
              <th class="py-2">Use case</th>
              <th class="py-2">Created</th>
            </tr>
          </thead>
          <tbody>
            {#if leads.length === 0}
              <tr>
                <td colspan={4} class="py-4 text-muted-foreground">No leads.</td>
              </tr>
            {:else}
              {#each leads as l (l.id)}
                <tr
                  class="cursor-pointer border-b border-border/50 hover:bg-secondary/40 focus-visible:bg-secondary/40 focus-visible:outline-none"
                  tabindex="0"
                  role="button"
                  onclick={() => (openId = l.id)}
                  onkeydown={(e) => onRowKey(e, l.id)}
                >
                  <td class="py-2">
                    <strong>{l.company}</strong>
                    {#if l.unread_inbound}
                      <Badge class="ml-1" variant="warn">unread</Badge>
                    {/if}
                    <div class="text-xs text-muted-foreground">
                      {l.contact_name} · {l.email}
                    </div>
                  </td>
                  <td class="py-2">{l.status}</td>
                  <td class="py-2">{l.use_case}</td>
                  <td class="py-2">{l.created_unix ? fmtDate(l.created_unix) : "—"}</td>
                </tr>
              {/each}
            {/if}
          </tbody>
        </table>
      </div>
    </CardContent>
  </Card>
{/if}

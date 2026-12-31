<script lang="ts">
  import { onMount } from "svelte";

  import {
    Badge,
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
    Input,
    roleBadgeVariant,
    Textarea,
  } from "@/components/ui";
  import { api, jsonMethod, jsonPost } from "@/lib/api";
  import { auth } from "@/lib/auth.svelte";
  import { navigate } from "@/lib/router.svelte";
  import { toast } from "@/lib/toast.svelte";
  import type { ApiKeyRow, TeamDetail, TeamInvite } from "@/lib/types";

  let { tid = "" }: { tid: string } = $props();

  let team = $state<TeamDetail | null>(null);
  let err = $state<string | null>(null);
  let rename = $state("");
  let description = $state("");
  let settingsBusy = $state(false);
  let invRole = $state("viewer");
  let invEmail = $state("");
  let invites = $state<TeamInvite[]>([]);
  let keys = $state<ApiKeyRow[]>([]);
  let keyLabel = $state("");
  let keyWrite = $state(false);
  let newKeySecret = $state<string | null>(null);
  let claimId = $state("");

  let seq = 0;
  let alive = true;
  const base = $derived(`/api/teams/${encodeURIComponent(tid)}`);

  async function load() {
    const my = ++seq;
    const current = () => alive && my === seq;
    const path = base;
    const r = await api<TeamDetail>(path);
    if (!current()) return;
    if (!r.ok) {
      err = r.body.error || "failed to load team";
      team = null;
      return;
    }
    team = r.body;
    rename = r.body.name;
    description = r.body.description || "";
    err = null;
    const role = r.body.role;
    if (role === "owner") {
      const inv = await api<TeamInvite[]>(`${path}/invites`);
      if (!current()) return;
      invites = inv.ok && Array.isArray(inv.body) ? inv.body : [];
    }
    if (role === "owner" || role === "admin") {
      const k = await api<ApiKeyRow[]>(`${path}/keys`);
      if (!current()) return;
      keys = k.ok && Array.isArray(k.body) ? k.body : [];
    }
  }

  onMount(() => {
    void load();
    return () => {
      alive = false;
    };
  });

  const isOwner = $derived(team?.role === "owner");
  const canEdit = $derived(isOwner || team?.role === "admin");
  const unclaimed = $derived(
    (auth.me?.unclaimed || []).filter(
      (g) => canEdit && !(team?.guilds || []).some((tg) => tg.id === g.id),
    ),
  );

  async function onSaveSettings(e?: SubmitEvent) {
    e?.preventDefault();
    settingsBusy = true;
    try {
      const r = await api(
        base,
        jsonMethod("PATCH", {
          name: rename.trim(),
          description: description.trim(),
        }),
      );
      if (r.ok) {
        toast("Team settings saved", "ok");
        await load();
        await auth.refresh();
      } else toast(r.body.error || "could not save settings", "err");
    } finally {
      settingsBusy = false;
    }
  }

  async function claim() {
    const guild = claimId || unclaimed[0]?.id;
    if (!guild) return;
    const r = await api(`${base}/guilds`, jsonPost({ guild }));
    if (r.ok) {
      toast("Claimed", "ok");
      claimId = "";
      await auth.refresh();
      await load();
    } else toast(r.body.error || "claim failed", "err");
  }

  async function unclaim(gid: string) {
    const r = await api(`${base}/guilds/${encodeURIComponent(gid)}`, {
      method: "DELETE",
    });
    if (r.ok) {
      toast("Released", "ok");
      await auth.refresh();
      await load();
    } else toast(r.body.error || "release failed", "err");
  }

  async function changeRole(aid: string, role: string) {
    const r = await api(
      `${base}/members/${encodeURIComponent(aid)}`,
      jsonMethod("PATCH", { role }),
    );
    if (!r.ok) {
      toast(r.body.error || "could not change role", "err");
      await load();
      return;
    }
    const m = team?.members.find((x) => x.account_id === aid);
    if (m) m.role = role;
  }

  async function removeMember(aid: string, self: boolean) {
    const r = await api(`${base}/members/${encodeURIComponent(aid)}`, {
      method: "DELETE",
    });
    if (!r.ok) {
      toast(r.body.error || "could not remove", "err");
      return;
    }
    if (self) {
      await auth.refresh();
      navigate("/teams");
    } else await load();
  }

  async function transfer(aid: string) {
    if (!confirm("Transfer ownership? You'll become an admin.")) return;
    const r = await api(`${base}/transfer`, jsonPost({ account_id: aid }));
    if (r.ok) {
      toast("Ownership transferred", "ok");
      await auth.refresh();
      await load();
    } else toast(r.body.error || "transfer failed", "err");
  }

  async function impersonate(aid: string, label: string) {
    if (
      !confirm(
        `View the dashboard as ${label}?\n\nYou keep their permissions until you stop.`,
      )
    )
      return;
    const r = await api<{ target_name?: string }>(
      `${base}/members/${encodeURIComponent(aid)}/impersonate`,
      { method: "POST" },
    );
    if (!r.ok) {
      toast(r.body.error || "impersonation failed", "err");
      return;
    }
    toast(`Now viewing as ${r.body.target_name || label}`, "ok");
    await auth.refresh();
    navigate("/");
  }

  async function createInvite(e: SubmitEvent) {
    e.preventDefault();
    const body: Record<string, string> = { role: invRole };
    if (invEmail.trim()) body.email = invEmail.trim();
    const r = await api(`${base}/invites`, jsonPost(body));
    if (r.ok) {
      toast("Invite created", "ok");
      invEmail = "";
      await load();
    } else toast(r.body.error || "could not create invite", "err");
  }

  async function revokeInvite(token: string) {
    const r = await api(`${base}/invites/${encodeURIComponent(token)}`, {
      method: "DELETE",
    });
    if (r.ok) await load();
    else toast(r.body.error || "revoke failed", "err");
  }

  function copyInvite(url: string) {
    void navigator.clipboard?.writeText(url);
    toast("Invite link copied", "ok");
  }

  async function createKey(e: SubmitEvent) {
    e.preventDefault();
    const r = await api<{
      id: string;
      secret?: string;
      token?: string;
      key?: string;
    }>(`${base}/keys`, jsonPost({ label: keyLabel.trim(), write: keyWrite }));
    if (!r.ok) {
      toast(r.body.error || "could not create key", "err");
      return;
    }
    const secret = r.body.secret || r.body.token || r.body.key || "";
    newKeySecret = secret || JSON.stringify(r.body);
    keyLabel = "";
    keyWrite = false;
    toast("API key created — copy it now", "ok");
    await load();
  }

  async function revokeKey(id: string) {
    if (!confirm("Revoke this key?")) return;
    const r = await api(`${base}/keys/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
    if (r.ok) {
      toast("Revoked", "ok");
      await load();
    } else toast(r.body.error || "revoke failed", "err");
  }

  async function deleteTeam() {
    if (
      !confirm(
        "Delete team? Releases claimed servers (moderation settings stay) and removes members.",
      )
    )
      return;
    const r = await api(base, { method: "DELETE" });
    if (r.ok) {
      await auth.refresh();
      navigate("/teams");
    } else toast(r.body.error || "delete failed", "err");
  }

  function inviteUrl(token: string): string {
    return `${window.location.origin}/?invite=${token}`;
  }
</script>

{#if err}
  <div class="space-y-2">
    <a href="/teams" class="text-sm text-muted-foreground hover:underline">
      ← Teams
    </a>
    <p class="text-destructive" role="alert">{err}</p>
  </div>
{:else if !team}
  <p class="text-muted-foreground">Loading…</p>
{:else}
  <div class="space-y-4">
    <p class="text-sm">
      <a href="/teams" class="text-muted-foreground hover:underline">← Teams</a>
    </p>
    <div class="space-y-1">
      <h1 class="flex flex-wrap items-center gap-2 text-xl font-semibold">
        {team.name}
        <Badge variant={roleBadgeVariant(team.role)}>{team.role}</Badge>
      </h1>
      {#if team.description?.trim()}
        <p class="max-w-2xl text-sm text-muted-foreground">
          {team.description}
        </p>
      {/if}
    </div>

    {#if isOwner}
      <Card>
        <CardHeader>
          <CardTitle>Team settings</CardTitle>
          <CardDescription>
            Rename the team or set a short description. Only the owner can
            change this.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form
            class="flex max-w-lg flex-col gap-3"
            onsubmit={(e) => void onSaveSettings(e)}
          >
            <div class="space-y-1.5">
              <label
                class="text-xs font-medium text-muted-foreground"
                for="team-rename"
              >
                Name
              </label>
              <Input
                id="team-rename"
                bind:value={rename}
                maxlength={80}
                required
              />
            </div>
            <div class="space-y-1.5">
              <label
                class="text-xs font-medium text-muted-foreground"
                for="team-description"
              >
                Description
              </label>
              <Textarea
                id="team-description"
                bind:value={description}
                maxlength={280}
                rows={3}
                placeholder="Optional — shown on the teams list"
              />
              <p class="text-[11px] text-muted-foreground">
                {description.length}/280
              </p>
            </div>
            <div>
              <Button type="submit" size="sm" disabled={settingsBusy}>
                Save settings
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    {/if}

    <Card>
      <CardHeader>
        <CardTitle>Servers</CardTitle>
      </CardHeader>
      <CardContent class="space-y-2">
        {#if team.guilds.length === 0}
          <p class="text-sm text-muted-foreground">No servers claimed yet.</p>
        {:else}
          {#each team.guilds as g (g.id)}
            <div
              class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2 text-sm"
            >
              <a
                href={`/servers/${encodeURIComponent(g.id)}`}
                class="text-primary hover:underline"
              >
                {g.name}
              </a>
              {#if canEdit}
                <Button
                  variant="outline"
                  size="sm"
                  type="button"
                  onclick={() => void unclaim(g.id)}
                >
                  Release
                </Button>
              {/if}
            </div>
          {/each}
        {/if}
        {#if canEdit && unclaimed.length > 0}
          <div class="flex flex-wrap gap-2 pt-2">
            <select
              class="h-9 rounded-md border border-input bg-background px-2 text-sm"
              aria-label="Server to claim"
              value={claimId || unclaimed[0].id}
              onchange={(e) => (claimId = e.currentTarget.value)}
            >
              {#each unclaimed as g (g.id)}
                <option value={g.id}>{g.name}</option>
              {/each}
            </select>
            <Button type="button" size="sm" onclick={() => void claim()}>
              Claim into team
            </Button>
          </div>
        {:else if canEdit}
          <p class="text-sm text-muted-foreground">
            No unclaimed servers you administer.
          </p>
        {/if}
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Members</CardTitle>
      </CardHeader>
      <CardContent class="overflow-x-auto">
        <table class="w-full text-sm">
          <thead>
            <tr class="border-b border-border text-left text-muted-foreground">
              <th class="py-2 pr-2">Member</th>
              <th class="py-2 pr-2">Role</th>
              <th class="py-2"><span class="sr-only">Actions</span></th>
            </tr>
          </thead>
          <tbody>
            {#each team.members as m (m.account_id)}
              <tr class="border-b border-border/60">
                <td class="py-2 pr-2">
                  {m.display_name || m.account_id}
                  {#if m.is_you}
                    <Badge class="ml-1" variant="default">you</Badge>
                  {/if}
                </td>
                <td class="py-2 pr-2">
                  {#if m.role === "owner"}
                    <Badge variant="owner">owner</Badge>
                  {:else if isOwner}
                    <select
                      class="h-8 rounded-md border border-input bg-background px-2 text-sm"
                      aria-label={`Role for ${m.display_name || m.account_id}`}
                      value={m.role}
                      onchange={(e) =>
                        void changeRole(m.account_id, e.currentTarget.value)}
                    >
                      <option value="admin">admin</option>
                      <option value="moderator">moderator</option>
                      <option value="viewer">viewer</option>
                    </select>
                  {:else}
                    <Badge variant={roleBadgeVariant(m.role)}>{m.role}</Badge>
                  {/if}
                </td>
                <td class="py-2 text-right">
                  {#if isOwner && m.role !== "owner"}
                    <span class="inline-flex flex-wrap justify-end gap-1">
                      {#if !m.is_you && !auth.me?.impersonation}
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onclick={() =>
                            void impersonate(
                              m.account_id,
                              m.display_name || m.account_id,
                            )}
                        >
                          View as
                        </Button>
                      {/if}
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onclick={() => void transfer(m.account_id)}
                      >
                        Make owner
                      </Button>
                      <Button
                        variant="outline"
                        size="sm"
                        type="button"
                        onclick={() => void removeMember(m.account_id, false)}
                      >
                        Remove
                      </Button>
                    </span>
                  {:else if m.is_you && m.role !== "owner"}
                    <Button
                      variant="outline"
                      size="sm"
                      type="button"
                      onclick={() => void removeMember(m.account_id, true)}
                    >
                      Leave
                    </Button>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </CardContent>
    </Card>

    {#if isOwner}
      <Card>
        <CardHeader>
          <CardTitle>Invites</CardTitle>
          <CardDescription>Single-use links. Optional email pin.</CardDescription>
        </CardHeader>
        <CardContent class="space-y-3">
          <form
            class="flex flex-wrap gap-2"
            onsubmit={(e) => void createInvite(e)}
          >
            <select
              class="h-9 rounded-md border border-input bg-background px-2 text-sm"
              aria-label="Invite role"
              bind:value={invRole}
            >
              <option value="viewer">Viewer (read-only)</option>
              <option value="moderator">Moderator (strikes/jails)</option>
              <option value="admin">Admin (can edit settings)</option>
            </select>
            <Input
              class="max-w-xs"
              type="email"
              placeholder="Pin to email (optional)"
              aria-label="Pin to email (optional)"
              bind:value={invEmail}
            />
            <Button type="submit" size="sm">Create invite</Button>
          </form>
          {#if invites.length === 0}
            <p class="text-sm text-muted-foreground">No pending invites.</p>
          {:else}
            {#each invites as i (i.token)}
              {const url = $derived(inviteUrl(i.token))}
              <div
                class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2 text-sm"
              >
                <span>
                  <Badge variant={roleBadgeVariant(i.role)}>{i.role}</Badge>{i.email
                    ? ` · ${i.email}`
                    : ""}
                  <code class="break-all text-xs">{url}</code>
                </span>
                <span class="flex gap-1">
                  <Button
                    variant="outline"
                    size="sm"
                    type="button"
                    onclick={() => copyInvite(url)}
                  >
                    Copy
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    type="button"
                    onclick={() => void revokeInvite(i.token)}
                  >
                    Revoke
                  </Button>
                </span>
              </div>
            {/each}
          {/if}
        </CardContent>
      </Card>
    {/if}

    {#if canEdit}
      <Card>
        <CardHeader>
          <CardTitle>API keys</CardTitle>
          <CardDescription>
            Scoped to this team's claimed servers. Secret shown once.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-3">
          <form
            class="flex flex-wrap items-center gap-2"
            onsubmit={(e) => void createKey(e)}
          >
            <Input
              class="max-w-xs"
              placeholder="Label (e.g. CI)"
              aria-label="Key label"
              maxlength={80}
              bind:value={keyLabel}
            />
            <label class="flex items-center gap-1.5 text-sm text-muted-foreground">
              <input type="checkbox" bind:checked={keyWrite} />
              allow writes
            </label>
            <Button type="submit" size="sm">Create key</Button>
          </form>
          {#if newKeySecret}
            <div class="rounded-md border border-primary bg-primary/10 p-3 text-sm">
              <p class="mb-1 font-medium">Copy this secret now</p>
              <code class="break-all text-xs">{newKeySecret}</code>
            </div>
          {/if}
          {#each keys as k (k.id)}
            <div
              class="flex items-center justify-between rounded-md border border-border px-3 py-2 text-sm"
            >
              <span>
                {k.label || k.id}
                <span class="text-muted-foreground">
                  {k.write || (k.scopes || []).includes("write")
                    ? "· write"
                    : "· read"}
                </span>
              </span>
              <Button
                variant="outline"
                size="sm"
                type="button"
                onclick={() => void revokeKey(k.id)}
              >
                Revoke
              </Button>
            </div>
          {/each}
        </CardContent>
      </Card>
    {/if}

    {#if isOwner}
      <Card class="border-destructive/40">
        <CardHeader>
          <CardTitle>Danger zone</CardTitle>
          <CardDescription>
            Releases all claimed servers; moderation settings are untouched.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Button
            variant="destructive"
            type="button"
            onclick={() => void deleteTeam()}
          >
            Delete team
          </Button>
        </CardContent>
      </Card>
    {/if}
  </div>
{/if}

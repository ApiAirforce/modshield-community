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
  import { api, jsonPost } from "@/lib/api";
  import { auth } from "@/lib/auth.svelte";
  import { navigate } from "@/lib/router.svelte";
  import { toast } from "@/lib/toast.svelte";
  import type { TeamListItem } from "@/lib/types";

  let teams = $state<TeamListItem[] | null>(null);
  let name = $state("");
  let description = $state("");
  let busy = $state(false);

  onMount(() => {
    let alive = true;
    void (async () => {
      const r = await api<TeamListItem[]>("/api/teams");
      if (!alive) return;
      teams = r.ok && Array.isArray(r.body) ? r.body : [];
    })();
    return () => {
      alive = false;
    };
  });

  async function createTeam(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    try {
      const body: { name: string; description?: string } = {
        name: name.trim(),
      };
      if (description.trim()) body.description = description.trim();
      const r = await api<{ id: string }>("/api/teams", jsonPost(body));
      if (!r.ok) {
        toast(r.body.error || "could not create team", "err");
        return;
      }
      await auth.refresh();
      toast("Team created", "ok");
      navigate(`/teams/${encodeURIComponent(r.body.id)}`);
    } finally {
      busy = false;
    }
  }
</script>

<div class="space-y-5">
  <div class="space-y-1">
    <h1 class="text-xl font-semibold">Teams</h1>
    <p class="text-sm text-muted-foreground">
      Open a team to manage servers, members, invites, rename, or delete. Only
      the owner can change settings or delete the team.
    </p>
  </div>

  <div class="space-y-2">
    {#if teams === null}
      <p class="text-sm text-muted-foreground">Loading…</p>
    {:else if teams.length === 0}
      <p class="text-sm text-muted-foreground">
        You're not in any team yet. Create one below or accept an invite.
      </p>
    {:else}
      {#each teams as t (t.id)}
        <a
          href={`/teams/${encodeURIComponent(t.id)}`}
          class="group flex items-center justify-between gap-4 rounded-lg border border-border bg-card px-4 py-3.5 no-underline text-foreground transition-colors hover:border-primary"
        >
          <div class="min-w-0 space-y-1">
            <div class="flex flex-wrap items-center gap-2 font-semibold">
              <span class="truncate">{t.name}</span>
              <Badge variant={roleBadgeVariant(t.role)}>{t.role}</Badge>
            </div>
            {#if t.description?.trim()}
              <p class="line-clamp-2 text-sm text-muted-foreground">
                {t.description}
              </p>
            {/if}
            <div class="text-sm text-muted-foreground">
              {t.server_count} server{t.server_count === 1 ? "" : "s"} ·
              {t.member_count} member{t.member_count === 1 ? "" : "s"}
              {#if t.role === "owner"}
                <span class="text-muted-foreground/80">
                  · settings &amp; delete inside
                </span>
              {/if}
            </div>
          </div>
          <span
            class="shrink-0 text-sm font-medium text-primary opacity-80 group-hover:opacity-100"
          >
            Open →
          </span>
        </a>
      {/each}
    {/if}
  </div>

  <Card>
    <CardHeader>
      <CardTitle>Create a team</CardTitle>
      <CardDescription>
        A team groups servers under one roof and lets you invite others with a
        role (admin, moderator, or viewer).
      </CardDescription>
    </CardHeader>
    <CardContent>
      <form
        class="flex max-w-lg flex-col gap-3"
        onsubmit={(e) => void createTeam(e)}
      >
        <div class="space-y-1.5">
          <label class="text-xs font-medium text-muted-foreground" for="team-name">
            Name
          </label>
          <Input
            id="team-name"
            placeholder="Team name"
            maxlength={80}
            required
            bind:value={name}
          />
        </div>
        <div class="space-y-1.5">
          <label class="text-xs font-medium text-muted-foreground" for="team-desc">
            Description <span class="font-normal">(optional)</span>
          </label>
          <Textarea
            id="team-desc"
            placeholder="What this team is for…"
            maxlength={280}
            rows={2}
            bind:value={description}
          />
          <p class="text-[11px] text-muted-foreground">
            {description.length}/280
          </p>
        </div>
        <div>
          <Button type="submit" disabled={busy}>Create</Button>
        </div>
      </form>
    </CardContent>
  </Card>
</div>

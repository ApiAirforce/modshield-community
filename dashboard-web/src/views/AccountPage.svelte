<script lang="ts" module>
  const typeLabel: Record<string, string> = {
    owner: "Team owner",
    admin: "Team admin",
    member: "Team member",
    user: "User",
  };
</script>

<script lang="ts">
  import DigestSettingsCard from "@/components/DigestSettingsCard.svelte";
  import OAuthButtons from "@/components/OAuthButtons.svelte";
  import TelegramLogin from "@/components/TelegramLogin.svelte";
  import ThemeSettingsCard from "@/components/ThemeSettingsCard.svelte";
  import {
    Badge,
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
  import { auth } from "@/lib/auth.svelte";
  import { toast } from "@/lib/toast.svelte";
  import type { BillingStatus } from "@/lib/types";

  let name = $state(auth.me?.user.name || "");
  let email = $state(auth.me?.user.email || "");
  let curPw = $state("");
  let newPw = $state("");

  const u = $derived(auth.me?.user);
  const billing: BillingStatus = $derived(auth.me?.billing || {});
  const linked = $derived(new Set((u?.providers || []).map((p) => p.provider)));

  async function saveName(e: SubmitEvent) {
    e.preventDefault();
    const r = await api(
      "/api/me/name",
      jsonMethod("PUT", { display_name: name.trim() }),
    );
    if (r.ok) {
      toast("Name saved", "ok");
      await auth.refresh();
    } else toast(r.body.error || "could not save", "err");
  }

  async function saveEmail(e: SubmitEvent) {
    e.preventDefault();
    const r = await api(
      "/api/me/email",
      jsonMethod("PUT", { email: email.trim() }),
    );
    if (!r.ok) {
      toast(r.body.error || "failed", "err");
      return;
    }
    toast(
      r.body.verification_sent ? "Saved — check inbox to verify" : "Email saved",
      "ok",
    );
    await auth.refresh();
  }

  async function savePassword(e: SubmitEvent) {
    e.preventDefault();
    const body: Record<string, string> = { new_password: newPw };
    if (u?.has_password) body.current_password = curPw;
    const r = await api("/api/me/password", jsonMethod("PUT", body));
    if (!r.ok) {
      toast(r.body.error || "failed", "err");
      return;
    }
    toast("Password saved", "ok");
    curPw = "";
    newPw = "";
    await auth.refresh();
  }

  async function unlink(provider: string, uid: string) {
    const r = await api(
      `/api/me/identities/${encodeURIComponent(provider)}/${encodeURIComponent(uid)}`,
      { method: "DELETE" },
    );
    if (r.ok) {
      toast("Unlinked", "ok");
      await auth.refresh();
    } else toast(r.body.error || "could not unlink", "err");
  }

  async function startCheckout(plan: string) {
    const r = await api<{ url?: string }>(
      "/api/billing/checkout",
      jsonMethod("POST", { plan }),
    );
    if (r.ok && r.body.url) {
      window.location.href = r.body.url;
      return;
    }
    toast(r.body.error || "checkout failed", "err");
  }

  async function cancelBilling() {
    if (
      !confirm(
        "Stop renewals? You keep Premium until the end of the paid period.",
      )
    )
      return;
    const r = await api("/api/billing/cancel", { method: "POST" });
    if (r.ok) {
      toast("Renewal canceled", "ok");
      await auth.refresh();
    } else toast(r.body.error || "cancel failed", "err");
  }
</script>

{#if auth.me && u}
  <div class="space-y-4">
    <h1 class="text-xl font-semibold">Account</h1>

    <ThemeSettingsCard />
    <DigestSettingsCard />

    <Card>
      <CardHeader>
        <CardTitle>Profile</CardTitle>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex items-center gap-2 text-sm">
          <Label class="w-28">Type</Label>
          <Badge variant={u.account_type === "owner" ? "owner" : "default"}>
            {typeLabel[u.account_type] || "User"}
          </Badge>
          {#if billing.premium}
            <Badge variant="premium">Premium</Badge>
          {/if}
        </div>
        <form
          class="flex flex-wrap items-end gap-2"
          onsubmit={(e) => void saveName(e)}
        >
          <div class="space-y-1">
            <Label for="dn">Display name</Label>
            <Input id="dn" bind:value={name} maxlength={60} class="w-64" />
          </div>
          <Button type="submit" size="sm">Save</Button>
        </form>
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Billing</CardTitle>
        <CardDescription>
          Premium unlocks higher AI limits and community caps.
        </CardDescription>
      </CardHeader>
      <CardContent class="flex flex-wrap items-center gap-2">
        <span class="text-sm">
          Plan: <strong>{billing.plan || "free"}</strong>{billing.premium
            ? " · active"
            : ""}{billing.cancel_at_period_end ? " · cancels at period end" : ""}
        </span>
        {#if auth.me.billing_enabled}
          {#if !billing.premium || billing.cancel_at_period_end}
            <Button
              size="sm"
              type="button"
              onclick={() => void startCheckout("premium_monthly")}
            >
              Premium monthly
            </Button>
            <Button
              size="sm"
              variant="secondary"
              type="button"
              onclick={() => void startCheckout("premium_yearly")}
            >
              Premium yearly
            </Button>
          {/if}
          {#if billing.premium && !billing.cancel_at_period_end}
            <Button
              size="sm"
              variant="outline"
              type="button"
              onclick={() => void cancelBilling()}
            >
              Cancel renewal
            </Button>
          {/if}
        {:else}
          <span class="text-sm text-muted-foreground">
            Checkout not configured (operator: DELOPAY_API_KEY).
          </span>
        {/if}
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Email</CardTitle>
        <CardDescription>
          Used for password login{u.email_verified
            ? " · verified"
            : u.email
              ? " · unverified"
              : ""}.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form class="flex flex-wrap gap-2" onsubmit={(e) => void saveEmail(e)}>
          <Input
            type="email"
            class="max-w-xs"
            bind:value={email}
            placeholder="you@example.com"
            aria-label="Email"
          />
          <Button type="submit" size="sm">
            {u.email ? "Change email" : "Add email"}
          </Button>
        </form>
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Password</CardTitle>
        <CardDescription>
          {u.has_password
            ? "Change your password."
            : "Set a password so you can log in with email."}
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form
          class="flex flex-wrap gap-2"
          onsubmit={(e) => void savePassword(e)}
        >
          {#if u.has_password}
            <Input
              type="password"
              placeholder="Current password"
              bind:value={curPw}
              autocomplete="current-password"
              aria-label="Current password"
            />
          {/if}
          <Input
            type="password"
            placeholder="New password (min 8)"
            minlength={8}
            required
            bind:value={newPw}
            autocomplete="new-password"
            aria-label="New password"
          />
          <Button type="submit" size="sm">
            {u.has_password ? "Change password" : "Set password"}
          </Button>
        </form>
      </CardContent>
    </Card>

    <Card>
      <CardHeader>
        <CardTitle>Login providers</CardTitle>
        <CardDescription>
          Any linked provider can log into this account. You can't unlink your
          only login method.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-3">
        {#if u.providers.length === 0}
          <p class="text-sm text-muted-foreground">No providers linked.</p>
        {:else}
          {#each u.providers as p (`${p.provider}/${p.user_id}`)}
            <div
              class="flex items-center justify-between rounded-md border border-border px-3 py-2 text-sm"
            >
              <span>
                {p.provider}{p.username ? ` · ${p.username}` : ""}
              </span>
              <Button
                variant="outline"
                size="sm"
                type="button"
                onclick={() => void unlink(p.provider, p.user_id)}
              >
                Unlink
              </Button>
            </div>
          {/each}
        {/if}
        <div class="pt-2">
          <OAuthButtons pub={auth.pub} mode="link" />
          {#if auth.pub.telegram_bot_username && !linked.has("telegram")}
            <div class="mt-2">
              <TelegramLogin
                botUsername={auth.pub.telegram_bot_username}
                authUrl="/api/tg-link"
              />
            </div>
          {/if}
        </div>
      </CardContent>
    </Card>
  </div>
{/if}

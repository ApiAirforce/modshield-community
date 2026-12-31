<script lang="ts">
  import OAuthButtons from "@/components/OAuthButtons.svelte";
  import TelegramLogin from "@/components/TelegramLogin.svelte";
  import {
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
    Input,
  } from "@/components/ui";
  import { api, jsonPost } from "@/lib/api";
  import { auth } from "@/lib/auth.svelte";
  import { toast } from "@/lib/toast.svelte";

  type Mode = "login" | "register" | "forgot";

  let mode = $state<Mode>("login");
  let email = $state("");
  let password = $state("");
  let name = $state("");
  let error = $state<string | null>(null);
  let busy = $state(false);

  const hasTg = $derived(!!auth.pub.telegram_bot_username);
  const hasSocial = $derived(
    !!(
      auth.pub.discord ||
      auth.pub.google ||
      auth.pub.github ||
      auth.pub.apple ||
      hasTg
    ),
  );

  function switchMode(next: Mode) {
    mode = next;
    error = null;
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    error = null;
    busy = true;
    try {
      if (mode === "forgot") {
        const r = await api("/api/auth/forgot", jsonPost({ email }));
        if (!r.ok) {
          error = r.body.error || "Request failed";
          return;
        }
        toast("If that email exists, a reset link was sent.", "ok");
        mode = "login";
        return;
      }
      if (mode === "login") {
        const r = await api("/api/auth/login", jsonPost({ email, password }));
        if (!r.ok) {
          error = r.body.error || "Login failed";
          return;
        }
      } else {
        const body: Record<string, string> = { email, password };
        if (name.trim()) body.display_name = name.trim();
        const r = await api("/api/auth/register", jsonPost(body));
        if (!r.ok) {
          error = r.body.error || "Registration failed";
          return;
        }
      }
      await auth.refresh();
    } finally {
      busy = false;
    }
  }
</script>

<div class="flex min-h-screen items-center justify-center px-4 py-16">
  <Card class="w-full max-w-md">
    <CardHeader class="text-center">
      <CardTitle class="text-2xl tracking-tight">🛡️ ModShield Dashboard</CardTitle>
      <CardDescription>
        {mode === "register"
          ? "Create an account to manage your servers and groups."
          : mode === "forgot"
            ? "We’ll email a reset link if the address is registered."
            : "Log in to configure the servers and groups you manage."}
      </CardDescription>
    </CardHeader>
    <CardContent class="flex flex-col gap-4">
      {#if mode !== "forgot" && hasSocial}
        <OAuthButtons pub={auth.pub} mode="login" />
        {#if hasTg}
          <TelegramLogin
            botUsername={auth.pub.telegram_bot_username ?? ""}
            authUrl="/api/tg-callback"
          />
        {/if}
        {#if auth.pub.email}
          <div
            class="flex items-center gap-3 text-xs font-semibold uppercase tracking-wider text-muted-foreground"
          >
            <span class="h-px flex-1 bg-border"></span>
            <span>or use email</span>
            <span class="h-px flex-1 bg-border"></span>
          </div>
        {/if}
      {/if}

      {#if auth.pub.email || mode === "forgot"}
        <form class="flex flex-col gap-2.5" onsubmit={(e) => void submit(e)}>
          {#if mode === "register"}
            <Input
              placeholder="Display name (optional)"
              bind:value={name}
              autocomplete="name"
              aria-label="Display name (optional)"
            />
          {/if}
          <Input
            type="email"
            placeholder="Email"
            bind:value={email}
            required
            autocomplete="email"
            aria-label="Email"
          />
          {#if mode !== "forgot"}
            <Input
              type="password"
              placeholder="Password"
              bind:value={password}
              required
              minlength={8}
              autocomplete={mode === "login" ? "current-password" : "new-password"}
              aria-label="Password"
            />
          {/if}
          {#if error}
            <p class="text-sm text-destructive" role="alert">{error}</p>
          {/if}
          <Button type="submit" disabled={busy}>
            {busy
              ? "…"
              : mode === "login"
                ? "Log in with email"
                : mode === "register"
                  ? "Create account"
                  : "Send reset link"}
          </Button>
        </form>
      {/if}

      <div class="space-y-1 text-center text-sm text-muted-foreground">
        {#if mode === "login"}
          {#if auth.pub.email}
            <p>
              <button
                type="button"
                class="text-primary hover:underline"
                onclick={() => switchMode("forgot")}
              >
                Forgot password?
              </button>
            </p>
          {/if}
          <p>
            Need an account?
            <button
              type="button"
              class="text-primary hover:underline"
              onclick={() => switchMode("register")}
            >
              Register
            </button>
          </p>
        {:else}
          <p>
            <button
              type="button"
              class="text-primary hover:underline"
              onclick={() => switchMode("login")}
            >
              Back to log in
            </button>
          </p>
        {/if}
      </div>
    </CardContent>
  </Card>
</div>

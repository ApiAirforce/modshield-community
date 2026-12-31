import { useCallback, useEffect, useState, type FormEvent } from "react";

import { OAuthButtons } from "@/components/OAuthButtons";
import { TelegramLogin } from "@/components/TelegramLogin";
import { ThemeSettingsCard } from "@/components/ThemePicker";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { api, jsonMethod } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";

export function AccountPage() {
  const { me, pub, refresh } = useAuth();
  const { toast } = useToast();
  const [name, setName] = useState(me?.user.name || "");
  const [email, setEmail] = useState(me?.user.email || "");
  const [curPw, setCurPw] = useState("");
  const [newPw, setNewPw] = useState("");

  if (!me) return null;
  const u = me.user;
  const billing = me.billing || {};
  const linked = new Set(u.providers.map((p) => p.provider));

  async function saveName(e: FormEvent) {
    e.preventDefault();
    const r = await api(
      "/api/me/name",
      jsonMethod("PUT", { display_name: name.trim() }),
    );
    if (r.ok) {
      toast("Name saved", "ok");
      await refresh();
    } else toast(r.body.error || "could not save", "err");
  }

  async function saveEmail(e: FormEvent) {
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
      r.body.verification_sent
        ? "Saved — check inbox to verify"
        : "Email saved",
      "ok",
    );
    await refresh();
  }

  async function savePassword(e: FormEvent) {
    e.preventDefault();
    const body: Record<string, string> = { new_password: newPw };
    if (u.has_password) body.current_password = curPw;
    const r = await api("/api/me/password", jsonMethod("PUT", body));
    if (!r.ok) {
      toast(r.body.error || "failed", "err");
      return;
    }
    toast("Password saved", "ok");
    setCurPw("");
    setNewPw("");
    await refresh();
  }

  async function unlink(provider: string, uid: string) {
    const r = await api(
      `/api/me/identities/${encodeURIComponent(provider)}/${encodeURIComponent(uid)}`,
      { method: "DELETE" },
    );
    if (r.ok) {
      toast("Unlinked", "ok");
      await refresh();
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
      await refresh();
    } else toast(r.body.error || "cancel failed", "err");
  }

  const typeLabel: Record<string, string> = {
    owner: "Team owner",
    admin: "Team admin",
    member: "Team member",
    user: "User",
  };

  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">Account</h1>

      <ThemeSettingsCard />
      <DigestSettingsCard />

      <Card>
        <CardHeader>
          <CardTitle>Profile</CardTitle>
        </CardHeader>
        <CardContent className="space-y-4">
          <div className="flex items-center gap-2 text-sm">
            <Label className="w-28">Type</Label>
            <Badge variant={u.account_type === "owner" ? "owner" : "default"}>
              {typeLabel[u.account_type] || "User"}
            </Badge>
            {billing.premium ? <Badge variant="premium">Premium</Badge> : null}
          </div>
          <form
            className="flex flex-wrap items-end gap-2"
            onSubmit={(e) => void saveName(e)}
          >
            <div className="space-y-1">
              <Label htmlFor="dn">Display name</Label>
              <Input
                id="dn"
                value={name}
                maxLength={60}
                onChange={(e) => setName(e.target.value)}
                className="w-64"
              />
            </div>
            <Button type="submit" size="sm">
              Save
            </Button>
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
        <CardContent className="flex flex-wrap items-center gap-2">
          <span className="text-sm">
            Plan:{" "}
            <strong>{billing.plan || "free"}</strong>
            {billing.premium ? " · active" : ""}
            {billing.cancel_at_period_end ? " · cancels at period end" : ""}
          </span>
          {me.billing_enabled ? (
            <>
              {!billing.premium || billing.cancel_at_period_end ? (
                <>
                  <Button
                    size="sm"
                    type="button"
                    onClick={() => void startCheckout("premium_monthly")}
                  >
                    Premium monthly
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    type="button"
                    onClick={() => void startCheckout("premium_yearly")}
                  >
                    Premium yearly
                  </Button>
                </>
              ) : null}
              {billing.premium && !billing.cancel_at_period_end ? (
                <Button
                  size="sm"
                  variant="outline"
                  type="button"
                  onClick={() => void cancelBilling()}
                >
                  Cancel renewal
                </Button>
              ) : null}
            </>
          ) : (
            <span className="text-sm text-muted-foreground">
              Checkout not configured (operator: DELOPAY_API_KEY).
            </span>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Email</CardTitle>
          <CardDescription>
            Used for password login
            {u.email_verified
              ? " · verified"
              : u.email
                ? " · unverified"
                : ""}
            .
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form
            className="flex flex-wrap gap-2"
            onSubmit={(e) => void saveEmail(e)}
          >
            <Input
              type="email"
              className="max-w-xs"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder="you@example.com"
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
            className="flex flex-wrap gap-2"
            onSubmit={(e) => void savePassword(e)}
          >
            {u.has_password ? (
              <Input
                type="password"
                placeholder="Current password"
                value={curPw}
                onChange={(e) => setCurPw(e.target.value)}
                autoComplete="current-password"
              />
            ) : null}
            <Input
              type="password"
              placeholder="New password (min 8)"
              minLength={8}
              required
              value={newPw}
              onChange={(e) => setNewPw(e.target.value)}
              autoComplete="new-password"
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
            Any linked provider can log into this account. You can&apos;t unlink
            your only login method.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          {u.providers.length === 0 ? (
            <p className="text-sm text-muted-foreground">No providers linked.</p>
          ) : (
            u.providers.map((p) => (
              <div
                key={`${p.provider}/${p.user_id}`}
                className="flex items-center justify-between rounded-md border border-border px-3 py-2 text-sm"
              >
                <span>
                  {p.provider}
                  {p.username ? ` · ${p.username}` : ""}
                </span>
                <Button
                  variant="outline"
                  size="sm"
                  type="button"
                  onClick={() => void unlink(p.provider, p.user_id)}
                >
                  Unlink
                </Button>
              </div>
            ))
          )}
          <div className="pt-2">
            <OAuthButtons pub={pub} mode="link" />
            {pub.telegram_bot_username && !linked.has("telegram") ? (
              <div className="mt-2">
                <TelegramLogin
                  botUsername={pub.telegram_bot_username}
                  authUrl="/api/tg-link"
                />
              </div>
            ) : null}
          </div>
        </CardContent>
      </Card>
    </div>
  );
}

const WEEKDAYS = [
  { v: 1, l: "Monday" },
  { v: 2, l: "Tuesday" },
  { v: 3, l: "Wednesday" },
  { v: 4, l: "Thursday" },
  { v: 5, l: "Friday" },
  { v: 6, l: "Saturday" },
  { v: 7, l: "Sunday" },
];

function DigestSettingsCard() {
  const { toast } = useToast();
  const [enabled, setEnabled] = useState(false);
  const [weekday, setWeekday] = useState(1);
  const [hour, setHour] = useState(9);
  const [lastSent, setLastSent] = useState(0);
  const [emailOn, setEmailOn] = useState(false);
  const [hasEmail, setHasEmail] = useState(false);
  const [webhook, setWebhook] = useState("");
  const [preview, setPreview] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    const r = await api<{
      enabled?: boolean;
      weekday_utc?: number;
      hour_utc?: number;
      last_sent_unix?: number;
      email_enabled?: boolean;
      has_email?: boolean;
      discord_webhook_url?: string;
    }>("/api/me/digest");
    if (!r.ok) return;
    setEnabled(!!r.body.enabled);
    setWeekday(Number(r.body.weekday_utc) || 1);
    setHour(Number(r.body.hour_utc) ?? 9);
    setLastSent(Number(r.body.last_sent_unix) || 0);
    setEmailOn(!!r.body.email_enabled);
    setHasEmail(!!r.body.has_email);
    setWebhook(r.body.discord_webhook_url || "");
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  async function save() {
    setBusy(true);
    const r = await api(
      "/api/me/digest",
      jsonMethod("PUT", {
        enabled,
        weekday_utc: weekday,
        hour_utc: hour,
        discord_webhook_url: webhook.trim(),
      }),
    );
    setBusy(false);
    if (!r.ok) {
      toast(r.body.error || "save failed", "err");
      return;
    }
    toast("Digest preferences saved", "ok");
    await load();
  }

  async function loadPreview() {
    setBusy(true);
    const r = await api<{ text?: string }>("/api/me/digest/preview");
    setBusy(false);
    if (!r.ok) {
      toast(r.body.error || "preview failed", "err");
      return;
    }
    setPreview(r.body.text || "");
  }

  async function sendNow() {
    if (
      !confirm(
        "Send a digest now? You’ll get an Alerts inbox item" +
          (emailOn && hasEmail ? " and an email if configured." : ".") +
          "",
      )
    )
      return;
    setBusy(true);
    const r = await api("/api/me/digest/send", { method: "POST" });
    setBusy(false);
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

  return (
    <Card>
      <CardHeader>
        <CardTitle>Weekly digest</CardTitle>
        <CardDescription>
          Summary of cases, messages and member flow across your team servers.
          Delivered as an Alerts item
          {emailOn ? " and email when you have an address on file" : ""}.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            className="h-4 w-4 rounded border-border"
            checked={enabled}
            onChange={(e) => setEnabled(e.target.checked)}
          />
          Enable automatic weekly digests
        </label>
        <div className="flex flex-wrap gap-3">
          <div className="space-y-1">
            <Label htmlFor="wd">Day (UTC)</Label>
            <select
              id="wd"
              className="flex h-9 rounded-md border border-input bg-background px-2 text-sm"
              value={weekday}
              onChange={(e) => setWeekday(Number(e.target.value))}
            >
              {WEEKDAYS.map((d) => (
                <option key={d.v} value={d.v}>
                  {d.l}
                </option>
              ))}
            </select>
          </div>
          <div className="space-y-1">
            <Label htmlFor="hr">Hour (UTC)</Label>
            <Input
              id="hr"
              type="number"
              min={0}
              max={23}
              className="w-20"
              value={hour}
              onChange={(e) => setHour(Number(e.target.value))}
            />
          </div>
        </div>
        {lastSent > 0 ? (
          <p className="text-xs text-muted-foreground">
            Last sent: {new Date(lastSent * 1000).toLocaleString()}
          </p>
        ) : (
          <p className="text-xs text-muted-foreground">Never sent yet.</p>
        )}
        <div className="space-y-1">
          <Label htmlFor="wh">Discord webhook (optional)</Label>
          <Input
            id="wh"
            type="url"
            value={webhook}
            onChange={(e) => setWebhook(e.target.value)}
            placeholder="https://discord.com/api/webhooks/…"
            className="max-w-xl"
          />
          <p className="text-[11px] text-muted-foreground">
            Only discord.com webhook URLs are accepted. Digests post as a code
            block message.
          </p>
        </div>
        {!emailOn ? (
          <p className="text-xs text-amber-400">
            SMTP is off on this instance — digests still appear under Alerts.
          </p>
        ) : !hasEmail ? (
          <p className="text-xs text-amber-400">
            Add an email above to also receive digests by mail.
          </p>
        ) : null}
        <div className="flex flex-wrap gap-2">
          <Button
            type="button"
            size="sm"
            onClick={() => void save()}
            disabled={busy}
          >
            Save
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            onClick={() => void loadPreview()}
            disabled={busy}
          >
            Preview
          </Button>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            onClick={() => void sendNow()}
            disabled={busy}
          >
            Send now
          </Button>
        </div>
        {preview ? (
          <pre className="max-h-64 overflow-auto rounded-lg border border-border bg-secondary/40 p-3 text-xs whitespace-pre-wrap">
            {preview}
          </pre>
        ) : null}
      </CardContent>
    </Card>
  );
}

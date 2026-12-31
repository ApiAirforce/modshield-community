import { useState, type FormEvent } from "react";

import { OAuthButtons } from "@/components/OAuthButtons";
import { TelegramLogin } from "@/components/TelegramLogin";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { api, jsonPost } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useToast } from "@/lib/toast";

export function LoginPage() {
  const { pub, refresh } = useAuth();
  const { toast } = useToast();
  const [mode, setMode] = useState<"login" | "register" | "forgot">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      if (mode === "forgot") {
        const r = await api("/api/auth/forgot", jsonPost({ email }));
        if (!r.ok) {
          setError(r.body.error || "Request failed");
          return;
        }
        toast("If that email exists, a reset link was sent.", "ok");
        setMode("login");
        return;
      }
      if (mode === "login") {
        const r = await api(
          "/api/auth/login",
          jsonPost({ email, password }),
        );
        if (!r.ok) {
          setError(r.body.error || "Login failed");
          return;
        }
      } else {
        const body: Record<string, string> = { email, password };
        if (name.trim()) body.display_name = name.trim();
        const r = await api("/api/auth/register", jsonPost(body));
        if (!r.ok) {
          setError(r.body.error || "Registration failed");
          return;
        }
      }
      await refresh();
    } finally {
      setBusy(false);
    }
  }

  const hasTg = !!pub.telegram_bot_username;
  const hasSocial =
    !!(pub.discord || pub.google || pub.github || pub.apple || hasTg);

  return (
    <div className="flex min-h-screen items-center justify-center px-4 py-16">
      <Card className="w-full max-w-md">
        <CardHeader className="text-center">
          <CardTitle className="text-2xl tracking-tight">
            🛡️ ModShield Dashboard
          </CardTitle>
          <CardDescription>
            {mode === "register"
              ? "Create an account to manage your servers and groups."
              : mode === "forgot"
                ? "We’ll email a reset link if the address is registered."
                : "Log in to configure the servers and groups you manage."}
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          {mode !== "forgot" && hasSocial ? (
            <>
              <OAuthButtons pub={pub} mode="login" />
              {hasTg ? (
                <TelegramLogin
                  botUsername={pub.telegram_bot_username!}
                  authUrl="/api/tg-callback"
                />
              ) : null}
              {pub.email ? (
                <div className="flex items-center gap-3 text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                  <span className="h-px flex-1 bg-border" />
                  <span>or use email</span>
                  <span className="h-px flex-1 bg-border" />
                </div>
              ) : null}
            </>
          ) : null}

          {pub.email || mode === "forgot" ? (
            <form
              className="flex flex-col gap-2.5"
              onSubmit={(e) => void submit(e)}
            >
              {mode === "register" ? (
                <Input
                  placeholder="Display name (optional)"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  autoComplete="name"
                />
              ) : null}
              <Input
                type="email"
                placeholder="Email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                required
                autoComplete="email"
              />
              {mode !== "forgot" ? (
                <Input
                  type="password"
                  placeholder="Password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  required
                  minLength={8}
                  autoComplete={
                    mode === "login" ? "current-password" : "new-password"
                  }
                />
              ) : null}
              {error ? (
                <p className="text-sm text-destructive">{error}</p>
              ) : null}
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
          ) : null}

          <div className="space-y-1 text-center text-sm text-muted-foreground">
            {mode === "login" ? (
              <>
                {pub.email ? (
                  <p>
                    <button
                      type="button"
                      className="text-primary hover:underline"
                      onClick={() => {
                        setMode("forgot");
                        setError(null);
                      }}
                    >
                      Forgot password?
                    </button>
                  </p>
                ) : null}
                <p>
                  Need an account?{" "}
                  <button
                    type="button"
                    className="text-primary hover:underline"
                    onClick={() => {
                      setMode("register");
                      setError(null);
                    }}
                  >
                    Register
                  </button>
                </p>
              </>
            ) : (
              <p>
                <button
                  type="button"
                  className="text-primary hover:underline"
                  onClick={() => {
                    setMode("login");
                    setError(null);
                  }}
                >
                  Back to log in
                </button>
              </p>
            )}
          </div>
        </CardContent>
      </Card>
    </div>
  );
}

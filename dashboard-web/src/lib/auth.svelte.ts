import { api } from "./api";
import type { MeResponse, PubConfig } from "./types";

// Only imported by the client-only dashboard. Never share a session through SSR.
class Session {
  me = $state.raw<MeResponse | null>(null);
  pub = $state.raw<PubConfig>({});
  loading = $state(true);
  unavailable = $state(false);
  private revision = 0;

  setMe = (me: MeResponse | null) => {
    this.revision++;
    this.me = me;
    this.loading = false;
    this.unavailable = false;
  };

  refresh = async () => {
    const revision = ++this.revision;
    const [session, config] = await Promise.all([
      api<MeResponse>("/api/me"),
      api<PubConfig>("/api/pubconfig"),
    ]);
    if (revision !== this.revision) return;
    if (config.ok) this.pub = config.body;
    this.unavailable = session.status === 0 || session.status >= 500;
    if (!this.unavailable) this.me = session.ok && session.body.user ? session.body : null;
    this.loading = false;
  };
}

export const auth = new Session();

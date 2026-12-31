import { api } from "@/lib/api";

export type ChannelOpt = {
  id: string;
  name: string;
  type?: number;
};

export type RoleOpt = {
  id: string;
  name: string;
  managed?: boolean;
};

export type GuildPickers = {
  readonly channels: ChannelOpt[];
  readonly roles: RoleOpt[];
  readonly loading: boolean;
};

export function isChannelIdKey(key: string): boolean {
  return /channel_id$|category_id$|staff_channel_id$|mod_log_channel_id$|panel_channel_id$|log_channel_id$|hub_channel_id$/.test(
    key,
  );
}

export function isRoleIdKey(key: string): boolean {
  return /role_id$|jail_role_id$|verified_role_id$|unverified_role_id$|support_role_id$/.test(
    key,
  );
}

export function channelTypeLabel(t?: number): string {
  return (
    ({ 0: "#", 2: "🔊", 4: "📁", 5: "📢", 13: "🎭", 15: "💬" } as Record<
      number,
      string
    >)[t ?? -1] || "?"
  );
}

/**
 * Load Discord channels+roles or Slack channels for pickers.
 * Must be called during component initialisation. Pass a getter to follow
 * a reactive guild id; responses for a previous id are discarded.
 * Returns a reactive object — read its properties, do not destructure.
 */
export function useGuildPickers(guildId: string | (() => string)): GuildPickers {
  const getId = typeof guildId === "function" ? guildId : () => guildId;
  let channels = $state.raw<ChannelOpt[]>([]);
  let roles = $state.raw<RoleOpt[]>([]);
  let loading = $state(true);

  $effect(() => {
    const id = getId();
    let cancelled = false;

    void (async () => {
      loading = true;
      if (id.startsWith("tg:")) {
        channels = [];
        roles = [];
        loading = false;
        return;
      }
      try {
        if (id.startsWith("slack:")) {
          const ch = await api<{ channels?: ChannelOpt[] }>(
            `/api/guilds/${encodeURIComponent(id)}/slack/channels`,
          );
          if (!cancelled) {
            channels = ch.ok ? ch.body.channels || [] : [];
            roles = [];
          }
        } else {
          const [chRes, roRes] = await Promise.all([
            api<{ channels?: ChannelOpt[] }>(
              `/api/guilds/${encodeURIComponent(id)}/discord/channels`,
            ),
            api<{ roles?: RoleOpt[] }>(
              `/api/guilds/${encodeURIComponent(id)}/discord/roles`,
            ),
          ]);
          if (!cancelled) {
            channels = chRes.ok ? chRes.body.channels || [] : [];
            roles = (roRes.ok ? roRes.body.roles || [] : []).filter(
              (r) => !r.managed,
            );
          }
        }
      } finally {
        if (!cancelled) loading = false;
      }
    })();

    return () => {
      cancelled = true;
    };
  });

  return {
    get channels() {
      return channels;
    },
    get roles() {
      return roles;
    },
    get loading() {
      return loading;
    },
  };
}

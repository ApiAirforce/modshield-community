import { useEffect, useState } from "react";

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
  channels: ChannelOpt[];
  roles: RoleOpt[];
  loading: boolean;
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

/** Load Discord channels+roles or Slack channels for pickers. */
export function useGuildPickers(guildId: string): GuildPickers {
  const [channels, setChannels] = useState<ChannelOpt[]>([]);
  const [roles, setRoles] = useState<RoleOpt[]>([]);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      setLoading(true);
      if (guildId.startsWith("tg:")) {
        if (!cancelled) {
          setChannels([]);
          setRoles([]);
          setLoading(false);
        }
        return;
      }
      try {
        if (guildId.startsWith("slack:")) {
          const ch = await api<{ channels?: ChannelOpt[] }>(
            `/api/guilds/${encodeURIComponent(guildId)}/slack/channels`,
          );
          if (!cancelled) {
            setChannels(ch.ok ? ch.body.channels || [] : []);
            setRoles([]);
          }
        } else {
          const [chRes, roRes] = await Promise.all([
            api<{ channels?: ChannelOpt[] }>(
              `/api/guilds/${encodeURIComponent(guildId)}/discord/channels`,
            ),
            api<{ roles?: RoleOpt[] }>(
              `/api/guilds/${encodeURIComponent(guildId)}/discord/roles`,
            ),
          ]);
          if (!cancelled) {
            setChannels(chRes.ok ? chRes.body.channels || [] : []);
            setRoles(
              (roRes.ok ? roRes.body.roles || [] : []).filter((r) => !r.managed),
            );
          }
        }
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [guildId]);

  return { channels, roles, loading };
}

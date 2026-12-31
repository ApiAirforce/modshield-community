import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

import { api } from "@/lib/api";
import type { MeResponse, PubConfig } from "@/lib/types";

type AuthState = {
  me: MeResponse | null;
  pub: PubConfig;
  loading: boolean;
  refresh: () => Promise<void>;
  setMe: (me: MeResponse | null) => void;
};

const AuthContext = createContext<AuthState | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [me, setMe] = useState<MeResponse | null>(null);
  const [pub, setPub] = useState<PubConfig>({});
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async () => {
    const [meRes, pubRes] = await Promise.all([
      api<MeResponse>("/api/me"),
      api<PubConfig>("/api/pubconfig"),
    ]);
    setPub(pubRes.ok ? pubRes.body : {});
    setMe(meRes.ok ? meRes.body : null);
    setLoading(false);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const value = useMemo(
    () => ({ me, pub, loading, refresh, setMe }),
    [me, pub, loading, refresh],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth() {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth outside AuthProvider");
  return ctx;
}

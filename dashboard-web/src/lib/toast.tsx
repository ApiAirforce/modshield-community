import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useState,
  type ReactNode,
} from "react";

import { cn } from "@/lib/utils";

type Kind = "ok" | "err" | "";

type ToastCtx = {
  toast: (msg: string, kind?: Kind) => void;
};

const Ctx = createContext<ToastCtx>({ toast: () => {} });

export function ToastProvider({ children }: { children: ReactNode }) {
  const [msg, setMsg] = useState<string | null>(null);
  const [kind, setKind] = useState<Kind>("");

  const toast = useCallback((m: string, k: Kind = "") => {
    setMsg(m);
    setKind(k);
    window.setTimeout(() => setMsg(null), 3800);
  }, []);

  const value = useMemo(() => ({ toast }), [toast]);

  return (
    <Ctx.Provider value={value}>
      {children}
      {msg ? (
        <div
          className={cn(
            "fixed bottom-5 left-1/2 z-50 -translate-x-1/2 rounded-lg border bg-card px-4 py-2.5 text-sm shadow-lg",
            kind === "ok" && "border-green-600",
            kind === "err" && "border-destructive",
            !kind && "border-border",
          )}
          role="status"
        >
          {msg}
        </div>
      ) : null}
    </Ctx.Provider>
  );
}

export function useToast() {
  return useContext(Ctx);
}

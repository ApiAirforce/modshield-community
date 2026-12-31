import { useEffect, useRef } from "react";

type Props = {
  botUsername: string;
  /** e.g. `/api/tg-callback` or `/api/tg-link` */
  authUrl: string;
};

/** Mounts the official Telegram Login Widget into a container. */
export function TelegramLogin({ botUsername, authUrl }: Props) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el || !botUsername) return;
    el.innerHTML = "";
    const s = document.createElement("script");
    s.async = true;
    s.src = "https://telegram.org/js/telegram-widget.js?22";
    s.setAttribute("data-telegram-login", botUsername);
    s.setAttribute("data-size", "large");
    s.setAttribute("data-radius", "8");
    s.setAttribute("data-lang", "en");
    s.setAttribute("data-auth-url", authUrl);
    s.setAttribute("data-request-access", "write");
    el.appendChild(s);
    return () => {
      el.innerHTML = "";
    };
  }, [botUsername, authUrl]);

  return <div ref={ref} className="flex min-h-11 justify-center" />;
}

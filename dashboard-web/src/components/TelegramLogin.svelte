<script lang="ts">
  type Props = {
    botUsername: string;
    /** e.g. `/api/tg-callback` or `/api/tg-link` */
    authUrl: string;
  };

  /** Mounts the official Telegram Login Widget into a container. */
  let { botUsername, authUrl }: Props = $props();

  let el: HTMLDivElement | undefined = $state();

  $effect(() => {
    const host = el;
    const bot = botUsername;
    const url = authUrl;
    if (!host || !bot) return;
    host.replaceChildren();
    const s = document.createElement("script");
    s.async = true;
    s.src = "https://telegram.org/js/telegram-widget.js?22";
    s.setAttribute("data-telegram-login", bot);
    s.setAttribute("data-size", "large");
    s.setAttribute("data-radius", "8");
    s.setAttribute("data-lang", "en");
    s.setAttribute("data-auth-url", url);
    s.setAttribute("data-request-access", "write");
    host.appendChild(s);
    return () => {
      host.replaceChildren();
    };
  });
</script>

<div bind:this={el} class="flex min-h-11 justify-center"></div>

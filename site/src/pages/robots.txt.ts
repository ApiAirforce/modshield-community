import type { APIRoute } from "astro";
import { SITE } from "../consts";

// Generated, not static — so the sitemap URL follows PUBLIC_SITE_DOMAIN instead of
// pointing at a hardcoded host that would be wrong the moment we move domain.
export const GET: APIRoute = ({ site }) => {
  const origin = (site?.href ?? `${SITE.domain}/`).replace(/\/$/, "");
  return new Response(
    `User-agent: *\nAllow: /\n\nSitemap: ${origin}/sitemap-index.xml\n`,
    { headers: { "Content-Type": "text/plain; charset=utf-8" } },
  );
};

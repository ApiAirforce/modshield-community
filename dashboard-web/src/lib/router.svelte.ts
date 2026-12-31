// Axum serves the same static entry for these paths. Keep OAuth links, the
// classic interface, downloads, hash links and modified clicks browser-native.
const internal = /^\/(?:teams(?:\/[^/]+)?|servers\/[^/]+|account|alerts|admin)?$/;
function readRoute() {
  const pathname = window.location.pathname.replace(/\/+$/, "") || "/";
  const search = window.location.search;
  return { pathname, search, params: new URLSearchParams(search), hash: window.location.hash };
}
export const route = $state(readRoute());

function sync() {
  Object.assign(route, readRoute());
}
export function navigate(href: string, replace = false) {
  const url = new URL(href, window.location.href);
  if (url.origin !== window.location.origin || !internal.test(url.pathname.replace(/\/+$/, "") || "/")) return;
  const changed = url.pathname !== route.pathname;
  if (url.href !== window.location.href) {
    if (replace) history.replaceState(null, "", url);
    else history.pushState(null, "", url);
  }
  sync();
  if (changed) window.scrollTo(0, 0);
}
function follow(event: MouseEvent) {
  if (event.defaultPrevented || event.button || event.ctrlKey || event.shiftKey || event.metaKey || event.altKey) return;
  const link = event.target instanceof Element ? event.target.closest("a[href]") : null;
  if (!(link instanceof HTMLAnchorElement) || link.target || link.hasAttribute("download")
    || link.hasAttribute("data-native") || link.getAttribute("href")?.startsWith("#")
    || link.origin !== location.origin || !internal.test(link.pathname)) return;
  event.preventDefault();
  navigate(link.href);
}
export function listen() {
  window.addEventListener("popstate", sync);
  window.addEventListener("hashchange", sync);
  document.addEventListener("click", follow);
  return () => {
    window.removeEventListener("popstate", sync);
    window.removeEventListener("hashchange", sync);
    document.removeEventListener("click", follow);
  };
}

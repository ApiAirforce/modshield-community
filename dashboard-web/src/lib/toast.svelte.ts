type Kind = "ok" | "err" | "";
export const notice = $state({ message: "", kind: "" as Kind });
let timeout: number | undefined;
export function toast(message: string, kind: Kind = "") {
  window.clearTimeout(timeout);
  notice.message = message;
  notice.kind = kind;
  timeout = window.setTimeout(() => { notice.message = ""; }, 3800);
}

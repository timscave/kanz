/** What covers the window when there is no server. It needs neither the page's files nor the server. */

/** The button's link. The main process catches it. */
export const RETRY_URL = "kanz://retry/";

const escapes: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const escapeHtml = (text: string) => text.replace(/[&<>"]/g, (char) => escapes[char] ?? char);

export function statusPage(title: string, message: string): string {
  const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>Kanz</title><style>
body { margin: 0; min-height: 100vh; display: grid; place-content: center; justify-items: start;
  gap: 14px; padding: 24px; box-sizing: border-box; background: #fff; color: #1e2430;
  font: 15.5px/1.45 "Barlow Semi Condensed", system-ui, sans-serif; }
h1 { margin: 0; font-size: 32px; line-height: 1.2; }
p { margin: 0; max-width: 70ch; color: #5f6675; white-space: pre-wrap; overflow-wrap: anywhere; }
a { padding: 7px 16px; border-radius: 6px; background: #1e2430; color: #fff; text-decoration: none; }
a:focus-visible { outline: 2px solid #2f6bf0; outline-offset: 2px; }
</style></head><body role="alert">
<h1>${escapeHtml(title)}</h1>
<p>${escapeHtml(message)}</p>
<a href="${RETRY_URL}">Try again</a>
</body></html>`;
  return `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;
}

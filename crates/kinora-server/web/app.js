import { dashboard } from "./admin.js";
import { permissions } from "./access.js";
import { library } from "./library.js";

const sv = navigator.language.toLowerCase().startsWith("sv");
export const tr = (en, swedish) => sv ? swedish : en;
document.documentElement.lang = tr("en","sv");
if (sv) document.querySelectorAll("[data-sv]").forEach(node => node.textContent = node.dataset.sv);
export const $ = id => document.getElementById(id);
export function el(tag, text, cls) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}
export function button(text, action, cls) {
  const b = el("button", text, cls);
  b.type = "button";
  b.addEventListener("click", async () => {
    if (b.disabled || b.dataset.pending) return;
    b.dataset.pending = "true";
    const current = session;
    try { await action(b); } catch (e) { if (session === current) notice(e.message); }
    finally { delete b.dataset.pending; }
  });
  return b;
}

let timer;
export function notice(text) {
  clearTimeout(timer);
  $("notice").textContent = text;
  $("notice").hidden = !text;
  if (text) timer = setTimeout(() => { $("notice").hidden = true; }, 6500);
}

export function confirmAction(question, hint, action) {
  const dialog = $("prompt");
  if (dialog.open) return Promise.resolve(false);
  $("question").textContent = question;
  $("hint").textContent = hint;
  $("accept").textContent = action;
  dialog.returnValue = "";
  $("accept").onclick = () => dialog.close("yes");
  $("cancel").onclick = () => dialog.close("");
  return new Promise(resolve => {
    dialog.onclose = () => resolve(dialog.returnValue === "yes");
    dialog.showModal();
  });
}

let session;
let closePage;
export async function api(path, method = "GET", data, signal, binary = false) {
  const owner = session;
  if (!owner && path !== "auth/login") throw new DOMException("Signed out", "AbortError");
  const headers = { Accept: binary ? "image/*" : "application/json" };
  if (owner) headers.Authorization = "Bearer " + owner.token;
  if (data) headers["Content-Type"] = "application/json";
  const player = path.endsWith("/web") || path.startsWith("web/");
  const res = await fetch("/api/" + path, { method, headers, body: JSON.stringify(data),
    cache:"no-store", credentials:player ? "same-origin" : "omit", redirect:"error", signal,
    keepalive: path.endsWith("/progress") || method === "DELETE" || data?.action === "leave" });
  const result = binary && res.ok ? await res.blob() : await res.json().catch(() => null);
  if (owner !== session) throw new DOMException("Signed out", "AbortError");
  if (res.status === 401 && owner) signedOut();
  if (!res.ok) throw Object.assign(new Error(result?.error ?? (tr("Request failed", "Begäran misslyckades") + " (" + res.status + ")")), {status:res.status});
  return result;
}

function signedOut() {
  closePage?.();
  closePage = undefined;
  session = null;
  $("prompt").close("");
  $("nav").replaceChildren();
  $("page").replaceChildren();
  $("page").hidden = $("nav").hidden = $("account").hidden = true;
  $("user").textContent = "";
  $("login").reset();
  $("login").hidden = false;
  $("name").focus();
}

function showPage(render) {
  closePage?.();
  const view = el("div");
  $("page").replaceChildren(view);
  closePage = render(view, session.user);
}

function signedIn(data) {
  session = data;
  $("login").reset();
  $("login").hidden = true;
  $("user").textContent = data.user.name;
  $("account").hidden = $("page").hidden = false;
  const pages = [];
  if (data.user.isAdmin) pages.push(["Server", dashboard]);
  pages.push([tr("Library","Bibliotek"), library]);
  pages.push([tr("RD+ permissions","RD+-behörigheter"), permissions]);
  const nav = $("nav");
  nav.hidden = false;
  const select = (tab, render) => {
    for (const b of nav.children) b.removeAttribute("aria-current");
    tab.setAttribute("aria-current", "page");
    showPage(render);
  };
  for (const [label, render] of pages) nav.append(button(label, b => select(b, render)));
  select(nav.firstElementChild, pages[0][1]);
}

$("leave").onclick = async () => {
  $("leave").disabled = true;
  try {
    const closing = closePage?.();
    closePage = undefined;
    await closing;
    await api("auth/logout","POST",undefined,AbortSignal.timeout(6000));
  }
  catch { notice(tr("Sign-out could not be confirmed on the server.", "Servern kunde inte bekräfta utloggningen.")); }
  finally { signedOut(); $("leave").disabled = false; }
};
$("unsafe").hidden = window.isSecureContext;
$("login").onsubmit = async e => {
  e.preventDefault();
  const form = e.currentTarget;
  const submit = form.querySelector("button");
  if (submit.disabled) return;
  submit.disabled = true;
  notice("");
  try {
    signedIn(await api("auth/login","POST",{
      name:$("name").value, password:$("password").value, client:"Kinora Web"
    }));
  } catch (e) {
    $("password").value = "";
    $("password").focus();
    notice(e.message);
  } finally { submit.disabled = false; }
};
window.addEventListener("pagehide", () => { if (session) signedOut(); });

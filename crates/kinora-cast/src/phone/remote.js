"use strict";

const byId = id => document.getElementById(id);
const sv = navigator.language.toLowerCase().startsWith("sv");
const text = (english, swedish) => sv ? swedish : english;
if (sv) {
  document.documentElement.lang = "sv";
  document.title = "Kinora · Fjärrkontroll";
  document.querySelectorAll("[data-sv]").forEach(el => { el.textContent = el.dataset.sv; });
  document.querySelectorAll("[data-label]").forEach(el => { el.setAttribute("aria-label", el.dataset.label); });
}

const pairing = byId("pairing");
const remote = byId("remote");
const leave = byId("leave");
const statusLine = byId("status");
const connected = statusLine.textContent;
let ticket = location.hash.slice(1);
// No credential persistence, external resources, navigation or analytics.
history.replaceState(null, "", "/");
let timer;
let failures = 0;
let busy = false;

function closeRemote() {
  clearTimeout(timer);
  ticket = "";
  remote.hidden = true;
  pairing.hidden = false;
  leave.hidden = true;
  byId("headline").textContent = text("Remote disconnected", "Fjärrkontrollen är frånkopplad");
  byId("code").hidden = true;
  byId("message").textContent = text(
    "On the TV, open Kinora settings and scan a new code on the same Wi-Fi.",
    "Öppna Kinoras inställningar på tv:n och skanna en ny kod på samma wifi.",
  );
}

async function post(path) {
  const controller = new AbortController();
  const limit = setTimeout(() => controller.abort(), 3000);
  try {
    return await fetch(path, {
      method: "POST", cache: "no-store", credentials: "omit", redirect: "error",
      headers: { Authorization: "Bearer " + ticket }, signal: controller.signal,
    });
  } finally {
    clearTimeout(limit);
  }
}

async function poll() {
  if (!ticket) return;
  try {
    const response = await post("/status");
    if (!ticket) return;
    if (response.status === 204) {
      remote.hidden = false;
      pairing.hidden = true;
      statusLine.textContent = connected;
      statusLine.classList.remove("warn");
    } else if (response.status !== 202) {
      return closeRemote();
    }
    failures = 0;
  } catch {
    if (++failures >= 3) return closeRemote();
    statusLine.classList.add("warn");
    statusLine.textContent = text("Checking connection…", "Kontrollerar anslutningen…");
  }
  timer = setTimeout(poll, remote.hidden ? 900 : 10000);
}

async function pair() {
  if (!/^[\da-f]{48}$/.test(ticket)) return closeRemote();
  try {
    const reply = await post("/pair");
    if (!reply.ok) return closeRemote();
    const result = await reply.json();
    if (!ticket || !/^[\da-f]{48}$/.test(result.token)) return closeRemote();
    ticket = result.token;
    byId("code").textContent = String(result.code);
    byId("code").hidden = false;
    leave.hidden = false;
    byId("headline").textContent = text("Check the code on the TV", "Kontrollera koden på tv:n");
    byId("message").textContent = text(
      "If the numbers match, approve this phone with the TV remote.",
      "Om siffrorna stämmer, godkänn mobilen med tv:ns fjärrkontroll.",
    );
    await poll();
  } catch { closeRemote(); }
}

leave.addEventListener("click", () => {
  if (ticket) void post("/disconnect").catch(() => {});
  closeRemote();
});

remote.addEventListener("click", async event => {
  const key = event.target.closest("button")?.dataset.key;
  if (!key || remote.hidden || !ticket || busy) return;
  // Never replay an uncertain keypress after a lost connection.
  busy = true;
  try {
    const response = await post("/key/" + key);
    if (!response.ok && response.status !== 429) closeRemote();
  } catch {
    statusLine.classList.add("warn");
    statusLine.textContent = text("No reply from TV", "Inget svar från tv:n");
  } finally {
    busy = false;
  }
});

window.addEventListener("pagehide", () => {
  if (ticket) {
    void fetch("/disconnect", {
      method: "POST", keepalive: true, credentials: "omit", redirect: "error",
      headers: { Authorization: "Bearer " + ticket },
    }).catch(() => {});
  }
  closeRemote();
});
void pair();

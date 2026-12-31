import { api, button, el, tr, notice } from "./app.js";

function scope(label) {
  const box = el("input");
  box.type = "checkbox";
  const row = el("label", undefined, "scope");
  row.append(box, el("span", label));
  return { row, box };
}

export function permissions(view) {
  const controller = new AbortController();
  const { signal } = controller;
  const panel = el("section", undefined, "panel permissions");
  const status = el("p", tr("Checking permissions…","Kontrollerar behörigheter…"), "status");
  const title = el("h1", tr("RD+ permissions","RD+-behörigheter"));
  const note = el("p", tr(
    "For your own account on a trusted server. The server holds your Real-Debrid API token in memory for up to four hours. Signing out here, revoking access or restarting the server ends the permission.",
    "För ditt eget konto på en betrodd server. Servern håller din API-nyckel för Real-Debrid i minnet i högst fyra timmar. Behörigheten upphör när du loggar ut här, återkallar den eller startar om servern."
  ));
  const form = el("form");
  form.autocomplete = "off";
  const label = el("label", tr("Real-Debrid API token","API-nyckel för Real-Debrid"));
  const field = el("input");
  Object.assign(field, { type:"password", maxLength:1024, required:true, autocomplete:"off", spellcheck:false, autocapitalize:"none" });
  label.append(field);
  const renew = scope(tr("Renew expired links for the same video","Förnya utgångna länkar till samma video"));
  const next = scope(tr("Play matching episodes already in my cloud","Spela matchande avsnitt som redan finns i mitt moln"));
  const submit = el("button", tr("Allow for up to 4 hours", "Tillåt i högst 4 timmar"), "primary");
  submit.type = "submit";
  const hint = el("small", tr(
    "Choose what the server may do each time you cast. Both devices must use the same public IP. Kinora never adds new torrents for you.",
    "Välj vad servern får göra vid varje överföring till tv:n. Båda enheterna måste ha samma publika IP-adress. Kinora lägger aldrig till nya torrenter åt dig."
  ));
  const revoke = button(tr("Revoke access","Återkalla behörighet"), async () => {
    await api("me/debrid","DELETE",undefined,signal);
    if (!signal.aborted) {
      current({ seconds:0 });
      notice(tr("Access revoked. The current video can finish.","Behörigheten är återkallad. Den aktuella videon kan spelas klart."));
    }
  });
  form.append(label, renew.row, next.row, hint, submit);
  form.hidden = revoke.hidden = true;
  panel.append(status, note, revoke, form);
  view.append(title, panel);
  let expiry;
  const secure = window.isSecureContext;
  function current(data) {
    clearTimeout(expiry);
    const active = data.seconds > 0;
    status.classList.toggle("ready", active);
    const scopes = [data.renew && tr("Renew links","Förnya länkar"), data.next && tr("Next episode","Nästa avsnitt")].filter(Boolean);
    status.textContent = active
      ? scopes.join(" · ") + " · " + tr("Until ", "Till ") + new Date(Date.now() + data.seconds * 1000).toLocaleTimeString()
      : tr("Access is off","Behörighet avstängd");
    revoke.hidden = !active;
    form.hidden = active || !secure;
    form.reset();
    submit.disabled = true;
    if (active) expiry = setTimeout(() => current({seconds:0}), data.seconds * 1000);
  }
  if (!secure) panel.append(el("small",tr(
    "Open this page over HTTPS or on localhost to grant access.",
    "Öppna sidan via HTTPS eller på localhost för att ge behörighet."
  )));
  form.oninput = () => { submit.disabled = !(renew.box.checked || next.box.checked); };
  form.onsubmit = async ev => {
    ev.preventDefault();
    if (!secure || submit.disabled) return;
    submit.disabled = true;
    const token = field.value.trim();
    field.value = "";
    try {
      await api("me/debrid","PUT",{token, renew:renew.box.checked, next:next.box.checked},signal);
      if (!signal.aborted) current(await api("me/debrid","GET",undefined,signal));
    } catch (e) {
      if (!signal.aborted) { notice(e.message); submit.disabled = false; }
    }
  };
  api("me/debrid","GET",undefined,signal).then(current).catch(e => {
    if (!signal.aborted) status.textContent = e.message;
  });
  return () => { controller.abort(); clearTimeout(expiry); form.reset(); };
}

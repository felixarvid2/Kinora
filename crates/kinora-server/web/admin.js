import { el, tr, button, api, notice, confirmAction } from "./app.js";

function size(value) {
  if (value == null) return "—";
  const n = Math.min(3, Math.floor(Math.log2(Math.max(1,value))/10));
  return (value / (1024**n)).toLocaleString(undefined,{maximumFractionDigits:1}) + " " + ["B","KiB","MiB","GiB"][n];
}

function card(parent, heading, id) {
  const box = el("section", undefined, "panel");
  const title = el("h2", heading);
  title.id = id;
  box.setAttribute("aria-labelledby", id);
  box.append(title);
  parent.append(box);
  return box;
}

function row(title, subtitle, action) {
  const line = el("div", undefined, "row");
  const labels = el("div");
  labels.append(el("strong",title),el("small",subtitle));
  line.append(labels);
  if (action) line.append(action);
  return line;
}

function meter(parent, title, attr, format) {
  const node = el("div",undefined,"meter panel");
  const value = el("strong","—");
  const chart = document.createElementNS("http://www.w3.org/2000/svg","svg");
  chart.setAttribute("viewBox","0 0 300 44");
  chart.setAttribute("preserveAspectRatio","none");
  chart.setAttribute("aria-hidden","true");
  const line = document.createElementNS(chart.namespaceURI,"polyline");
  chart.append(line);
  node.append(el("span",title), value, chart);
  parent.append(node);
  const values = [];
  return metrics => {
    const next = metrics[attr];
    value.textContent = next == null ? "—" : format(next);
    if (next == null) return;
    if (values.push(next)>31) values.shift();
    const max = attr==="hostCpuPercent" ? 100 : Math.max(1,...values);
    const spacing = 300 / Math.max(1,values.length-1);
    line.setAttribute("points",values.map((p,i) => (spacing*i)+","+(41-37*p/max)).join(" "));
  };
}

// A background refresh must not steal focus or reset the hardware selection.
function list(parent) {
  const box = el("div");
  parent.append(box);
  let previous;
  return (data, map, empty) => {
    const key = JSON.stringify(data);
    if (key===previous) return;
    const active = box.contains(document.activeElement) ? document.activeElement?.dataset.key : null;
    previous=key;
    box.replaceChildren(...(data.length ? data.map(map) : [el("p",empty,"empty")]));
    if (active) Array.from(box.querySelectorAll("button")).find(b => b.dataset.key === active)?.focus({preventScroll:true});
  };
}

export function dashboard(view, user) {
  const controller = new AbortController();
  const { signal } = controller;
  const heading = el("div",undefined,"heading");
  const live = el("span",tr("Connecting…","Ansluter…"),"status");
  heading.append(el("h1",tr("Server overview","Serveröversikt")),live);
  const metrics = el("div",undefined,"meters");
  const meters = [
    meter(metrics,tr("Host CPU","Värddatorns CPU"),"hostCpuPercent",v=>v.toLocaleString()+" %"),
    meter(metrics,tr("Server memory","Serverns minne"),"residentBytes",size),
    meter(metrics,tr("Outgoing traffic","Utgående trafik"),"bytesPerSecond",v=>size(v)+"/s"),
  ];
  view.append(heading,metrics);
  const columns = el("div",undefined,"columns");
  const left = el("div",undefined,"column");
  const right = el("div",undefined,"column");
  columns.append(left,right);
  view.append(columns);
  const activity = card(left,tr("Now playing","Spelas nu"),"activity");
  const updateActivity = list(activity);
  const transfers = el("small");
  activity.append(transfers);
  const people = card(left,tr("Accounts","Konton"),"accounts");
  const updatePeople = list(people);
  const add = el("form",undefined,"create");
  const name = el("input");
  name.required = true;
  name.maxLength = 64;
  name.autocomplete = "off";
  name.placeholder=tr("User name","Användarnamn");
  name.setAttribute("aria-label",name.placeholder);
  const password = el("input");
  password.required = true;
  password.type = "password";
  password.placeholder = tr("New password","Nytt lösenord");
  password.autocomplete = "new-password";
  password.setAttribute("aria-label",password.placeholder);
  const submit = el("button",tr("Add account","Lägg till konto"),"quiet");
  add.append(name,password,submit);
  people.append(add);
  add.onsubmit = async e => {
    e.preventDefault();
    submit.disabled=true;
    try {
      await api("users","POST",{name:name.value,password:password.value},signal);
      add.reset();
      await refresh();
    } catch (e) { if (!signal.aborted) notice(e.message); }
    finally { submit.disabled=false; }
  };

  const sessions = card(right,tr("Signed-in devices","Inloggade enheter"),"devices");
  const updateDevices = list(sessions);
  const hardware = card(right,tr("Video encoding","Videokodning"),"encoding");
  const active = el("span", "", "chip");
  const selection=el("select");
  selection.setAttribute("aria-label",tr("Encoder","Kodare"));
  for (const [label,key] of [["Intel Quick Sync","qsv"],["NVIDIA NVENC","nvenc"],["AMD / Intel VA-API","vaapi"],["CPU · libx264","cpu"]])
    selection.add(new Option(label,key));
  const result = el("small",tr("New streams use the selected encoder until restart.","Nya strömmar använder vald kodare tills servern startas om."));
  result.setAttribute("role","status");
  const test = button(tr("Test","Testa"),()=>probe(false),"quiet");
  const apply = button(tr("Test and use","Testa och använd"),()=>probe(true),"primary");
  const controls = el("div",undefined,"actions");
  controls.append(test,apply);
  hardware.append(active,selection,controls,result);
  async function probe(use) {
    test.disabled=apply.disabled=selection.disabled=true;
    result.textContent=tr("Encoding test video…","Kodar en testvideo…");
    try {
      const report=await api("admin/encoder","POST",{encoder:selection.value,apply:use},signal);
      active.textContent = report.active;
      result.textContent = report.available
        ? (use ? tr("Selected for new streams.","Vald för nya strömmar.") : tr("Test passed.","Test godkänt."))
        : tr("Unavailable here. Current encoder unchanged.","Inte tillgänglig här. Nuvarande kodare behålls.");
    } finally { test.disabled=apply.disabled=selection.disabled=false; }
  }

  const backups = card(right,tr("Backups","Säkerhetskopior"),"backups");
  const last = el("p");
  const schedule = el("small");
  const save = button(tr("Back up now","Säkerhetskopiera nu"),async () => {
    await api("admin/backups","POST",undefined,signal);
    notice(tr("Backup started.","Säkerhetskopiering startad."));
    await refresh();
  },"quiet");
  backups.append(last,schedule,save);

  function change(label, key, title, description, send) {
    const b = button(label,async () => {
      if (!await confirmAction(title,description,label) || signal.aborted) return;
      await send();
      await refresh();
    },"quiet");
    b.dataset.key=String(key);
    b.setAttribute("aria-label", label+" · "+title);
    return b;
  }

  function account(person) {
    const role=person.isAdmin ? tr("Administrator","Administratör") : tr("Viewer","Tittare");
    if (person.id===user.id) return row(person.name,role,el("span",tr("You","Du"),"chip"));
    const action = change(person.isAdmin ? tr("Make viewer","Gör till tittare") : tr("Make admin","Gör till administratör"),
      person.id,person.name,tr("This signs them out on all devices.","Personen loggas ut från alla enheter."),
      ()=>api("admin/users/"+person.id+"/role","PUT",{isAdmin:!person.isAdmin},signal));
    return row(person.name, role, action);
  }

  function device(item) {
    const label=item.name+" · "+(item.client || "Kinora");
    const action = item.current ? el("span",tr("This device","Den här enheten"),"chip")
      : change(tr("Sign out","Logga ut"),item.id,label,tr("This device will need to sign in again.","Enheten behöver logga in igen."),
        ()=>api("admin/sessions/"+item.id+"?userId="+item.userId+"&createdAt="+item.createdAt,"DELETE",undefined,signal));
    return row(label,new Date(item.lastUsedAt*1000).toLocaleString(),action);
  }

  let serial=0;
  let polling;
  async function refresh() {
    clearTimeout(polling);
    if (signal.aborted) return;
    const run=++serial;
    const read=path=>api(path,"GET",undefined,signal);
    try {
      const [report,users,playing] = await Promise.all([read("admin/status"),read("users"),read("playing")]);
      if (run!==serial || signal.aborted) return;
      live.textContent=tr("Online","Ansluten")+" · v"+report.version;
      live.classList.add("ready");
      meters.forEach(draw=>draw(report.metrics));
      transfers.textContent=tr("Transcoding","Omkodning")+" · "+report.transcodes+"   /   "+tr("Sent","Skickat")+" · "+size(report.metrics.sentBytes);
      const casts=report.casts.map(c=>({...c,cast:true,user:users.find(p=>p.id===c.userId)?.name}));
      updateActivity([...casts,...playing],p=>{
        const state=p.paused ? tr("Paused","Pausad") : p.buffering ? tr("Buffering","Buffrar") : tr("Playing","Spelas");
        if (p.cast) return row("Chromecast",p.user+" · "+state,change(tr("Stop","Stoppa"),p.id,p.user+" · Chromecast",
          tr("End playback on the TV?","Avsluta uppspelningen på tv:n?"),()=>api("admin/cast/"+encodeURIComponent(p.id),"DELETE",undefined,signal)));
        return row(p.title,p.user+" · "+(p.client || "Kinora"),el("span",p.transcoding ? "HLS" : tr("Direct","Direkt"),"chip"));
      },tr("No active playback.","Ingen aktiv uppspelning."));
      updatePeople(users.filter(p=>p.hasPassword),account);
      updateDevices(report.devices,device);
      active.textContent=report.encoder;
      const b=report.backups;
      save.disabled=b.running;
      last.textContent=b.running ? tr("Backing up…","Kopierar…")
        : b.failed ? tr("Backup failed. Check the server log.","Säkerhetskopieringen misslyckades. Kontrollera serverloggen.")
        : b.last ? tr("Last copy","Senaste kopian")+" · "+new Date(b.last).toLocaleString()
        : tr("No backups yet.","Inga säkerhetskopior ännu.");
      schedule.textContent=(b.hours ? tr("Interval","Intervall")+" · "+b.hours+" h" : tr("Manual","Manuell"))+" · "+b.count+" / "+b.keep+" "+tr("retained","sparade");
    } catch (e) {
      if (!signal.aborted && run===serial) {
        live.classList.remove("ready");
        live.textContent=tr("Reconnecting…","Återansluter…");
        notice(e.message);
      }
    } finally {
      if (!signal.aborted && run===serial) polling=setTimeout(refresh,document.hidden ? 30000 : 4000);
    }
  }
  refresh();
  return ()=>{ controller.abort(); clearTimeout(polling); };
}

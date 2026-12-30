import { api, button, el, notice, tr } from "./app.js";
import { player } from "./player.js";
import { joinRoom, leaveRoom } from "./rooms.js";

const containers = new Set(["show","season","artist","album"]);
const pageSize = 30;

function heading(item) {
  if (item.kind !== "episode") return item.title;
  const number = n => String(n ?? 0).padStart(2, "0");
  return [item.parentTitle, "S" + number(item.seasonNumber) + "E" + number(item.episodeNumber), item.title].filter(Boolean).join(" · ");
}

function clock(ms) {
  const seconds = Math.floor(ms / 1000);
  const parts = [Math.floor(seconds / 60) % 60, seconds % 60];
  if (seconds >= 3600) parts.unshift(Math.floor(seconds / 3600));
  return parts.map((value,i) => i ? String(value).padStart(2,"0") : value).join(":");
}

export function library(view) {
  let screen, timer, playerClose, depth = [], generation = 0;
  let closed = false, focus, scroll = 0;
  const catalog = el("section", undefined, "shelves");
  const cinema = el("section", undefined, "cinema");
  cinema.hidden = true;
  view.append(catalog, cinema);
  const title = el("div", undefined, "heading");
  const search = el("input");
  Object.assign(search, { type:"search", maxLength:200, placeholder:tr("Search the library", "Sök i biblioteket") });
  search.setAttribute("aria-label", search.placeholder);
  const filter = el("select");
  filter.setAttribute("aria-label", tr("Library", "Bibliotek"));
  filter.add(new Option(tr("All libraries","Alla bibliotek"),""));
  const controls = el("div", undefined, "library-tools");
  controls.append(search, filter);
  const join = el("form", undefined, "join-room panel");
  join.hidden = true;
  const code = el("input");
  Object.assign(code, { required:true, maxLength:14, placeholder:"ABCDE FGHJK", autocomplete:"off", spellcheck:false, autocapitalize:"characters" });
  const caption = el("label", tr("Room code","Rumskod"));
  caption.append(code);
  const submit = el("button", tr("Join","Anslut"), "primary");
  join.append(caption, submit);
  const toggle = button(tr("Join a room","Gå med i ett rum"), () => {
    join.hidden = !join.hidden;
    toggle.setAttribute("aria-expanded", String(!join.hidden));
    if (!join.hidden) code.focus();
  });
  toggle.setAttribute("aria-expanded", "false");
  join.onsubmit = async e => {
    e.preventDefault();
    if (submit.disabled || closed) return;
    submit.disabled = true;
    try {
      const room = await joinRoom(code.value);
      if (closed || playerClose) { leaveRoom(room.tag); return; }
      code.value = "";
      join.hidden = true;
      toggle.setAttribute("aria-expanded", "false");
      start(room.item, toggle, room);
    } catch (e) { if (!closed) notice(e.message); }
    finally { submit.disabled = false; }
  };
  title.append(el("h1", tr("Library","Bibliotek")), toggle);
  const results = el("div");
  catalog.append(title, join, controls, results);
  const resources = new Set();
  const observer = new IntersectionObserver(rows => {
    for (const { target, isIntersecting } of rows) {
      if (!isIntersecting) continue;
      observer.unobserve(target);
      const path = "items/" + target.dataset.id + "/image/" + target.dataset.image;
      api(path,"GET",undefined,screen.signal,true).then(blob => {
        if (!target.isConnected || closed || !blob.type.startsWith("image/")) return;
        const url = URL.createObjectURL(blob);
        resources.add(url);
        const image = el("img");
        image.alt = "";
        image.decoding = "async";
        image.src = url;
        target.append(image);
      }).catch(() => {}); // The title and fallback artwork remain usable offline.
    }
  }, { rootMargin:"240px" });

  function dispose() {
    screen?.abort();
    observer.disconnect();
    for (const url of resources) URL.revokeObjectURL(url);
    resources.clear();
  }

  function start(id, from, room) {
    focus = from;
    scroll = window.scrollY;
    catalog.hidden = true;
    cinema.hidden = false;
    window.scrollTo(0,0);
    playerClose = player(cinema, id, room, async () => {
      const close = playerClose;
      playerClose = undefined;
      await close?.();
      if (closed) return;
      cinema.hidden = true;
      catalog.hidden = false;
      const key = focus?.dataset.id;
      const pages = Math.ceil(results.querySelectorAll(".grid .cover").length / pageSize);
      await refresh(Math.max(1,pages));
      if (closed || playerClose) return;
      const next = key ? results.querySelector('[data-id="' + key + '"].cover') : toggle;
      (next ?? search).focus({preventScroll:true});
      window.scrollTo(0,scroll);
    });
  }

  function card(item, wide) {
    const box = button("", b => {
      if (containers.has(item.kind)) {
        depth.push(item);
        refresh();
      } else start(item.id, b);
    }, "cover");
    box.dataset.id = item.id;
    // Let the visible title and metadata name the button together. The
    // decorative initials, poster and check mark stay out of its name.
    if (item.watched && !item.positionMs) box.setAttribute("aria-description", tr("Watched","Sett"));
    const cover = el("span",undefined,"art");
    cover.setAttribute("aria-hidden","true");
    cover.append(el("span", item.title.slice(0,2).toLocaleUpperCase()));
    cover.dataset.id = item.id;
    cover.dataset.image = wide && item.backdrop ? "backdrop" : item.poster ? "poster" : item.backdrop ? "backdrop" : "";
    if (cover.dataset.image) observer.observe(cover);
    if (item.positionMs && item.runtimeMs) {
      const progress = el("progress");
      progress.max = item.runtimeMs;
      progress.value = item.positionMs;
      cover.append(progress);
    } else if (item.watched) cover.append(el("strong","✓","seen"));
    const title = heading(item);
    const year = item.year && !title.includes(String(item.year)) ? item.year : null;
    const time = !item.runtimeMs ? null : item.positionMs
      ? clock(item.positionMs) + " / " + clock(item.runtimeMs)
      : Math.ceil(item.runtimeMs / 60000) + " min";
    const type = {
      movie:tr("Movie","Film"), episode:tr("Episode","Avsnitt"), show:tr("TV show","Serie"),
      season:tr("Season","Säsong"), track:tr("Song","Låt"), album:tr("Album","Album"),
    }[item.kind];
    const meta = [type,year,time].filter(Boolean).join(" · ");
    box.append(cover, el("strong",title), el("small",meta));
    if (item.missing) { box.disabled = true; box.append(el("small",tr("File missing","Filen saknas"))); }
    return box;
  }

  async function refresh(pages = 1) {
    dispose();
    clearTimeout(timer);
    const turn = ++generation;
    screen = new AbortController();
    const { signal } = screen;
    const parent = depth.at(-1);
    const term = search.value.trim();
    const top = !parent && !term && !filter.value;
    const query = parent ? { parentId:parent.id,sort:"number" } : {
      search:term || undefined, libraryId:Number(filter.value) || undefined,
      kinds:term ? ["movie","episode","show","album","track","video"] : ["movie","show","album","video"],
      sort:term ? "title" : "added", descending:!term
    };
    const recent = el("section"), next = el("section"), all = el("section");
    const label = el("div",undefined,"heading");
    if (parent) label.append(button("← " + tr("Back","Tillbaka"), () => { depth.pop(); refresh(); }));
    label.append(el("h2",parent?.title ?? (term ? tr("Results","Träffar") : tr("Recently added","Senast tillagt"))));
    const grid = el("div",undefined,"grid");
    let offset = 0;
    const more = button(tr("Load more","Visa fler"),() => load());
    more.hidden = true;
    const info = el("p",tr("Loading…","Hämtar…"));
    info.setAttribute("role","status");
    all.append(label, grid, more, info);
    results.replaceChildren(recent,next,all);
    async function shelf(node,endpoint,name) {
      if (!top) return;
      const items = await api("items/" + endpoint + "?limit=12","GET",undefined,signal);
      if (!items.length || turn !== generation) return;
      const rail = el("div",undefined,"rail");
      rail.append(...items.map(item => card(item,true)));
      node.append(el("h2",name),rail);
    }
    async function load() {
      const rows = await api("items/query","POST",{ ...query,limit:pageSize,offset },signal);
      if (turn !== generation) return;
      grid.append(...rows.map(item => card(item,false)));
      offset += rows.length;
      more.hidden = rows.length < pageSize;
      info.textContent = offset ? "" : tr("No matches. Check the library or try another search.","Inga träffar. Kontrollera biblioteket eller prova en annan sökning.");
    }
    try {
      await Promise.all([load(),
        shelf(recent,"continue",tr("Continue watching","Fortsätt titta")),
        shelf(next,"next-up",tr("Next up","Nästa avsnitt"))]);
      for (let n=1; n<pages && !more.hidden && !signal.aborted; n++) await load();
    } catch (e) { if (!signal.aborted) { info.textContent = e.message; more.hidden = false; } }
  }

  search.oninput = () => {
    depth = [];
    clearTimeout(timer);
    timer = setTimeout(refresh,230);
  };
  filter.onchange = () => { depth = []; refresh(); };
  api("libraries").then(rows => {
    if (!closed) for (const row of rows) filter.add(new Option(row.name,String(row.id)));
  }).catch(e => { if (!closed) notice(e.message); });
  refresh();
  return () => { closed = true; clearTimeout(timer); dispose(); return playerClose?.(); };
}

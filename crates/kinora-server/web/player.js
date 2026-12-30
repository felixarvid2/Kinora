import { api, button, el, notice, tr } from "./app.js";
import { together } from "./rooms.js";

function trackName(track) {
  let language;
  if (track.language && track.language !== "und") {
    try {
      language = new Intl.DisplayNames([document.documentElement.lang], { type:"language" })
        .of(Intl.getCanonicalLocales(track.language)[0]);
    } catch { language=track.language; }
  }
  const parts = [language, track.title, track.codec?.toUpperCase(),
    track.channels ? track.channels + " ch" : "", track.forced ? tr("Forced","Tvingad") : ""];
  return [...new Set(parts.filter(Boolean))].join(" · ") || tr("Track ","Spår ") + track.index;
}

function selector(panel,label) {
  const box = el("label",label);
  const control = el("select");
  box.append(control);
  panel.append(box);
  return control;
}

function tracks(control, choices, first) {
  const selected = control.value;
  control.replaceChildren(new Option(first,""));
  for (const track of choices) control.add(new Option(trackName(track),String(track.index)));
  if (choices.some(t => String(t.index) === selected)) control.value = selected;
  control.parentElement.hidden = !choices.length;
}

const release = id => api("web/" + id,"DELETE").catch(() => {});

export function player(view, item, joined, back) {
  const video = el("video");
  Object.assign(video,{ playsInline:true,controls:true,preload:"auto" });
  const title = el("h1", tr("Opening…","Öppnar…"));
  const text = el("p",undefined,"player-info");
  const controls = el("fieldset",undefined,"player-controls");
  const quality = selector(controls,tr("Quality","Kvalitet"));
  quality.add(new Option(tr("Automatic","Automatisk"),"auto"));
  quality.add(new Option(tr("Original","Original"),"original"));
  quality.add(new Option(tr("Server · adaptive","Server · automatisk"),"server"));
  quality.add(new Option(tr("Server · 480p","Server · 480p"),"low"));
  const audio = selector(controls,tr("Audio","Ljud"));
  const subtitle = selector(controls,tr("Subtitles","Undertexter"));
  const exit = button("← " + tr("Back to library","Tillbaka till biblioteket"),back,"quiet");
  const mode = el("small",undefined,"chip");
  const head = el("div",undefined,"heading");
  head.append(exit,mode);
  const status = el("p",tr("Preparing video…","Förbereder videon…"),"player-status");
  status.setAttribute("role","status");
  const panel = el("section",undefined,"room panel");
  const copyright = el("a","HLS.js · Apache 2.0");
  copyright.href = "/web/hls.LICENSE.txt";
  copyright.target = "_blank";
  copyright.rel = "noopener";
  copyright.hidden = true;
  view.replaceChildren(head,video,status,title,text,controls,panel,copyright);
  const room = together(panel,video,item,joined);
  exit.focus({preventScroll:true});

  let session, hls, ended = false, closed = false, ready = false, generation = 0;
  let progress = Promise.resolve(), lastSaved = -1;
  let playback = new AbortController();
  const report = finished => {
    if (!ready || closed || ended || !Number.isFinite(video.currentTime)) return progress;
    const positionMs = Math.round(video.currentTime*1000);
    if (!finished && (positionMs === lastSaved || (!positionMs && lastSaved < 0))) return progress;
    lastSaved = positionMs;
    ended = finished;
    const durationMs = Number.isFinite(video.duration) ? Math.round(video.duration*1000) : session.durationMs;
    const data = {positionMs,durationMs,finished};
    progress = progress.then(() => api("items/" + item + "/progress","POST",data)).catch(() => {
      lastSaved = -1;
      if (!closed) notice(tr("Could not save your position.","Det gick inte att spara positionen."));
    });
    return progress;
  };
  const timer = setInterval(() => { if (!video.paused) report(false); },10000);
  const flush = () => { if (document.hidden) report(video.ended); };
  document.addEventListener("visibilitychange",flush);
  video.addEventListener("pause",() => { if (!video.ended) report(false); });
  video.addEventListener("seeked",() => report(false));
  video.addEventListener("ended",() => report(true));
  video.addEventListener("play",() => { if (ended) { ended=false; lastSaved=-1; } });

  function clearSource() {
    playback.abort();
    playback = new AbortController();
    ready = false;
    hls?.destroy();
    hls = null;
    video.pause();
    video.removeAttribute("src");
    video.replaceChildren();
    video.load();
  }

  let requested = 0, shouldPlay = true;
  async function playSource(position, autoplay, forceServer = false) {
    const turn = ++generation;
    const target = requested = Math.max(0,position);
    shouldPlay = autoplay;
    controls.disabled = true;
    room.prepare(target);
    clearSource();
    const {signal} = playback;
    const root = "/web-play/" + session.play + "/";
    const direct = !!video.canPlayType(session.type) && !["hevc","vc1","mpeg2video","mpeg4"].includes(session.video);
    const convert = session.convert && (forceServer || session.burn || audio.value !== "" ||
      ["server","low"].includes(quality.value) || (quality.value === "auto" && !direct));
    const fallback = !convert && quality.value === "auto" && session.convert;
    let failed = false;
    function failure() {
      if (closed || turn !== generation || failed) return;
      failed = true;
      if (fallback) {
        const resume = ready ? video.currentTime : target;
        const play = ready ? !video.paused : autoplay;
        void playSource(resume,play,true);
      } else {
        controls.disabled = false;
        status.textContent = convert
          ? tr("Server conversion stopped. Try original quality or check the server encoder.","Serverns konvertering avbröts. Prova originalkvalitet eller kontrollera serverns kodare.")
          : tr("Cannot play this file. Check media cookies and try server conversion.","Filen kan inte spelas. Kontrollera kakor för media och prova serverkonvertering.");
      }
    }
    const caption = subtitle.value && session.subtitles.find(t => String(t.index) === subtitle.value);
    if (caption && !session.burn) {
      const track = el("track");
      Object.assign(track,{ kind:"subtitles",label:trackName(caption),srclang:caption.language || "und",
        src:root+"captions.vtt",default:true });
      track.addEventListener("error",() => {
        if (!signal.aborted) notice(tr("Subtitles unavailable. Try another track.","Undertexten kunde inte läsas. Prova ett annat spår."));
      },{signal});
      video.append(track);
      track.track.mode = "showing";
    }
    // Let HLS.js reattach to recover once. Some browsers also surface an
    // element error without a corresponding fatal HLS.js event.
    video.addEventListener("error",() => {
      if (!hls) failure();
      else setTimeout(() => { if (!signal.aborted && video.error) failure(); },2000);
    },{signal});
    video.addEventListener("loadedmetadata",() => {
      if (failed || signal.aborted) return;
      if (target > 0 && target < video.duration && Math.abs(video.currentTime-target)>0.1) video.currentTime = target;
      ready = true;
      controls.disabled = false;
      status.textContent = "";
      room.ready();
      if (autoplay && !room.guest()) {
        video.play().catch(e => {
          if (!signal.aborted && e.name!=="AbortError") status.textContent=tr("Press play to start.","Tryck på spela för att starta.");
        });
      }
    },{signal,once:true});
    video.addEventListener("playing",() => { if (!failed) status.textContent=""; },{signal});
    mode.textContent = convert ? tr("Server conversion","Serverkonvertering") : tr("Direct play","Direktuppspelning");
    status.textContent = tr("Preparing video…","Förbereder videon…");
    if (!convert) {
      video.src = root + "original";
      return;
    }
    const url = root + (quality.value === "low" ? "low.m3u8" : "master.m3u8");
    try {
      // Some browsers advertise native HLS but always fetch the opening
      // segments before seeking. On MSE start at the requested fragment.
      await import("./hls.light.min.js");
      if (signal.aborted) return;
      if (!window.Hls?.isSupported()) {
        if (video.canPlayType("application/vnd.apple.mpegurl")) video.src = url;
        else failure();
        return;
      }
      copyright.hidden = false;
      const engine = hls = new window.Hls({
        enableWorker:false, startPosition:target, maxBufferLength:22,
        maxMaxBufferLength:35, backBufferLength:18, capLevelToPlayerSize:true
      });
      let recovered=false;
      engine.on(window.Hls.Events.ERROR,(_,error) => {
        if (signal.aborted || !error.fatal) return;
        if (!recovered && error.type === window.Hls.ErrorTypes.MEDIA_ERROR) {
          recovered=true;
          engine.recoverMediaError();
        } else failure();
      });
      engine.loadSource(url);
      engine.attachMedia(video);
    } catch { failure(); }
  }

  async function prepare() {
    const turn = ++generation;
    const previous = session;
    controls.disabled = true;
    try {
      const next = await api("items/" + item + "/web","POST",{
        audio:audio.value === "" ? null : Number(audio.value),
        subtitle:subtitle.value === "" ? null : Number(subtitle.value)
      });
      if (closed || turn !== generation) { release(next.play); return; }
      // The old file may keep playing while the server prepares the grant.
      // Read the clock and pause state at the actual handoff.
      const position = ready ? video.currentTime : previous ? requested : undefined;
      const autoplay = ready ? !video.paused : shouldPlay;
      session = next;
      title.textContent = [next.item.parentTitle,next.item.title].filter(Boolean).join(" · ");
      video.setAttribute("aria-label",title.textContent);
      const year = next.item.year && !next.item.title.includes(String(next.item.year)) ? next.item.year : null;
      text.textContent = [year,next.item.overview].filter(Boolean).join(" · ");
      tracks(audio,next.convert ? next.audio : [],tr("Default","Standard"));
      tracks(subtitle,next.subtitles,tr("Off","Av"));
      quality.parentElement.hidden = !next.convert;
      if ((audio.value !== "" || next.burn) && quality.value === "original") quality.value = "server";
      const start = position ?? (joined?.positionMs ?? next.positionMs ?? 0)/1000;
      void playSource(start,autoplay);
      if (previous) release(previous.play);
    } catch (e) {
      if (closed || turn !== generation) return;
      controls.disabled = false;
      status.textContent = e.message;
    }
  }

  quality.onchange = () => {
    if (quality.value === "original") {
      audio.value = "";
      if (session?.burn) subtitle.value = "";
    }
    prepare();
  };
  audio.onchange = subtitle.onchange = prepare;
  prepare();
  return async () => {
    if (closed) return;
    const saved = report(video.ended);
    closed = true;
    generation++;
    clearInterval(timer);
    document.removeEventListener("visibilitychange",flush);
    room.close();
    clearSource();
    const released = session && release(session.play);
    view.replaceChildren();
    await Promise.race([Promise.all([saved,released]),new Promise(resolve => setTimeout(resolve,2000))]);
  };
}

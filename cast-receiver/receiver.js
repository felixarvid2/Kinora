// Standalone Google Cast Web Receiver. No cookies, storage, analytics or
// network lookups for the source. CAF plays the sender's bounded relay.
(function () {
  "use strict";
  const ns = "urn:x-cast:app.kinora.playback.v1";
  const byId = id => document.getElementById(id);
  const film = byId("film"), cover = byId("cover"), image = byId("image");
  const controls = byId("controls"), tracks = byId("tracks"), skip = byId("skip");
  const panel = byId("panel"), items = byId("items"), notice = byId("notice");
  if (!window.cast || !window.cast.framework) {
    byId("status").textContent = "Google Cast is unavailable";
    return;
  }
  const caf = window.cast.framework;
  const context = caf.CastReceiverContext.getInstance();
  const player = context.getPlayerManager();
  const events = caf.events.EventType;
  const messages = caf.messages.MessageType;
  const options = new caf.CastReceiverOptions();
  options.mediaElement = film;
  options.useShakaForHls = true;
  options.customNamespaces = { [ns]: caf.system.MessageType.JSON };

  let hello, current, jump, pending, noticeTimer, hideTimer;
  const label = (en, sv) => current && current.swedish ? sv : en;
  function send(sender, data) {
    // When the sender sleeps the media can keep playing. The next HELLO
    // reconnects the controls without reloading or replacing the film.
    try { context.sendCustomMessage(ns, sender, data); } catch (_) { return false; }
    return true;
  }
  function displayHeight() {
    try {
      if (context.canDisplayType("video/mp4", "hvc1.1.6.L153.B0", 3840, 2160, 30)) return 2160;
      if (!context.canDisplayType("video/mp4", "avc1.640028", 1920, 1080, 30)) return 720;
    } catch (_) { /* Older receivers can omit the extended capability check. */ }
    return 1080;
  }
  function downlink() {
    const mbps = (navigator.connection || {}).downlink;
    return mbps > 0 ? Math.min(100000, Math.round(1000 * mbps)) : 0;
  }
  context.addCustomMessageListener(ns, event => {
    const data = event.data || {};
    const sender = event.senderId;
    if (!sender || data.type !== "HELLO" || data.version !== 1 || !/^[a-f0-9]{32}$/.test(data.nonce)) return;
    hello = { sender, nonce: data.nonce, height: displayHeight(), kbps: downlink() };
    if (current && current.nonce === data.nonce) current.sender = sender;
    send(sender, { type: "READY", version: 1, nonce: hello.nonce, height: hello.height, kbps: hello.kbps });
  });

  function trustedArtwork(src) {
    return typeof src === "string" && src.length <= 512 &&
      /^https:\/\/(?:images\.metahub\.space\/(?:poster|background|episode)\/[\w./-]+\.jpg|image\.tmdb\.org\/t\/p\/[\w./-]+\.jpg|archive\.org\/services\/img\/[\w.-]+)$/.test(src);
  }
  function relayMedia(src) {
    try {
      const url = new URL(src);
      return /^https?:$/.test(url.protocol) && !url.username && !url.password && !url.hash &&
        (!url.search || /^\?load=\d+$/.test(url.search)) &&
        (/^\/[a-f0-9]{32}\/(master\.m3u8|video)$/.test(url.pathname)
         || /\/api\/cast\/[a-zA-Z0-9_-]{43}\/master\.m3u8$/.test(url.pathname));
    } catch (_) { return false; }
  }
  function dismiss() {
    clearTimeout(hideTimer);
    panel.hidden = controls.hidden = tracks.hidden = skip.hidden = true;
    items.textContent = "";
    jump = null;
  }
  function finish() {
    current = null;
    clearTimeout(pending);
    clearTimeout(noticeTimer);
    pending = null;
    dismiss();
    notice.hidden = true;
    image.removeAttribute("src");
    image.hidden = true;
    cover.classList.remove("loading");
    byId("title").textContent = "";
    byId("status").textContent = document.documentElement.lang === "sv" ? "Redo att casta" : "Ready to cast";
    cover.hidden = false;
  }
  image.onerror = () => { image.hidden = true; };
  player.setMessageInterceptor(messages.LOAD, request => {
    const media = request.media || {};
    const data = (media.customData || {}).kinora || {};
    if (!hello || data.nonce !== hello.nonce || data.version !== 1 ||
        (request.senderId && request.senderId !== hello.sender) || !relayMedia(media.contentId)) return null;
    finish();
    current = {
      nonce: hello.nonce, sender: hello.sender, kbps: hello.kbps, height: hello.height,
      offset: Number.isFinite(data.offset) && data.offset > 0 ? Math.min(data.offset, 86400) : 0,
      swedish: data.swedish === true,
      tracks: Array.isArray(data.tracks) ? data.tracks.slice(0, 64).filter(t =>
        t && Number.isSafeInteger(t.id) && t.id > 0 && typeof t.audio === "boolean") : [],
      jumps: Array.isArray(data.jumps) ? data.jumps.slice(0, 2).filter(j =>
        j && (j.kind === "intro" || j.kind === "credits") && j.start >= 0 && j.end > j.start && j.end <= 86400) : [],
    };
    document.documentElement.lang = current.swedish ? "sv" : "en";
    const meta = media.metadata || {};
    const photo = (meta.images || [])[0];
    if (photo && trustedArtwork(photo.url)) {
      image.src = photo.url;
      image.hidden = false;
    }
    byId("title").textContent = String(meta.title || "Kinora").slice(0, 300);
    byId("status").textContent = label("Loading video…", "Laddar video…");
    tracks.textContent = byId("heading").textContent = label("Audio and subtitles", "Ljud och undertexter");
    cover.classList.add("loading");
    return request;
  });
  // CAF merges shakaConfig with its own HLS defaults. Keep ABR enabled
  // for the server ladder. The initial estimate is only a network hint.
  player.setMediaPlaybackInfoHandler((request, config) => {
    if (!current) return config;
    const slow = current.kbps > 0 && current.kbps <= 5500;
    const rate = Math.max(550000, Math.min(16000000, (current.kbps || 5500) * 750));
    config.autoResumeDuration = slow ? 5 : 2;
    config.shakaConfig = {
      abr: { enabled: true, defaultBandwidthEstimate: rate, restrictions: { maxHeight: current.height } },
      streaming: { bufferingGoal: slow ? 36 : 20, rebufferingGoal: slow ? 5 : 2 },
    };
    return config;
  });

function message(text) {
    clearTimeout(noticeTimer);
    notice.textContent = text;
    notice.hidden = false;
    noticeTimer = setTimeout(() => { notice.hidden = true; }, 3500);
  }
  function command(action) {
    if (!current || pending) return;
    if (!send(current.sender, Object.assign({nonce:current.nonce}, action))) {
      message(label("Reconnect Kinora to use these controls", "Anslut Kinora igen för att använda knapparna"));
      return;
    }
    dismiss();
    const track = action.type === "TRACK";
    message(track ? label("Switching track…", "Byter spår…") : label("Skipping…", "Hoppar framåt…"));
    pending = setTimeout(() => {
      pending = null;
      if (track) message(label("Check the track in Kinora", "Kontrollera spåret i Kinora"));
      update();
    }, track ? 12000 : 2500);
  }
  function language(code) {
    try {
      if (code && code !== "und" && Intl.DisplayNames) {
        const name = new Intl.DisplayNames([document.documentElement.lang], {type:"language",fallback:"none"}).of(code);
        if (name) return name;
      }
    } catch (_) { /* Regional codes can be absent on older receivers. */ }
    if (code === "sv") return label("Swedish", "Svenska");
    if (code === "en") return label("English", "Engelska");
    return label("Unknown language", "Okänt språk");
  }
  function update() {
    if (!current || pending || !cover.hidden || !panel.hidden) return;
    const time = player.getCurrentTimeSec() + current.offset;
    const active = current.jumps.find(j => j.start <= time && time < j.end - 0.5);
    if (jump !== active) {
      jump = active;
      skip.hidden = !jump;
      if (jump) skip.textContent = jump.kind === "intro" ? label("Skip intro", "Hoppa över intro")
        : label("Skip credits", "Hoppa över eftertexter");
    }
    controls.hidden = tracks.hidden && skip.hidden;
  }
  function showControls() {
    if (!current || pending || !panel.hidden || !cover.hidden) return;
    tracks.hidden = !current.tracks.length;
    update();
    if (controls.hidden) return;
    (skip.hidden ? tracks : skip).focus();
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => { tracks.hidden = true; update(); }, 4200);
  }
  function closePanel() {
    dismiss();
    showControls();
  }
  function button(title, selected, action) {
    const node = document.createElement("button");
    node.textContent = title;
    if (selected !== null) node.setAttribute("aria-pressed", String(selected));
    node.onclick = action;
    items.appendChild(node);
  }
  function openTracks() {
    if (!current || pending) return;
    dismiss();
    panel.hidden = false;
    for (const audio of [true, false]) {
      const group = current.tracks.filter(t => t.audio === audio);
      if (!group.length) continue;
      const title = document.createElement("h3");
      title.textContent = audio ? label("Audio", "Ljud") : label("Subtitles", "Undertexter");
      items.appendChild(title);
      const choose = (id, selected) => selected ? closePanel() : command({type:"TRACK", audio, id});
      if (!audio) {
        const off = !group.some(t => t.selected);
        button(label("Off", "Av"), off, () => choose(null, off));
      }
      group.forEach((track, i) => {
        const name = [language(track.language), "#" + (i + 1), track.hearingImpaired && "SDH",
          track.forced && label("Forced","Tvingad")].filter(Boolean).join(" · ");
        button(name, !!track.selected, () => choose(track.id, track.selected));
      });
    }
    button(label("Close", "Stäng"), null, closePanel);
    (items.querySelector("button[aria-pressed=true]") || items.querySelector("button")).focus();
  }
  skip.onclick = () => { if (jump) command({type:"SKIP", kind:jump.kind}); };
  tracks.onclick = openTracks;
  document.addEventListener("keydown", event => {
    if (!current || !cover.hidden || pending) return;
    const key = event.key;
    if (key === "Escape" || key === "Backspace" || key === "GoBack" || event.keyCode === 461) {
      if (!panel.hidden) closePanel();
      else if (!tracks.hidden) dismiss();
      else return;
    } else if (key === "Enter" || event.keyCode === 23) {
      if (event.repeat) { event.preventDefault(); return; }
      if (!panel.hidden || (!tracks.hidden && document.activeElement === tracks)) document.activeElement.click();
      else if (jump) skip.click();
      else { showControls(); if (controls.hidden) return; }
    } else if (/^Arrow(Up|Down|Left|Right)$/.test(key)) {
      if (panel.hidden && tracks.hidden) { showControls(); if (controls.hidden) return; }
      else {
        const buttons = Array.from((panel.hidden ? controls : items).querySelectorAll("button:not([hidden])"));
        if (!buttons.length) return;
        const direction = key === "ArrowDown" || key === "ArrowRight" ? 1 : -1;
        const next = buttons.indexOf(document.activeElement) + direction;
        buttons[Math.max(0, Math.min(next, buttons.length - 1))].focus();
      }
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }, true);
  film.addEventListener("click", showControls);
  function ready() {
    if (!current) return;
    cover.hidden = true;
    cover.classList.remove("loading");
    notice.hidden = true;
    update();
  }
  player.addEventListener(events.PLAYER_LOAD_COMPLETE, () => { ready(); showControls(); });
  player.addEventListener(events.PLAYING, ready);
  player.addEventListener(events.PAUSE, showControls);
  player.addEventListener(events.BUFFERING, e => {
    if (e.isBuffering && cover.hidden && !pending) message(label("Buffering…", "Buffrar…"));
  });
  player.addEventListener(events.MEDIA_FINISHED, finish);
  player.addEventListener(events.ERROR, () => {
    dismiss();
    cover.hidden = false;
    cover.classList.remove("loading");
    byId("status").textContent = label("Check playback in Kinora", "Kontrollera uppspelningen i Kinora");
  });
  setInterval(update, 350);
  setInterval(() => {
    if (!current || !cover.hidden || pending || !film.buffered.length) return;
    const ranges = film.buffered;
    const time = film.currentTime;
    let seconds = 0;
    for (let i=0; i<ranges.length; i++) {
      if (ranges.start(i) <= time + 0.1 && ranges.end(i) >= time) seconds = ranges.end(i) - time;
    }
    send(current.sender, { type:"BUFFER", nonce:current.nonce, seconds:Math.min(180,seconds) });
  }, 2000);
  context.start(options);
})();

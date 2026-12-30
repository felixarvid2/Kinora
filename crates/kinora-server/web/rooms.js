import { api, button, el, notice, tr } from "./app.js";

const send = data => api("me/room", "POST", data, AbortSignal.timeout(6000));
export const joinRoom = code => send({action:"join",code});
export const leaveRoom = tag => send({action:"leave",tag}).catch(() => {});

// Only the host controls the shared clock. Guests choose their own language,
// captions, volume and quality. Each player reports its own account's progress.
export function together(panel, video, item, joined) {
  let room = joined, sequence = 0, closed = false, loading = true;
  let polling = false, immediate = false, timer, failures = 0;
  let needsGesture = false, holdAt = 0;
  const start = button(tr("Watch together","Titta tillsammans"), async () => {
    const reply = await send({action:"open",item,...clock()});
    if (closed) { leaveRoom(reply.tag); return; }
    room = reply;
    sequence = room.sequence;
    display();
    tick();
  }, "primary");
  const stop = button("", () => end(false));
  const allow = button(tr("Start playback","Starta uppspelning"), async () => {
    await video.play();
    needsGesture = false;
    allow.hidden = true;
  }, "primary");
  const status = el("p",undefined,"status"), code=el("strong",undefined,"room-code");
  const details = el("div");
  details.append(code,status);
  panel.append(details, start, allow, stop);

  function clock() {
    // Removing a source resets the media element to 0 while a replacement
    // stream is loading. Keep guests paused at the scene the host left.
    return { positionMs:Math.round((loading ? holdAt : video.currentTime)*1000),
      playing:!loading && !video.paused && !video.seeking && video.readyState>=3,
      rate:Math.min(4,Math.max(0.25,video.playbackRate)) };
  }

  function display() {
    start.hidden = !!room;
    start.disabled = loading;
    stop.hidden = !room;
    code.hidden = !room?.code;
    code.textContent = room?.code ? room.code.slice(0,5) + " " + room.code.slice(5) : "";
    allow.hidden = !needsGesture;
    stop.textContent = room?.host ? tr("End room","Avsluta rummet") : tr("Leave room","Lämna rummet");
    if (!room) {
      status.textContent = tr("Invite others signed in on this server.", "Bjud in andra som är inloggade på servern.");
      return;
    }
    const message = room.waiting ? tr("Waiting for the host","Väntar på värden")
      : room.host ? tr("Share this room code","Dela rumskoden")
      : tr("Following the host","Följer värdens uppspelning");
    status.textContent = message + " · " + room.viewers + tr(" watching"," tittare");
  }

  function follow(delay) {
    if (loading || !room || room.host || video.readyState < 1) return;
    const goal = room.positionMs/1000 + (room.playing ? delay * room.rate : 0);
    const drift = goal-video.currentTime;
    if (!room.playing) {
      video.pause();
      if (Math.abs(drift)>0.07 && !video.seeking) video.currentTime = goal;
      needsGesture = false;
      return;
    }
    if (Math.abs(drift)>0.75 && !video.seeking) video.currentTime = goal;
    const nudge = Math.abs(drift)>0.12 && Math.abs(drift)<=0.75 ? Math.sign(drift)*0.045 : 0;
    const speed = Math.min(4,Math.max(0.25,room.rate+nudge));
    if (Math.abs(video.playbackRate-speed)>0.001) video.playbackRate = speed;
    if (video.paused && !needsGesture && !video.ended) {
      video.play().catch(e => {
        if (closed || !room?.playing || e.name==="AbortError") return;
        needsGesture = true;
        display();
      });
    }
  }

  async function tick() {
    if (!room || closed) return;
    if (polling) { immediate = true; return; }
    clearTimeout(timer);
    polling = true;
    const {tag,host} = room;
    const sentAt = performance.now();
    try {
      const result = await send(host ? { action:"tick",tag,sequence:++sequence,...clock() } : {action:"observe",tag});
      if (closed || room?.tag !== tag) return;
      room = result;
      failures = 0;
      follow(Math.min(0.35,(performance.now()-sentAt)/2000));
      display();
    } catch (e) {
      if (closed || room?.tag !== tag) return;
      status.textContent = tr("Reconnecting…","Återansluter…");
      if (!host) video.pause();
      if ([401,403,404].includes(e.status) || ++failures>=5) {
        end(true, e.status === 404);
        notice(tr("The viewing room closed.", "Visningsrummet stängdes."));
      }
    } finally {
      polling = false;
      if (room && !closed) timer = setTimeout(tick, immediate ? 0 : room.host ? 1200 : 700);
      immediate = false;
    }
  }

  function end(pause, gone = false) {
    clearTimeout(timer);
    const previous = room;
    room = null;
    if (previous) {
      if (pause) video.pause();
      if (!previous.host) video.playbackRate=1;
      if (!gone) leaveRoom(previous.tag);
    }
    needsGesture = false;
    display();
  }
  function changed() {
    if (room?.host) tick();
  }
  const events = ["playing","pause","waiting","seeking","seeked","ratechange","ended"];
  for (const event of events) video.addEventListener(event,changed);
  document.addEventListener("visibilitychange",tick);
  display();
  if (room) tick();
  return {
    prepare(position) { holdAt=position; loading=true; display(); changed(); },
    ready() { loading=false; follow(0); display(); changed(); },
    guest:() => room && !room.host,
    close() {
      closed = true;
      for (const event of events) video.removeEventListener(event,changed);
      document.removeEventListener("visibilitychange",tick);
      end(false);
    }
  };
}

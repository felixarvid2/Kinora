import { el, notice, tr } from "./app.js";

function unavailable() {
  notice(tr("Subtitles unavailable. Try another track.","Undertexten kunde inte läsas. Prova ett annat spår."));
}

export function captions(video, session, start, label, language, signal) {
  const root = "/web-play/" + session.play + "/captions";
  const size = session.captionWindowMs / 1000;
  const display = el("track");
  Object.assign(display,{kind:"subtitles",label,srclang:language || "und",default:true});

  if (!size) {
    display.src = root + ".vtt";
    display.addEventListener("error",unavailable,{signal});
  } else {
    // Use the browser's WebVTT parser for all parts so italics, line breaks
    // and positioning survive. Show a single track in the native controls.
    const last = Math.ceil(session.durationMs / session.captionWindowMs) - 1;
    const index = time => Math.min(last,Math.max(0,Math.floor(time/size)));
    const url = i => root + "-" + i + ".vtt";
    const first = index(start);
    display.src = url(first);
    const parser = el("video");
    const loaded = new Set();
    let pending = true, retry, failed = -1;
    function maintain() {
      if (signal.aborted || pending || !video.readyState || display.track.mode === "disabled") return;
      const at = index(video.currentTime);
      // Keep at most the previous, active and immediately following window.
      for (const i of loaded) {
        if (Math.abs(i-at) <= 1) continue;
        loaded.delete(i);
        for (const cue of [...(display.track.cues || [])]) {
          if (cue.endTime <= (at-1)*size || cue.startTime >= (at+2)*size) display.track.removeCue(cue);
        }
      }
      const next = loaded.has(at) ? at+1 : at;
      if (next > last || loaded.has(next)) return;
      if (next !== at && (video.paused || next*size - video.currentTime > size/2)) return;
      pending = true;
      const part = el("track");
      part.src = url(next);
      part.onload = () => {
        if (signal.aborted) return;
        // A cue can span several windows. Move each cue to the visible
        // track just once, without markup parsing or injecting page HTML.
        const existing = new Set(Array.from(display.track.cues || [],key));
        for (const cue of [...(part.track.cues || [])]) {
          if (!existing.has(key(cue))) display.track.addCue(cue);
        }
        part.remove();
        complete(next);
      };
      part.onerror = () => {
        part.remove();
        failure(next);
      };
      parser.replaceChildren(part);
      part.track.mode = "hidden";
    }
    function key(cue) {
      return [cue.startTime,cue.endTime,cue.line,cue.position,cue.text].join("|");
    }
    function complete(i) {
      loaded.add(i);
      pending = false;
      failed = -1;
      maintain();
    }
    function failure(i) {
      if (signal.aborted) return;
      if (failed === i) {
        unavailable();
        complete(i);
        return;
      }
      failed = i;
      retry = setTimeout(() => { pending = false; maintain(); },700);
    }
    signal.addEventListener("abort",() => {
      clearTimeout(retry);
      parser.replaceChildren();
    },{once:true});
    display.addEventListener("load",() => complete(first),{signal,once:true});
    display.addEventListener("error",() => failure(first),{signal,once:true});
    video.addEventListener("timeupdate",maintain,{signal});
    video.addEventListener("seeked",maintain,{signal});
    video.textTracks.addEventListener("change",maintain,{signal});
  }
  video.append(display);
  display.track.mode = "showing";
}

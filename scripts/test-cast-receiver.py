#!/usr/bin/env python3
"""Exercise the actual Kinora Web Receiver in Chromium with a local CAF fixture.

No network request leaves the test. The browser test covers the UI and
receiver callbacks. Cast V2 TLS, HLS and decoding are tested separately.
"""
import argparse
from contextlib import ExitStack
from pathlib import Path
import runpy
from tempfile import TemporaryDirectory
from playwright.sync_api import sync_playwright

serve = runpy.run_path("scripts/measure-home.py")["serve"]
sdk = "https://www.gstatic.com/cast/sdk/libs/caf_receiver/v3/cast_receiver_framework.js"
art = "https://images.metahub.space/poster/medium/tt1234567/img.jpg"
namespace = "urn:x-cast:app.kinora.playback.v1"
fixture = """
const mediaEvents = {}, actions = {}, events = new Proxy({}, {get: (_,key)=>key});
let time = 3;
window.replies = [];
window.cast = { framework: {
  CastReceiverOptions: class {},
  CastReceiverContext: { getInstance: () => ({
    getPlayerManager: () => ({
      addEventListener: (key, fn) => { mediaEvents[key]=fn; },
      setMessageInterceptor: (kind, fn) => { actions[kind]=fn; },
      setMediaPlaybackInfoHandler: fn => { window.info=fn; },
      getCurrentTimeSec: () => time,
    }),
    canDisplayType: (_mime, _codec, _w, h) => h<=1080,
    addCustomMessageListener: (ns, fn) => {window.receive=fn; window.ns=ns;},
    sendCustomMessage: (ns, sender, data) => replies.push({ns,sender,data}),
    start: options => { window.options=options; }
  }) },
  messages:{MessageType:events}, system:{MessageType:events},events:{EventType:events}
}};
Object.defineProperty(navigator,'connection',{value:{downlink:3.2}});
"""
backdrop = """<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="900">
<linearGradient id="a" x2="0" y2="1"><stop stop-color="#455686"/><stop offset="1" stop-color="#ee785e"/></linearGradient>
<rect width="1600" height="900" fill="url(#a)"/><circle cx="1150" cy="320" r="152" fill="#ffb872"/>
<path d="M0 370L270 120 630 420 800 260 1070 480 1500 170 1600 330V900H0" fill="#544168"/>
<path d="M0 330L410 530 690 390 1200 620 1600 370V900H0" fill="#1e1d3a"/></svg>"""


def exercise(browser, base, out):
    with browser.new_context(viewport={"width": 1280, "height": 720}) as ctx:
        page = ctx.new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))

        def restricted(route):
            url = route.request.url
            if url == sdk:
                return route.fulfill(content_type="text/javascript", body=fixture)
            if url == art:
                return route.fulfill(content_type="image/svg+xml", body=backdrop)
            if url.startswith(base):
                return route.continue_()
            errors.append("Unexpected request")
            return route.abort()

        page.route("**/*", restricted)
        page.goto(base)
        assert not errors, errors
        assert page.evaluate("ns") == namespace
        assert page.evaluate("options.customNamespaces[ns] === 'JSON' && options.useShakaForHls")
        nonce = "e9"*16
        hello = {"senderId":"phone","data":{"type":"HELLO","version":1,"nonce":nonce}}
        page.evaluate("h=>receive(h)", hello)
        assert page.evaluate("replies[0]") == {
            "ns":namespace, "sender":"phone",
            "data":{"type":"READY","version":1,"nonce":nonce,"height":1080,"kbps":3200}}
        data = {"nonce":nonce,"version":1,"swedish":True,"offset":720,
                "tracks":[{"id":2,"audio":True,"language":"sv","selected":True},
                          {"id":3,"audio":True,"language":"en","selected":False},
                          {"id":4,"audio":False,"language":"en","selected":True,"hearingImpaired":True}],
                "jumps":[{"kind":"intro","start":721,"end":770},
                         {"kind":"credits","start":1750,"end":1798}]}
        title = "Skärgården · S01E02 · Över sundet"
        request = {"senderId":"phone","media":{"contentId":"http://192.168.10.3:8042/api/cast/"+"R"*43+"/master.m3u8",
                    "metadata":{"title":title,"images":[{"url":art}]},
                    "customData":{"kinora":data},"tracks":[{"trackId":1,"type":"TEXT"}]},
                    "activeTrackIds":[1],"currentTime":3,"autoplay":False}
        assert page.evaluate("r=>actions.LOAD({...r,senderId:'other'})", request) is None
        assert page.evaluate("r=>actions.LOAD(r)", request) == request
        page.wait_for_function("document.getElementById('image').naturalWidth>0")
        assert page.locator("h1").text_content() == title
        config = page.evaluate("r=>info(r,{}).shakaConfig",request)
        assert config["abr"]["enabled"] and config["abr"]["restrictions"]["maxHeight"] == 1080
        assert config["streaming"]["bufferingGoal"] == 36
        page.screenshot(path=str(out / "receiver-loading.png"))
        page.evaluate("mediaEvents.PLAYER_LOAD_COMPLETE()")
        assert page.locator("#cover").is_hidden()
        assert page.locator("#skip").inner_text() == "Hoppa över intro"
        page.screenshot(path=str(out / "receiver-skip.png"))
        page.keyboard.press("Enter")
        assert page.evaluate("replies.at(-1).data") == {"type":"SKIP","kind":"intro","nonce":nonce}

        # A new LOAD resets transient commands. Reattach the same scene
        # on another sender transport without issuing a second LOAD.
        page.evaluate("r=>actions.LOAD(r)", request)
        page.evaluate("time=140; mediaEvents.PLAYER_LOAD_COMPLETE()")
        page.evaluate("h=>receive(h)", {**hello, "senderId":"reconnected"})
        page.keyboard.press("Enter")
        assert page.locator("#panel").is_visible()
        assert "SDH" in page.locator("#panel").inner_text()
        page.screenshot(path=str(out / "receiver-tracks.png"))
        page.keyboard.press("ArrowDown")
        page.keyboard.press("Enter")
        assert page.evaluate("replies.at(-1)") == {"ns":namespace, "sender":"reconnected",
            "data":{"type":"TRACK","nonce":nonce,"audio":True,"id":3}}
        page.evaluate("r=>actions.LOAD(r)", {**request,"senderId":"reconnected"})
        page.evaluate("""() => {
            time=1032;
            const film = document.querySelector('video');
            Object.defineProperties(film,{currentTime:{value:1032},buffered:{value:{
              length:2,start:i=>i ? 1120 : 1000,end:i=>i ? 1150 : 1060}}});
            mediaEvents.PLAYER_LOAD_COMPLETE();
        }""")
        page.wait_for_function("replies.at(-1).data.type==='BUFFER'", timeout=5000)
        assert page.evaluate("replies.at(-1).data.seconds") == 28
        assert page.locator("#skip").inner_text() == "Hoppa över eftertexter"
        page.keyboard.press("Enter")
        assert page.evaluate("replies.at(-1).data.kind") == "credits"
        page.evaluate("mediaEvents.MEDIA_FINISHED()")
        assert not page.locator("h1").text_content()
        request["media"]["metadata"] = {"title":"<img src=x onerror=alert()>","images":[{"url":"https://private.invalid/photo"}]}
        request["senderId"]="reconnected"
        page.evaluate("r=>actions.LOAD(r)", request)
        assert page.locator("#image").is_hidden()
        assert not page.locator("h1 img").count()
        page.evaluate("mediaEvents.ERROR()")
        assert "Kontrollera" in page.locator("#status").inner_text()
        assert not errors, errors
        print("PASS loading, captions, ABR, remote skip, track selection, reconnect, contiguous buffer and privacy")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chromium")
    parser.add_argument("--screenshots",type=Path)
    args = parser.parse_args()
    with ExitStack() as stack:
        out = args.screenshots or Path(stack.enter_context(TemporaryDirectory()))
        out.mkdir(exist_ok=True,parents=True)
        base = serve(stack, Path("cast-receiver"))
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(headless=True, executable_path=args.chromium)
        stack.callback(browser.close)
        exercise(browser, base, out)


if __name__ == "__main__":
    main()

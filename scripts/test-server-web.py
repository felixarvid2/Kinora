#!/usr/bin/env python3
"""Exercise the actual Kinora server on loopback with isolated test data."""
import argparse
import contextlib
from pathlib import Path
import socket
import subprocess as sp
import tempfile
import time
import urllib.request
from playwright.sync_api import sync_playwright, expect


@contextlib.contextmanager
def serve(binary, root, player=False):
    base = [str(binary.absolute()), "--data-dir", str(root / "data")]
    for user in ["Ada", "Bea"]:
        sp.run([*base, "add-user", user, "--password-stdin", *(["--admin"] if user == "Ada" else [])],
               check=True, input=b"offline-test-only\n")
    if player:
        media = root / "library"
        media.mkdir()
        cues = root / "test.srt"
        cues.write_text("1\n00:00:00,000 --> 00:00:08,000\nSwedish opening\n\n"
                        "2\n00:00:14,000 --> 00:00:33,000\nSwedish test caption\n\n"
                        "3\n00:00:34,000 --> 00:00:43,000\nSwedish ending\n", encoding="utf-8")
        sp.run(["ffmpeg","-v","error","-f","lavfi","-i","testsrc2=size=480x270:rate=24:duration=45",
                "-f","lavfi","-i","sine=frequency=400:duration=45",
                "-f","lavfi","-i","sine=frequency=800:duration=45","-i",str(cues),
                "-map","0:v","-map","1:a","-map","2:a","-map","3:s",
                "-c:v","libx264","-threads","2","-g","48","-preset","ultrafast","-pix_fmt","yuv420p",
                "-c:a","aac","-c:s","mov_text","-metadata:s:a:0","language=eng",
                "-metadata:s:a:1","language=swe","-metadata:s:s:0","language=swe","-movflags","+faststart",
                str(media / "Festival (2024).mp4")],check=True)
        (media / "Festival (2024).en.srt").write_text(cues.read_text().replace("Swedish","English"))
        sp.run([*base, "add-library", "Cinema", "--kind", "movies", str(media)],check=True)
        sp.run([*base, "scan"],check=True)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    address = f"127.0.0.1:{port}"
    origin = "http://" + address
    server = sp.Popen([*base, "serve", "--bind", address, "--backup-dir", str(root/"backups"),
                       "--backup-every", "24", "--keep-backups", "2"])
    try:
        for _ in range(120):
            assert server.poll() is None
            try:
                with urllib.request.urlopen(origin+"/api/health",timeout=1) as r:
                    if r.status == 200:
                        break
            except OSError:
                time.sleep(.1)
        else:
            raise TimeoutError("server did not start")
        yield origin
    finally:
        server.terminate()
        server.wait(timeout=10)


def check_accessibility(page, label, axe):
    if not axe:
        return
    # Run the repository's copy through Playwright. No external scripts
    # or changes to the server's content security policy are required.
    if not page.evaluate("() => typeof window.axe === 'object'"):
        page.evaluate("() => {\n" + axe + "\n}")
    issues = page.evaluate("""async () => {
        const {violations} = await axe.run(document, {resultTypes: ["violations"]});
        return violations.map(v => ({
            rule: v.id, nodes: v.nodes.slice(0, 3).map(n => [n.target, n.failureSummary])
        }));
    }""")
    assert not issues, (label, issues)
    print("axe OK", label, flush=True)


def open_page(browser, origin, locale, user, errors, axe):
    ctx = browser.new_context(viewport={"width":1360,"height":920},locale=locale)
    p = ctx.new_page()
    p.set_default_timeout(20000)
    p.on("pageerror", lambda e: errors.append(str(e)))
    p.on("request", lambda r: None if r.url.startswith((origin+"/","blob:"+origin+"/")) else errors.append("Unexpected request"))
    p.goto(origin)
    check_accessibility(p, "Sign in " + locale, axe)
    p.locator("#name").fill(user)
    p.locator("#password").fill("offline-test-only")
    p.locator("#login button").click()
    p.locator("#account").wait_for()
    return p


def check_admin(browser, origin, out, errors, axe):
    p = open_page(browser,origin,"en-GB","Ada",errors,axe)
    p.get_by_text("Server overview",exact=True).wait_for()
    expect(p.locator(".status")).to_contain_text("Online",timeout=20000)
    expect(p.locator("#accounts + div")).to_contain_text("Bea")
    p.locator("#encoding ~ select").select_option("cpu")
    p.get_by_role("button",name="Test and use").click()
    expect(p.locator("#encoding ~ small")).to_contain_text("Selected",timeout=25000)
    expect(p.locator("#backups ~ small")).to_contain_text("1 / 2",timeout=17000)
    p.get_by_role("button",name="Back up now").click()
    expect(p.locator("#backups ~ small")).to_contain_text("2 / 2",timeout=17000)
    check_accessibility(p, "Server overview", axe)
    p.screenshot(path=out/"server-status.png",full_page=True)
    p.get_by_role("button",name="Make admin · Bea").click()
    check_accessibility(p, "Role confirmation", axe)
    p.locator("#cancel").click()
    p.get_by_role("button",name="Make admin · Bea").click()
    p.locator("#accept").click()
    p.get_by_role("button",name="Make viewer · Bea").wait_for()
    p.locator("#leave").click()
    p.locator("#login").wait_for()
    p.context.close()
    p=open_page(browser,origin,"sv-SE","Bea",errors,axe)
    p.set_viewport_size({"width":360,"height":800})
    p.get_by_text("Serveröversikt",exact=True).wait_for()
    expect(p.locator(".status")).to_contain_text("Ansluten",timeout=20000)
    check_accessibility(p, "Server overview on phone", axe)
    p.screenshot(path=out/"server-phone.png",full_page=True)
    assert p.evaluate("document.documentElement.scrollWidth <= innerWidth")
    p.get_by_role("button",name="RD+-behörigheter").click()
    permissions=p.locator(".permissions")
    expect(permissions.locator(".status")).to_have_text("Behörighet avstängd")
    expect(permissions.locator("input:checked")).to_have_count(0)
    expect(permissions.locator("button.primary")).to_be_disabled()
    permissions.get_by_role("checkbox").nth(0).check()
    expect(permissions.locator("button.primary")).to_be_enabled()
    expect(permissions.get_by_role("checkbox").nth(1)).not_to_be_checked()
    check_accessibility(p, "RD+ permissions", axe)
    p.screenshot(path=out/"server-permissions.png",full_page=True)
    assert p.evaluate("document.documentElement.scrollWidth <= innerWidth")
    assert p.evaluate("localStorage.length + sessionStorage.length") == 0
    p.locator("#leave").click()
    p.locator("#login").wait_for()
    p.context.close()
    print("Admin · real encoder trial, periodic + on-demand backups, role changes, desktop and phone OK",flush=True)


def wait_clock(page,condition):
    # Poll through Playwright's own execution context. Keep the page's
    # script policy strict, including its ban on dynamic eval.
    deadline=time.monotonic()+32
    while time.monotonic()<deadline:
        if page.evaluate(condition):
            return
        page.wait_for_timeout(120)
    raise TimeoutError(condition)


def check_player(browser,origin,out,errors,axe):
    host=open_page(browser,origin,"en-GB","Ada",errors,axe)
    guest=open_page(browser,origin,"sv-SE","Bea",errors,axe)
    guest.set_viewport_size({"width":390,"height":830})
    video="document.querySelector('video')"
    segments=[]
    captions=[]
    host.on("response", lambda r: segments.append(r.url.rsplit("/",1)[1]) if r.url.endswith(".ts") and r.ok else None)
    host.on("response", lambda r: captions.append(r.url.rsplit("/",1)[1]) if r.url.endswith(".vtt") and r.ok else None)
    for p in (host,guest):
        p.on("console",lambda msg: print("Browser:",msg.type,msg.text[:120]) if msg.type in ("error","warning") else None)
        p.set_default_timeout(32000)
    try:
        host.get_by_role("button",name="Library",exact=True).click()
        guest.get_by_role("button",name="Festival").first.wait_for()
        host.locator("input[type=search]").fill("Festival")
        host.get_by_text("Results",exact=True).wait_for()
        card = host.get_by_role("button",name="Festival").first
        # A speech or screen reader user can identify both the title
        # and the release from the same words shown on the card.
        expect(card).to_have_accessible_name("Festival (2024) Movie · 1 min")
        card.click()
        wait_clock(host,video+".currentTime > 0.3 && !"+video+".paused")
        direct=host.locator("video").evaluate("v=>v.currentSrc")
        assert direct.startswith(origin+"/web-play/") and direct.endswith("/original") and "?" not in direct
        # The URL is not sufficient, even in a different signed-in session.
        assert guest.request.get(direct).status==404
        assert host.evaluate("document.cookie")=="" and host.context.cookies(direct)[0]["httpOnly"]
        host.locator("video").evaluate("v=>{v.pause();v.currentTime=9.5;}")
        wait_clock(host,"!"+video+".seeking")
        host.get_by_role("button",name="Watch together").click()
        host.locator(".room-code").wait_for()
        code=host.locator(".room-code").inner_text()
        guest.get_by_role("button",name="Gå med i ett rum").click()
        guest.locator(".join-room input").fill(code)
        guest.locator(".join-room button").click()
        wait_clock(guest,"()=>{const v="+video+";return v?.paused && Math.abs(v.currentTime-9.5)<.2 && v.readyState>=2}")
        expect(host.locator(".room .status")).to_contain_text("2 watching",timeout=6000)
        host.locator("video").evaluate("v=>v.play()")
        wait_clock(guest,video+".currentTime>11 && !"+video+".paused")
        host.locator("video").evaluate("v=>{v.pause();v.currentTime=21;}")
        wait_clock(guest,video+".paused && Math.abs("+video+".currentTime-21)<0.2")
        check_accessibility(guest, "Watch together on phone", axe)
        guest.screenshot(path=out/"room-phone.png",full_page=True)
        assert guest.evaluate("document.documentElement.scrollWidth <= innerWidth")
        # A host replacing the source must not send the temporary zero clock
        # of an empty video element while waiting for HLS to load.
        guest.locator("video").evaluate("""v=>{
            window.jumps=[];
            v.addEventListener('seeking',()=>window.jumps.push(v.currentTime));
        }""")
        host.route("**/web-play/*/master.m3u8",lambda r: (time.sleep(2),r.continue_()))
        host.get_by_role("combobox",name="Audio").select_option(index=2)
        wait_clock(host,"()=>{const v="+video+";return v.currentSrc.startsWith('blob:') && v.readyState>=2 && v.paused && Math.abs(v.currentTime-21)<0.3}")
        assert guest.evaluate("window.jumps.every(t=>Math.abs(t-21)<.2)"),guest.evaluate("window.jumps")
        host.unroute("**/web-play/*/master.m3u8")
        host.get_by_role("button",name="End room").click()
        expect(guest.locator(".room .status")).to_contain_text("Bjud in",timeout=10000)
        print("Two accounts · signed-in room, start, pause and seek, scoped cookies, host revocation OK",flush=True)
        guest.locator(".cinema .heading button").click()
        guest.locator(".rail .cover").first.wait_for()
        guest.locator(".rail .cover").first.click()
        wait_clock(guest,video+"?.currentTime>=20.9")
        guest.locator("#leave").click()
        guest.locator("#login").wait_for()
        host.get_by_role("combobox",name="Subtitles").select_option(index=1)
        wait_clock(host,"()=>{const v="+video+";return v.readyState>=2 && v.textTracks[0]?.activeCues?.[0]?.text==='Swedish test caption'}")
        assert captions[0]=="captions-1.vtt",captions
        # A long cue occurs in two windows. The native track must show it
        # exactly once, including after jumping forward and back.
        host.locator("video").evaluate("v=>{v.currentTime=24.5;return v.play();}")
        wait_clock(host,video+".currentTime<32 && "+video+".textTracks[0]?.cues?.length>=2")
        wait_clock(host,video+".textTracks[0]?.activeCues?.[0]?.text==='Swedish ending'")
        host.locator("video").evaluate("v=>{v.pause();v.currentTime=32.5;}")
        wait_clock(host,"()=>{const c="+video+".textTracks[0]?.activeCues;return c?.length===1 && c[0].text==='Swedish test caption'}")
        host.locator("video").evaluate("v=>{v.currentTime=5;}")
        wait_clock(host,video+".textTracks[0]?.activeCues?.[0]?.text==='Swedish opening'")
        assert "captions-0.vtt" in captions and "captions-2.vtt" in captions,captions
        host.locator("video").evaluate("v=>{v.currentTime=21;}")
        wait_clock(host,video+".textTracks[0]?.activeCues?.[0]?.text==='Swedish test caption' && !"+video+".seeking")
        assert host.request.get(direct).status==404
        host.get_by_role("combobox",name="Subtitles").select_option(index=2)
        wait_clock(host,"()=>{const v="+video+";return v.readyState>=2 && v.textTracks[0]?.activeCues?.[0]?.text==='English test caption'}")
        wait_clock(host,"()=>{const v="+video+";return v.currentSrc.startsWith('blob:') && v.readyState>=2 && v.paused && Math.abs(v.currentTime-21)<0.3}")
        host.locator("video").evaluate("v=>v.play()")
        wait_clock(host,video+".currentTime>24.5")
        host.locator("video").evaluate("v=>{v.pause();v.currentTime=5;}")
        wait_clock(host,"()=>{const v="+video+";return v.paused && !v.seeking && v.readyState>=2 && Math.abs(v.currentTime-5)<0.3}")
        assert segments and int(segments[0].split('-')[-1].split('.')[0])>=4,segments
        check_accessibility(host, "Player", axe)
        host.screenshot(path=out/"player-server.png",full_page=True)
        print("Resume, embedded and sidecar captions, audio switch and HLS seek OK",segments[:8],captions[:8],flush=True)
        host.get_by_role("button",name="Back to library").click()
        host.locator(".shelves").wait_for()
        resumed = host.locator(".grid .cover").first
        expect(resumed).to_have_accessible_name("Festival (2024) Movie · 0:05 / 0:45")
        check_accessibility(host, "Library", axe)
        host.screenshot(path=out/"library-web.png",full_page=True)
        assert host.evaluate("localStorage.length + sessionStorage.length") == 0
    except Exception:
        for i,p in enumerate((host,guest)):
            p.screenshot(path=out/("browser-error-"+str(i)+".png"),full_page=True)
            print(p.locator(".player-status,.room .status,#notice").all_text_contents())
            print(p.evaluate("()=>{const v=document.querySelector('video');return v && [v.error?.message,v.readyState,v.currentTime,v.paused,v.textTracks[0]?.activeCues?.[0]?.text]}"))
        print("errors",errors,"segments",segments[:8])
        raise
    finally:
        host.context.close()
        guest.context.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("--chromium")
    parser.add_argument("--screenshots",type=Path)
    parser.add_argument("--player-only",action="store_true")
    parser.add_argument("--axe",action="store_true",help="Check accessibility using axe-core from npm ci")
    args = parser.parse_args()
    axe = (Path(__file__).resolve().parents[1] / "node_modules/axe-core/axe.min.js").read_text() if args.axe else None
    errors=[]
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as pw:
        out=args.screenshots or Path(tmp)
        out.mkdir(exist_ok=True,parents=True)
        with serve(args.binary,Path(tmp),player=True) as origin:
            browser = pw.chromium.launch(executable_path=args.chromium)
            check_player(browser,origin,out,errors,axe)
            if not args.player_only:
                check_admin(browser,origin,out,errors,axe)
            browser.close()
    assert not errors, errors


if __name__ == "__main__":
    main()

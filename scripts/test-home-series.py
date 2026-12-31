"""Check the combined home, episode calendar and remote control in a local build.

Run from the root after npm run build. Requires Python Playwright and
Chromium. Only the local build and a fixed test catalogue are used.
"""

import argparse
from tempfile import TemporaryDirectory
from contextlib import ExitStack
from datetime import date, timedelta
from pathlib import Path
import runpy
import re
from urllib.parse import unquote, urlparse
from playwright.sync_api import sync_playwright

serve = runpy.run_path("scripts/measure-home.py")["serve"]
manifest = {
    "id": "org.kinora.open-streams",
    "name": "Open Streams",
    "version": "1.0",
    "types": ["movie", "series"],
    "resources": ["catalog", "stream", "meta"],
    "catalogs": [
        {"type": k, "id": k + "-popular", "name": "Test", "extra": [{"name": "search"}]}
        for k in ["movie", "series"]
    ],
}
name = "Skärgården"
show = {
    "id": "ia:series",
    "type": "series",
    "name": name,
    "poster": "https://assets.test/harbour.webp",
    "description": "Berättelser från kustens öar.",
    "releaseInfo": "2025",
    "videos": [
        {
            "id": "demo:1:" + str(i),
            "title": title,
            "season": 1,
            "episode": i,
            "released": (date.today() + timedelta(days=(i - 2) * 7)).isoformat(),
            "thumbnail": "https://assets.test/forest.webp",
            "overview": "Testavsnitt i skärgården.",
        }
        for i, title in enumerate(
            ["Vid bryggan", "Över sundet", "En natt i mars", "Resan hem"], 1
        )
    ],
}


def catalog(route):
    path = unquote(urlparse(route.request.url).path)
    data = {}
    if path == "/manifest.json":
        data = manifest
    elif path == "/sources":
        data = {"sources": []}
    elif path.startswith("/catalog/"):
        data = {"metas": [show] if "/series/" in path else []}
    elif path.startswith("/meta/series/"):
        data = {"meta": show}
    elif path.startswith("/stream/series/"):
        data = {
            "streams": [
                {
                    "name": "Test 1080p",
                    "title": "Sample.S01E01.1080p.H264.AAC.mp4",
                    "url": "https://example.test/one.mp4",
                }
            ]
        }
    route.fulfill(
        json=data,
        headers={
            "Access-Control-Allow-Origin": "*",
            "Access-Control-Allow-Private-Network": "true",
        },
    )


def exercise(browser, base, out, device, width, height, sv):
    override = {
        "phone": "Mozilla/5.0 (Android 14; Mobile)",
        "tv": "Mozilla/5.0 (Android 13; TV)",
    }
    with browser.new_context(
        viewport={"width": width, "height": height}, user_agent=override.get(device)
    ) as ctx:
        page = ctx.new_page()
        page.set_default_timeout(15000)
        if device == "tv":
            page.add_init_script("window.__KINORA_TV__=true")
        page.route("https://**", lambda route: route.abort())
        for image in ["harbour", "forest"]:
            page.route(
                "https://assets.test/" + image + ".webp",
                lambda route: route.fulfill(
                    path="website/assets/" + Path(route.request.url).name
                ),
            )
        page.route("http://127.0.0.1:8787/**", catalog)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))

        def go(path):
            page.evaluate("s=>{ location.hash=s; }", path)

        def snap(key):
            page.evaluate(
                "() => new Promise(resolve=>requestAnimationFrame(()=> requestAnimationFrame(resolve)))"
            )
            page.screenshot(
                path=str(out / (device + "-" + key + ".png")), animations="disabled"
            )
            overflow = page.evaluate(
                "() => [document.documentElement,document.querySelector('main'),document.querySelector('dialog[open]')].filter(Boolean).map(e=>e.scrollWidth-e.clientWidth)"
            )
            print(device, key, "overflow", overflow, flush=True)
            assert max(overflow) < 3

        def button(en, sw):
            return page.get_by_role("button", name=sw if sv else en, exact=True)

        def click(control):
            if device == "tv":
                control.focus()
                page.keyboard.press("Enter")
            else:
                control.click()

        try:
            page.goto(base + "#/settings/interface")
            page.get_by_role("combobox", name="Language", exact=True).wait_for()
            if sv:
                page.get_by_role("combobox", name="Language", exact=True).select_option(
                    "sv"
                )
                page.get_by_role("link", name="Uppspelning", exact=True).wait_for()
            move = button(
                "Move up · New from followed shows",
                "Flytta upp Nytt från serier du följer",
            )
            click(move)
            move.scroll_into_view_if_needed()
            snap("order")
            go("/streams")
            click(page.get_by_role("tab", name="Tv-serier" if sv else "TV Shows"))
            click(button("Open " + name, "Öppna " + name))
            click(button("Follow show", "Följ serien"))
            click(
                button(
                    "Notify me about new episodes of " + name,
                    "Avisera mig om nya avsnitt av " + name,
                )
            )
            page.get_by_text(
                "2 avsnitt kvar" if sv else "2 episodes left", exact=True
            ).wait_for()
            snap("show")
            go("/")
            page.get_by_role(
                "heading",
                name="Nytt från serier du följer" if sv else "New from followed shows",
            ).wait_for()
            feature = page.get_by_role("region", name="Utvalt" if sv else "Featured")
            feature.get_by_text(name, exact=True).wait_for()
            page.wait_for_function("[...document.images].some(i=>i.naturalWidth>0)")
            page.locator("main").evaluate("el=>el.scrollTop=0")
            snap("home")
            calendar = button("Episode calendar", "Avsnittskalender")
            click(calendar)
            page.get_by_role("dialog").wait_for()
            button("Next month", "Nästa månad").wait_for()
            snap("calendar")
            click(button("Next month", "Nästa månad"))
            button("This month", "Den här månaden").wait_for()
            snap("next")
            if device == "tv":
                assert page.evaluate("window.__kinoraBack()")
                page.get_by_role("dialog").wait_for(state="hidden")
                print(
                    "Focus after Back",
                    page.evaluate("document.activeElement?.outerHTML.slice(0,120)"),
                )
                assert calendar.evaluate("el=>el===document.activeElement")
                # One remote press selects the first unseen episode of the
                # followed show, without an extra source-picker action.
                click(button("Play " + name, "Spela " + name))
                page.wait_for_url("**/#/player")
                page.get_by_text(re.compile("S01E01.*Vid bryggan")).first.wait_for(state="attached")
                snap("playing")
            else:
                button("This month", "Den här månaden").click()
                page.get_by_role("dialog").get_by_role(
                    "button", name=re.compile("S01E02")
                ).first.click()
                page.wait_for_url("**/#/streams")
                page.get_by_role(
                    "button", name=re.compile("S01E02 Över sundet")
                ).wait_for()
                assert (
                    page.get_by_role(
                        "button", name=re.compile("S01E02 Över sundet")
                    ).get_attribute("aria-pressed")
                    == "true"
                )
            assert not errors, errors
        except Exception:
            print(page.url, errors, page.locator("body").inner_text()[:620])
            page.screenshot(path=str(out / (device + "-error.png")))
            raise


def run():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--chromium", help="Path to a local Chromium executable")
    cli.add_argument(
        "--screenshots", type=Path, help="Keep a screenshot of each step here"
    )
    args = cli.parse_args()
    with ExitStack() as stack:
        out = args.screenshots or Path(stack.enter_context(TemporaryDirectory()))
        out.mkdir(exist_ok=True, parents=True)
        base = serve(stack, Path("dist"))
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(headless=True, executable_path=args.chromium)
        stack.callback(browser.close)
        exercise(browser, base, out, "desktop", 1360, 820, False)
        exercise(browser, base, out, "phone", 390, 844, True)
        exercise(browser, base, out, "tv", 1280, 720, False)


if __name__ == "__main__":
    run()

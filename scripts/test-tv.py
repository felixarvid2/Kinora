#!/usr/bin/env python3
"""Exercise the Android TV interaction model in the built browser UI.

Use after npm run build. This covers real browser focus, geometry, the
dialog and four-way remote. The native phone endpoint has a separate test.
"""

import argparse
from contextlib import ExitStack
from pathlib import Path
import runpy
from tempfile import TemporaryDirectory
from playwright.sync_api import sync_playwright

serve = runpy.run_path("scripts/measure-home.py")["serve"]


def exercise(browser, base, out, width, height):
    with browser.new_context(
        viewport={"width": width, "height": height},
        user_agent="Mozilla/5.0 (Android 13; TV)",
    ) as ctx:
        page = ctx.new_page()
        page.set_default_timeout(12000)
        page.add_init_script("window.__KINORA_TV__=true")
        page.route("https://**", lambda route: route.abort())
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        press = page.keyboard.press

        def snap(step):
            page.wait_for_timeout(170)
            page.screenshot(path=str(out / f"tv-{width}-{step}.png"), animations="disabled")
            assert page.evaluate("""() => [document.documentElement, document.querySelector("main"),
             document.querySelector("dialog[open]")].filter(Boolean).every(s=>s.scrollWidth-s.clientWidth < 3)""")
            print(width, step, page.evaluate("document.activeElement?.outerHTML.slice(0,70)"), flush=True)

        def go(path):
            page.evaluate("p => location.hash=p", path)

        def activate(name):
            button = page.get_by_role("button", name=name, exact=True)
            button.focus()
            press("Enter")

        try:
            page.goto(base + "#/settings/interface")
            page.get_by_role("button", name="Pair phone", exact=True).wait_for()
            mock = next(Path("dist/assets").glob("mock-*.js"))
            page.evaluate("""async path => {
              const {mockCall, answerWith, emit} = await import(path);
              window.testEvent = emit;
              const movies = await mockCall("create_library", {name:"Movies", kind:"movies"});
              await mockCall("add_library_folder", {libraryId:movies.id, path:"/movies"});
              window.stage = { state:"scanning", seconds:116 };
              answerWith("tv_invite_phone", () => ({ id:"1", url:"http://192.168.0.5:23456/#" + "0".repeat(48) }));
              answerWith("tv_phone_status", () => window.stage);
              answerWith("tv_confirm_phone", () => {window.stage={state:"connected"}; return true});
            }""", "/assets/" + mock.name)
            preview = page.get_by_role("switch", name="Preview on focus")
            assert preview.get_attribute("aria-checked") == "false"
            preview.focus()
            press("Enter")
            page.wait_for_function("""document.querySelector('[aria-label="Preview on focus"]').getAttribute("aria-checked")==="true" """)
            page.get_by_role("combobox", name="Poster size").select_option("large")
            activate("Pair phone")
            dialog = page.locator("dialog[open]")
            dialog.get_by_text("Code expires in 116 s").wait_for()
            snap("invite")
            assert dialog.evaluate("d => d.scrollHeight === d.clientHeight")
            page.evaluate("window.stage = {state:'pending',code:617425}")
            dialog.get_by_text("617425").wait_for()
            snap("code")
            assert page.evaluate("window.stage.state") == "pending"
            press("ArrowDown")
            if not page.evaluate('document.activeElement.textContent.includes("Codes match")'):
                press("ArrowRight")
            assert page.evaluate('document.activeElement.textContent.includes("Codes match")')
            press("Enter")
            dialog.wait_for(state="hidden")
            page.locator('nav button').filter(has_text="Disconnect phone").wait_for()
            go("/movies")
            cards = page.locator("main [data-tv-card]")
            cards.first.wait_for()
            page.wait_for_function('document.activeElement.matches("[data-tv-card]")')
            assert cards.count() >= 3
            rail = page.locator("[data-tv-rail]")
            first = cards.first.bounding_box()
            assert first["width"] >= 226, first
            assert rail.bounding_box()["width"] <= 100
            press("ArrowLeft")
            page.wait_for_function('!!document.activeElement.closest("[data-tv-rail]")')
            snap("menu")
            assert rail.bounding_box()["width"] > 210
            assert abs(cards.first.bounding_box()["x"] - first["x"]) <= 1
            assert page.evaluate("window.__kinoraBack()")
            page.wait_for_function('document.activeElement.matches("[data-tv-card]")')
            press("ArrowRight")
            page.wait_for_function('document.activeElement === document.querySelectorAll("main [data-tv-card]")[1]')
            saved = page.evaluate("document.activeElement.href")
            preview_box = page.locator("[data-tv-preview]")
            preview_box.wait_for()
            snap("preview")
            # This mock movie has no still image or video frames. Do not leave a blank panel.
            assert not page.locator("[data-tv-preview] canvas").is_visible()
            assert preview_box.bounding_box()["height"] < 230
            assert page.evaluate("""() => {
                const f = document.activeElement.getBoundingClientRect();
                const p = document.querySelector("[data-tv-preview]").getBoundingClientRect();
                return p.right <= f.left || f.right <= p.left || p.top >= f.bottom;
            }""")
            press("Enter")
            page.wait_for_url(saved)
            preview_box.wait_for(state="hidden")
            page.go_back()
            page.wait_for_function("link=>document.activeElement.href === link", arg=saved)
            snap("return")
            press("ArrowLeft")
            press("ArrowLeft")
            press("ArrowRight")
            page.wait_for_function('document.activeElement.matches("[data-tv-card]")')
            page.evaluate("window.testEvent('device://voice-search', 'Heat & Ice')")
            page.wait_for_url("**/#/search?q=Heat%20%26%20Ice")
            page.get_by_role("heading", name="Results for “Heat & Ice”").wait_for()
            assert page.get_by_role("searchbox").count() == 0
            snap("voice")
            assert not errors, errors
        except Exception:
            page.screenshot(path=str(out / f"tv-{width}-error.png"))
            print(errors, page.url, page.evaluate("document.activeElement.outerHTML.slice(0,180)"))
            raise


def run():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--chromium")
    cli.add_argument("--screenshots", type=Path)
    args = cli.parse_args()
    with ExitStack() as stack:
        out = args.screenshots or Path(stack.enter_context(TemporaryDirectory()))
        out.mkdir(exist_ok=True, parents=True)
        base = serve(stack, Path("dist"))
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(headless=True, executable_path=args.chromium)
        stack.callback(browser.close)
        for width, height in [(1280,720), (1920,1080)]:
            exercise(browser, base, out, width, height)


if __name__ == "__main__":
    run()

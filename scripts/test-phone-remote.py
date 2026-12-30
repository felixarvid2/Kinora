#!/usr/bin/env python3
"""Driven by cargo test -p kinora-cast browser_remote -- --ignored.

A Rust test sends one loopback invitation to this browser. The browser
reports the number the viewer sees, then waits for the TV to approve it.
No remote credential is logged or written to disk.
"""

import os
from pathlib import Path
import sys
from urllib.parse import urlparse

from playwright.sync_api import sync_playwright


def shot(page, name):
    if path := os.environ.get("KINORA_SCREENSHOTS"):
        page.screenshot(path=str(Path(path, "remote-" + name + ".png")))


def run():
    invitation = sys.stdin.read()
    address = urlparse(invitation)
    assert address.hostname == "127.0.0.1" and address.fragment
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))
        page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True, has_touch=True, locale="sv-SE")
        errors = []
        page.on("pageerror", lambda e: errors.append(type(e).__name__))
        page.route("**/*", lambda route: route.continue_() if urlparse(route.request.url).netloc == address.netloc else route.abort())
        page.goto(invitation)
        page.locator("#code").wait_for(timeout=10000)
        assert not urlparse(page.url).fragment
        assert page.evaluate("document.documentElement.lang") == "sv"
        assert not page.locator("#remote").is_visible()
        assert page.evaluate("localStorage.length + sessionStorage.length") == 0
        shot(page, "pair")
        print(page.locator("#code").inner_text(), flush=True)
        page.locator("#remote").wait_for(timeout=10000)
        assert page.get_by_role("button", name="Spela eller pausa").is_visible()
        for width, height in [(390, 844), (320, 568), (844, 390), (568, 320)]:
            page.set_viewport_size({"width": width, "height": height})
            page.wait_for_timeout(120)
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
            assert page.evaluate("document.documentElement.scrollHeight <= innerHeight+1"), (width, height)
            assert page.locator("button[data-key]").evaluate_all(
                "buttons => buttons.every(b => b.clientHeight >= 44 && b.clientWidth >= 44)"
            )
            shot(page, str(width))
        for key in ["up", "left", "ok", "right", "down", "back", "rewind", "toggle", "forward", "stop"]:
            with page.expect_response(lambda r: r.url.endswith("/key/" + key), timeout=5000) as reply:
                page.locator('[data-key="' + key + '"]').tap()
            assert reply.value.status == 204
            page.wait_for_timeout(100)
        with page.expect_response(lambda r: r.url.endswith("/disconnect"), timeout=5000) as reply:
            page.get_by_role("button", name="Koppla från").tap()
        assert reply.value.status == 204
        assert not page.locator("#remote").is_visible()
        assert not errors, errors
        browser.close()


if __name__ == "__main__":
    run()

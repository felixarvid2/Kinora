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
def serve(binary, root):
    base = [str(binary.absolute()), "--data-dir", str(root / "data")]
    for user in ["Ada", "Bea"]:
        sp.run([*base, "add-user", user, "--password-stdin", *(["--admin"] if user == "Ada" else [])],
               check=True, input=b"offline-test-only\n")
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


def open_page(browser, origin, locale, user, errors):
    ctx = browser.new_context(viewport={"width":1360,"height":920},locale=locale)
    p = ctx.new_page()
    p.set_default_timeout(20000)
    p.on("pageerror", lambda e: errors.append(str(e)))
    p.on("request", lambda r: None if r.url.startswith(origin+"/") else errors.append("Unexpected request"))
    p.goto(origin)
    p.locator("#name").fill(user)
    p.locator("#password").fill("offline-test-only")
    p.locator("#login button").click()
    p.locator("#account").wait_for()
    return p


def check_admin(browser, origin, out, errors):
    p = open_page(browser,origin,"en-GB","Ada",errors)
    p.get_by_text("Server overview",exact=True).wait_for()
    expect(p.locator(".status")).to_contain_text("Online",timeout=20000)
    expect(p.locator("#accounts + div")).to_contain_text("Bea")
    p.locator("#encoding ~ select").select_option("cpu")
    p.get_by_role("button",name="Test and use").click()
    expect(p.locator("#encoding ~ small")).to_contain_text("Selected",timeout=25000)
    expect(p.locator("#backups ~ small")).to_contain_text("1 / 2",timeout=17000)
    p.get_by_role("button",name="Back up now").click()
    expect(p.locator("#backups ~ small")).to_contain_text("2 / 2",timeout=17000)
    p.screenshot(path=out/"server-status.png",full_page=True)
    p.get_by_role("button",name="Make admin · Bea").click()
    p.locator("#cancel").click()
    p.get_by_role("button",name="Make admin · Bea").click()
    p.locator("#accept").click()
    p.get_by_role("button",name="Make viewer · Bea").wait_for()
    p.locator("#leave").click()
    p.locator("#login").wait_for()
    p.context.close()
    p=open_page(browser,origin,"sv-SE","Bea",errors)
    p.set_viewport_size({"width":360,"height":800})
    p.get_by_text("Serveröversikt",exact=True).wait_for()
    expect(p.locator(".status")).to_contain_text("Ansluten",timeout=20000)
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
    p.screenshot(path=out/"server-permissions.png",full_page=True)
    assert p.evaluate("document.documentElement.scrollWidth <= innerWidth")
    assert p.evaluate("localStorage.length + sessionStorage.length") == 0
    p.locator("#leave").click()
    p.locator("#login").wait_for()
    p.context.close()
    print("Admin · real encoder trial, periodic + on-demand backups, role changes, desktop and phone OK",flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("--chromium")
    parser.add_argument("--screenshots",type=Path)
    args = parser.parse_args()
    errors=[]
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as pw:
        out=args.screenshots or Path(tmp)
        out.mkdir(exist_ok=True,parents=True)
        with serve(args.binary,Path(tmp)) as origin:
            browser = pw.chromium.launch(executable_path=args.chromium)
            check_admin(browser,origin,out,errors)
            browser.close()
    assert not errors, errors


if __name__ == "__main__":
    main()

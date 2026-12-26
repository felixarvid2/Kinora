#!/usr/bin/env python3
"""Check an ordered series of official Kinora APKs. Optional --emulator installs them on a dedicated clean emulator."""
import argparse
import pathlib
import re
import subprocess


def run(*args):
    return subprocess.check_output(args, text=True)


def check(packages):
    signer = re.search(r'^SIGNER = "([a-f0-9]{64})"', pathlib.Path(__file__).with_name("release-files.py").read_text(), re.M)[1]
    previous = 0
    abi = None
    for apk in packages:
        certs = run("apksigner", "verify", "--print-certs", apk)
        if re.findall(r"^Signer #\d+ certificate SHA-256 digest: (\w+)$", certs, re.M) != [signer]:
            raise SystemExit(f"Unexpected signing certificate in {apk}")
        info = run("aapt", "dump", "badging", apk)
        package = re.search(r"^package: name='app\.kinora' versionCode='(\d+)' versionName='([^']+)'", info, re.M)
        arch = re.search(r"^native-code: (.+)$", info, re.M)
        if not package or not arch or (abi and abi != arch[1]) or int(package[1]) <= previous:
            raise SystemExit(f"Incompatible package or version order at {apk}")
        abi, previous = arch[1], int(package[1])
        print(f"Verified Kinora {package[2]} ({previous}), {abi}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("packages", nargs="+", type=pathlib.Path)
    parser.add_argument("--emulator", metavar="SERIAL")
    args = parser.parse_args()
    if len(args.packages) < 2:
        parser.error("Provide at least two signed APKs, oldest first")
    check(args.packages)
    if not args.emulator:
        return
    adb = ["adb", "-s", args.emulator]
    if run(*adb, "shell", "getprop", "ro.kernel.qemu").strip() != "1":
        raise SystemExit("Use a disposable emulator")
    if "package:app.kinora" in run(*adb, "shell", "pm", "list", "packages", "app.kinora"):
        raise SystemExit("Start with a clean emulator")
    for apk in args.packages:
        subprocess.run([*adb, "install", "-r", apk], check=True)
        result = run(*adb, "shell", "am", "start", "-W", "-n", "app.kinora/.MainActivity")
        if "Status: ok" not in result:
            raise SystemExit(result)


if __name__ == "__main__":
    main()

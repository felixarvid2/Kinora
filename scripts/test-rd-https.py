#!/usr/bin/env python3
"""Exercise the app's RD+ handoff against the documented nginx configuration.

Run from the repository root on an isolated Linux test host. The server
listens on the LAN, but the TLS proxy and test clients use loopback.
"""
import argparse
import ipaddress
import os
import secrets
import socket
import subprocess
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def start(stack, command, port):
    process = subprocess.Popen(command)
    stack.callback(process.wait, timeout=10)
    stack.callback(process.terminate)
    for _ in range(100):
        if process.poll() is not None:
            raise RuntimeError(f"{command[0]} exited during startup")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                return
        except ConnectionRefusedError:
            time.sleep(.1)
    raise TimeoutError(f"{command[0]} did not start")


def proxy(root, port, tls_port):
    cert = root / "cert.pem"
    key = root / "nginx.key"
    subprocess.run(["openssl", "req", "-x509", "-nodes", "-newkey", "rsa:2048", "-days", "1",
                    "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1",
                    "-keyout", str(key), "-out", str(cert)], check=True, stderr=subprocess.PIPE)
    block = Path("docs/LINUX_SERVER.md").read_text().split("```nginx\n", 1)[1].split("```", 1)[0]
    for old, new in [
        ("192.168.1.20:443", f"127.0.0.1:{tls_port}"),
        ("kinora.example.net", "localhost"),
        ("/etc/ssl/kinora/fullchain.pem", str(cert)),
        ("/etc/ssl/kinora/privkey.pem", str(key)),
        ("127.0.0.1:8686", f"127.0.0.1:{port}"),
    ]:
        assert old in block, f"Update test for new proxy example: {old}"
        block = block.replace(old, new)
    # Keep nginx state private and run without root privileges.
    paths = "\n".join(f"{name}_temp_path {root}/{name};"
                      for name in ["client_body", "proxy", "fastcgi", "uwsgi", "scgi"])
    (root / "nginx.conf").write_text(
        "daemon off;\npid nginx.pid;\nerror_log stderr;\nevents {}\nhttp {\n"
        + paths + "\n" + block + "\n}\n")
    nginx = ["nginx", "-p", str(root), "-e", "stderr", "-c", "nginx.conf"]
    subprocess.run([*nginx, "-t"], check=True)
    return nginx, cert


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("address", type=ipaddress.IPv4Address)
    args = parser.parse_args()
    if not args.address.is_private or args.address.is_loopback:
        parser.error("Use a private LAN address on this machine")
    with socket.socket() as local:
        local.bind((str(args.address), 0))
    port = tls_port = free_port()
    while port == tls_port:
        tls_port = free_port()
    with tempfile.TemporaryDirectory() as work, ExitStack() as running:
        root = Path(work)
        nginx, cert = proxy(root, port, tls_port)
        binary = [args.binary, "--data-dir", str(root / "server")]
        password = secrets.token_urlsafe(27)
        subprocess.run([*binary, "add-user", "Test", "--admin", "--password-stdin"],
                       input=password + "\n", text=True, check=True)
        start(running, [*binary, "serve", "--allow-lan", "--bind", f"0.0.0.0:{port}"], port)
        start(running, nginx, tls_port)
        env = dict(os.environ, SSL_CERT_FILE=str(cert), NO_PROXY="127.0.0.1", no_proxy="127.0.0.1",
                   KINORA_TEST_URL=f"https://127.0.0.1:{tls_port}", KINORA_TEST_PASSWORD=password,
                   KINORA_TEST_RECEIVER=str(args.address))
        result = subprocess.run(["cargo", "test", "--locked", "-p", "kinora", "--lib",
                                 "rd_https_handoff", "--", "--ignored"],
                                env=env, stdout=subprocess.PIPE, text=True)
        print(result.stdout)
        result.check_returncode()
        assert "1 passed" in result.stdout


if __name__ == "__main__":
    main()

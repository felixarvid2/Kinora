"""Serve the Cast fixture over local HTTPS with one expiring media link."""
import http.server
import os
from pathlib import Path
import re
import ssl
import subprocess
import tempfile
import threading


class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/gone":
            return self.send_error(410)
        if self.path not in ("/old", "/new") and self.path not in self.server.reads:
            return self.send_error(404)
        if self.path == "/old":
            if self.server.used:
                return self.send_error(410)
            self.server.used = True
        size = self.server.movie.stat().st_size
        start, end = 0, size - 1
        byte_range = self.headers.get("Range")
        if byte_range:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", byte_range)
            if not match:
                return self.send_error(416)
            start, end = int(match[1]), int(match[2] or end)
            if not 0 <= start <= end < size:
                return self.send_error(416)
        sent = 0
        try:
            self.send_response(206 if byte_range else 200)
            if byte_range:
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            self.send_header("Content-Length", str(end - start + 1))
            self.send_header("Content-Type", "video/x-matroska")
            self.end_headers()
            with self.server.movie.open("rb") as movie:
                movie.seek(start)
                while start <= end:
                    block = movie.read(min(end - start + 1, 65536))
                    if not block:
                        break
                    self.wfile.write(block)
                    start += len(block)
                    sent += len(block)
        except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
            pass  # The player cancels its probe when it seeks.
        finally:
            if self.path in self.server.reads:
                with self.server.lock:
                    self.server.reads[self.path].append(sent)


def main():
    movie = Path(os.environ["KINORA_CAST_CLOCK"]).resolve(strict=True)
    with tempfile.TemporaryDirectory() as work, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        cert, key = Path(work) / "cert.pem", Path(work) / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1",
                        "-keyout", key, "-out", cert], check=True, stderr=subprocess.DEVNULL)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        server.socket = context.wrap_socket(server.socket, server_side=True)
        server.movie, server.used = movie, False
        server.lock, server.reads = threading.Lock(), {"/plain": [], "/segments": []}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            # Exercise direct HTTPS separately from the native RD reader.
            url = f"https://127.0.0.1:{server.server_port}/new"
            source = ["-tls_verify", "1", "-ca_file", cert, "-i", url]
            ffmpeg = ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-rw_timeout", "15000000"]
            frame = subprocess.check_output(ffmpeg + ["-ss", "1740"] + source + [
                "-map", "0:v", "-frames:v", "1", "-vf", "crop=16:16:16:24", "-pix_fmt", "gray", "-f", "rawvideo", "-"])
            assert len(frame) == 256 and min(frame) >= 243
            out = subprocess.check_output(ffmpeg + source + [
                "-t", "3600", "-map", "0:v", "-map", "0:4", "-c", "copy", "-f", "null", "-",
                "-map", "0:2", "-f", "webvtt", "pipe:1"])
            assert b"Svenska 29:00" in out and b"Svenska 60:00" in out
            print("Direct HTTPS seek, audio, video and Swedish text passed", flush=True)
            subprocess.run(["cargo", "test", "--locked", "-p", "kinora-network", "-p", "kinora-server",
                            "-p", "kinora-torrent", "--lib", "https_rd_episode", "--", "--ignored", "--nocapture"],
                           env=dict(os.environ, KINORA_CLOCK_PORT=str(server.server_port), KINORA_CLOCK_CERT=str(cert)),
                           check=True)
            assert server.used
            for path, label in [("/plain", "Player reader"), ("/segments", "Server Cast reader")]:
                with server.lock:
                    reads = list(server.reads[path])
                assert reads
                print(f"{label}, 12 adjacent 4-second segments: {len(reads)} HTTPS responses, "
                      f"{sum(reads) / 2**20:.2f} MiB written (including cancelled read-ahead)")
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()

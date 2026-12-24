// Shares a file, or a folder's files, over BitTorrent for a test: a tracker that knows a single
// peer, the .torrent file, and aria2c as that peer. Nothing outside this
// computer takes part.
//
//   const share = await shareTorrent(file, { host: "10.0.2.2" });
//   share.torrent, share.magnet   // what a stream plugin would find
//   share.stop();
//
// `host` is this computer's IPv4 address as the app sees it.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

const PIECE = 1 << 16;

/** Bencoding; the keys of a dictionary have to be in order. */
function bencode(v) {
  if (typeof v === "number") return Buffer.from(`i${v}e`);
  if (typeof v === "string") v = Buffer.from(v);
  if (Array.isArray(v)) return Buffer.concat([Buffer.from("l"), ...v.map(bencode), Buffer.from("e")]);
  if (Buffer.isBuffer(v)) return Buffer.concat([Buffer.from(`${v.length}:`), v]);
  return Buffer.concat([Buffer.from("d"), ...Object.keys(v).sort().flatMap((k) => [bencode(k), bencode(v[k])]), Buffer.from("e")]);
}

export async function shareTorrent(file, { host = "127.0.0.1", port = 8091, peerPort = 6891 } = {}) {
  const inside = statSync(file).isDirectory() ? readdirSync(file).sort() : null;
  const parts = inside ? inside.map((name) => readFileSync(join(file, name))) : [readFileSync(file)];
  const data = Buffer.concat(parts);
  const pieces = [];
  for (let at = 0; at < data.length; at += PIECE) pieces.push(createHash("sha1").update(data.subarray(at, at + PIECE)).digest());
  const name = basename(file);
  const size = inside ? { files: inside.map((name, i) => ({ length: parts[i].length, path: [name] })) } : { length: data.length };
  const info = { ...size, name, "piece length": PIECE, pieces: Buffer.concat(pieces) };
  const announce = `http://${host}:${port}/announce`;
  const torrent = bencode({ announce, info });
  const hash = createHash("sha1").update(bencode(info)).digest("hex");
  const peer = Buffer.from([...host.split(".").map(Number), peerPort >> 8, peerPort & 255]);

  const web = createServer((req, res) => {
    if (req.url.startsWith("/announce")) return res.end(bencode({ interval: 60, peers: peer }));
    if (req.url === "/film.torrent") return res.end(torrent);
    res.writeHead(404).end();
  });
  await new Promise((ok, no) => web.once("error", no).listen(port, "0.0.0.0", ok));

  const saved = join(mkdtempSync(join(tmpdir(), "kinora-torrent-")), "film.torrent");
  writeFileSync(saved, torrent);
  const seeder = spawn(
    "aria2c",
    ["--seed-ratio=0", "--check-integrity=true", `--listen-port=${peerPort}`, "--enable-dht=false", "--enable-dht6=false", "--bt-enable-lpd=false",
      "--file-allocation=none", "--console-log-level=warn", "--summary-interval=0", `--dir=${dirname(file)}`, saved],
    { stdio: ["ignore", "inherit", "inherit"] },
  );
  const stop = () => {
    seeder.kill();
    web.close();
    web.closeAllConnections();
  };
  await new Promise((ok, no) => {
    seeder.once("error", no);
    seeder.once("exit", (code) => no(new Error(`aria2c ended with ${code}`)));
    setTimeout(ok, 1500);
  }).catch((e) => {
    stop();
    throw e;
  });
  return { torrent: `http://${host}:${port}/film.torrent`, magnet: `magnet:?xt=urn:btih:${hash}&dn=${encodeURIComponent(name)}&tr=${encodeURIComponent(announce)}`, stop };
}

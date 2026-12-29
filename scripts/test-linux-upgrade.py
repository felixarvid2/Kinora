#!/usr/bin/env python3
"""Exercise the previous and candidate packages in the same disposable library."""
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time


def run(*cmd):
    subprocess.run(cmd, check=True)


def play(root, flatpak):
    if flatpak:
        run("dbus-run-session", "--", "scripts/test-flatpak.sh", "--wayland", str(root))
        return
    clip = root / "test.mkv"
    run("ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=15",
        "-t", "10", "-c:v", "libx264", str(clip))
    previous = 0
    database = root / "library.db"
    if (root / "library.db.restore").exists():
        database = root / "library.db.restore"
    if database.exists():
        with sqlite3.connect(database) as db:
            previous = db.execute("SELECT coalesce(max(rowid),0) FROM watch_history").fetchone()[0]
        db.close()
    with subprocess.Popen(["kinora", str(clip)], env={**os.environ, "KINORA_DATA_DIR": str(root)}) as app:
        try:
            for _ in range(90):
                time.sleep(1)
                assert app.poll() is None, "app exited before playback"
                # The old live database already contains the second play.
                # Wait until startup has moved the backup into place.
                if (root / "library.db.restore").exists():
                    continue
                try:
                    with sqlite3.connect((root / "library.db").as_uri() + "?mode=ro", uri=True) as db:
                        if db.execute("SELECT 1 FROM watch_history WHERE rowid>? AND completed=1 AND location=?",
                                      (previous, str(clip))).fetchone():
                            return
                except sqlite3.OperationalError:
                    pass  # The first start creates the database and migrates it.
            raise TimeoutError("installed package did not finish playback")
        finally:
            app.terminate()


def test(root, package):
    flatpak = package.endswith(".flatpak")
    suffix = "x86_64.flatpak" if flatpak else "amd64.deb"
    baseline = "./Kinora_2.9.1_" + suffix
    run("scripts/previous-package.sh", suffix, baseline)
    location = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1"
    slot = "queue/" + location
    value = json.dumps(dict(kind="queue", location=location, rank=7))
    library = root / "library.db"
    for stage, installer in [("seed", baseline), ("upgrade", package), ("restore", None)]:
        if installer:
            if flatpak:
                run("flatpak", "install", "--user", "--noninteractive", "--reinstall", "--bundle", installer)
            else:
                run("sudo", "apt-get", "install", "-y", installer)
        play(root, flatpak)
        (root / "test.mkv").unlink()
        with sqlite3.connect(library) as db:
            if stage == "seed":
                db.execute("INSERT INTO libraries(name,kind,created_at,updated_at) VALUES('Before','movies',1,1)")
                db.execute("INSERT INTO playback_positions(user_id,location,position_ms,duration_ms,updated_at) "
                           "VALUES(1,?,1740000,3600000,1)", (location,))
                db.execute("INSERT INTO profile_entries VALUES(1,?,1,?)", (slot, value))
                db.commit()
                with sqlite3.connect(root / "before.db") as backup:
                    db.backup(backup)
            assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
            assert db.execute("SELECT 1 FROM libraries WHERE name='Before'").fetchone()
            assert db.execute("SELECT position_ms FROM playback_positions WHERE location=?", (location,)).fetchone() == (1740000,)
            assert db.execute("SELECT payload FROM profile_entries WHERE slot=?", (slot,)).fetchone() == (value,)
            # Each invocation must have played the movie, even after restore.
            assert db.execute("SELECT count(*) FROM watch_history WHERE completed=1").fetchone()[0] == (1 if stage == "seed" else 2)
            if stage == "upgrade":
                db.execute("DELETE FROM profile_entries WHERE slot=?", (slot,))
                shutil.copyfile(root / "before.db", root / "library.db.restore")
            if stage == "restore":
                assert not (root / "library.db.restore").exists()
                assert list(root.rglob("library-before-restore-*.db"))
        db.close()
        print("PASS", stage, suffix, flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        test(Path(work), sys.argv[1])

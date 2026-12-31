#!/usr/bin/env python3
"""Offline verification of the optional server updater. No host package changes."""
from pathlib import Path
import hashlib
import json
import runpy
import subprocess as sp
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1]/"packaging/server/debian/update/kinora-server-update"
update = runpy.run_path(str(SCRIPT))["package"].__globals__


def assets(payload):
    name = "kinora-server_3.4.0_amd64.deb"
    checks = (hashlib.sha256(payload).hexdigest()+"  "+name+"\n").encode()
    files={name:payload,"SHA256SUMS.txt":checks}
    release={"tag_name":"v3.4.0","draft":False,"prerelease":False,"assets":[]}
    for path,body in files.items():
        release["assets"].append({
            "name":path,"browser_download_url":update["ASSETS"]+"v3.4.0/"+path,
            "size":len(body), "digest":"sha256:"+hashlib.sha256(body).hexdigest()
        })
    return release, files


class Checks(unittest.TestCase):
    def test_only_newer_stable(self):
        meta,_=assets(b"abc")
        self.assertTrue(update["newer"](update["release"](meta),"3.4.0~rc.1"))
        self.assertFalse(update["newer"]("3.4.0","3.4.0"))
        self.assertFalse(update["newer"]("3.4.0","3.5.0"))
        for change in ({"tag_name":"v3.5.0-rc.2"},{"draft":True},{"prerelease":True},{"tag_name":"v3.4/0"}):
            with self.assertRaises(ValueError):
                update["release"]({**meta,**change})

    def test_real_debian_metadata_and_digest(self):
        with TemporaryDirectory() as d:
            root=Path(d)
            tree=root/"pkg"/"DEBIAN"
            tree.mkdir(parents=True)
            tree.chmod(0o755)
            (tree/"control").write_text("Package: kinora-server\nArchitecture: amd64\nVersion: 3.4.0\n"
                                        "Maintainer: Test <test@localhost>\nDescription: fixture\n")
            pkg=root/"example.deb"
            sp.run(["dpkg-deb","--root-owner-group","--build",str(tree.parent),str(pkg)],check=True)
            meta,files=assets(pkg.read_bytes())
            with patch.dict(update,fetch=lambda url,cap:files[url.rsplit("/",1)[1]]):
                self.assertEqual(update["package"](meta,root).read_bytes(),pkg.read_bytes())
                for field,value in (("digest","sha256:"+"0"*64),("size",1),("browser_download_url","https://example.com/a")):
                    fake=json.loads(json.dumps(meta))
                    fake["assets"][0][field]=value
                    with self.assertRaises(ValueError):
                        update["package"](fake,root)
                files["SHA256SUMS.txt"]=b"f"*64+files["SHA256SUMS.txt"][64:]
                meta["assets"][1]["digest"]="sha256:"+hashlib.sha256(files["SHA256SUMS.txt"]).hexdigest()
                with self.assertRaisesRegex(ValueError,"release checksum"):
                    update["package"](meta,root)

    def test_failed_backup_aborts_install_and_restores_running_state(self):
        calls=[]
        def run(args,**kwargs):
            calls.append(args[0])
            if "backup" in args:
                raise RuntimeError("full disk")
            return sp.CompletedProcess(args,0)
        with patch.dict(update,installed=lambda:"3.3.0",newer=lambda v,c: True),\
                patch.object(sp,"check_output",return_value=""),patch.object(sp,"run",run):
            with self.assertRaises(RuntimeError):
                update["install"](Path("/unused"),"3.4.0")
        self.assertEqual(calls,["systemctl","systemctl","runuser","systemctl"])


if __name__=="__main__":
    unittest.main()

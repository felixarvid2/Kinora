# Starts Orca with its debug file line-buffered, so the file is complete when
# Orca is stopped (Orca writes it buffered and is stopped with a signal).
import builtins
import runpy
import sys

_open = builtins.open
_debug = sys.argv[1]


def _open_line_buffered(f, mode="r", *args, **kwargs):
    if f == _debug and "w" in mode:
        return _open(f, mode, buffering=1)
    return _open(f, mode, *args, **kwargs)


builtins.open = _open_line_buffered
sys.argv = ["orca", "--replace", f"--debug-file={_debug}"]
runpy.run_path("/usr/bin/orca", run_name="__main__")

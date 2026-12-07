#!/usr/bin/env python3
"""Stand-in for the Apiferry desktop app when it can't be built locally.

Starts apiferry-server on a private port and shows its UI in a WebKitGTK 4.1 window:
the same web engine Tauri uses on Linux. A Python + PyGObject wrapper is heavier than
Tauri's Rust shell, so numbers measured with this are, if anything, too high.

  python3 scripts/webview-shell.py [path/to/apiferry-server] [data-dir]
"""
import os, signal, subprocess, sys, time, urllib.request

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import Gtk, WebKit2, GLib  # noqa: E402

here = os.path.dirname(os.path.abspath(__file__))
server = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "target", "release", "apiferry-server")
data = sys.argv[2] if len(sys.argv) > 2 else os.path.expanduser("~/.cache/apiferry-bench")
port = "18793"
srv = subprocess.Popen([server, "--host", "127.0.0.1", "--port", port, "--data", data],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
url = f"http://127.0.0.1:{port}/"
for _ in range(200):  # wait until it answers (normally a few ms)
    try:
        urllib.request.urlopen(url, timeout=0.2)
        break
    except Exception:
        time.sleep(0.01)

win = Gtk.Window(title="Apiferry")
win.set_default_size(1280, 800)
view = WebKit2.WebView()
view.load_uri(url)
win.add(view)


def quit_all(*_):
    srv.terminate()
    Gtk.main_quit()


win.connect("destroy", quit_all)
GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, quit_all)
win.show_all()
Gtk.main()

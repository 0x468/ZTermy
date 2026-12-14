"""Create a fresh Motty 0.4.77 benchmark profile. Never open an existing profile."""

import json
from pathlib import Path
import sqlite3
import sys


directory = Path(sys.argv[1])
shell = sys.argv[2].lower()
directory.mkdir()

# Motty configstore v1, internal/configstore/store.go. The app fills in its own
# device metadata on first use.
state = {
    "local_shell_args": {shell: "/D"},
    "local_startup_commands": {shell: sys.stdin.buffer.read().decode("utf-8").strip()},
    "terminal_font_size": 15,
    "terminal_line_height_percent": 130,
    "close_action": "quit",
    "keep_windows_on_exit": "never",
    "close_window_confirm": "off",
    "terminal_close_confirm": "off",
    "update_check": "off",
}
window = {"window_width": int(sys.argv[3]), "window_height": int(sys.argv[4])}
db = sqlite3.connect(directory / "config.db")
with db:
    db.executescript("""
        CREATE TABLE records (kind TEXT NOT NULL, id TEXT NOT NULL, stamp TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0, payload BLOB, PRIMARY KEY(kind, id)) WITHOUT ROWID;
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
        CREATE TABLE local (key TEXT PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID;
        PRAGMA user_version = 1;
    """)
    for key, settings in (("state", state), ("window-1", window)):
        db.execute("INSERT INTO local VALUES (?, ?)", (key, json.dumps(settings).encode()))
db.close()

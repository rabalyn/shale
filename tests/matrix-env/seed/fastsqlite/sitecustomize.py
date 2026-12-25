"""Only for a filling ahead (scripts/perf-memory/prefill.py): Synapse's sqlite does not wait for the disk after each commit. A crash can lose the data, and a copy
that was not filled completely is never used. Off unless SHALE_MATRIX_ENV_PYTHONPATH names this folder."""
import sqlite3

_connect = sqlite3.connect


def connect(*args, **kwargs):
    db = _connect(*args, **kwargs)
    db.execute("PRAGMA synchronous=OFF")
    return db


sqlite3.connect = connect

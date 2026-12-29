### Changed

- **A signed-in Matrix account no longer keeps threads busy at rest**: the room list was read again from the SDK's stores every 3 seconds, which woke the Matrix thread and kept a pool of up to about 80 database threads (named `tokio-rt-worker`) alive. It is now read when something changes (the room list, the spaces, the push rules, saved message keys). The pool for the SDK's database work has at most 4 threads (`shale-matrix-db`), and each database of an account keeps at most 4 connections (CHAT-325, PERF-026, #1134).

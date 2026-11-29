### Security

- A program Shale starts on outside data (pandoc, ffmpeg, the TeX programs) can no longer make a unix socket on Linux: a seccomp filter refuses `socket(AF_UNIX)` and `io_uring_setup`. Landlock does not stop a connection to a socket with a path, so a crafted file that took over such a program could reach the session's D-Bus and have it start a program with no sandbox. A policy opts in only for a program that talks to a daemon of the person (SEC-060).

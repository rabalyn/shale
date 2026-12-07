### Fixed

- On Windows, `ffmpeg` and `ffprobe` installed through Scoop or Chocolatey (small shim programs that start the real one from another folder) work again for video and sound: a shim runs at the low integrity level, and a program found through a link (winget) is started as the file the link points to (SEC-060, SEC-B14).
- On Windows, a download from a mirror on this computer (`localhost`, `127.0.0.1`) works in the sandbox again (SEC-060).

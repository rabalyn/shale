### Fixed

- On Windows, a program that runs in the AppContainer with a cleaned environment (`curl` for downloads, `ffmpeg` and `ffprobe`, the helpers of add-ons) now starts: Windows refuses to start any program in a container whose environment has no `LOCALAPPDATA`, so Shale sets it to the system's folder for the start (SEC-060, SEC-B14).

### Fixed

- A Git LFS download can no longer leave a cut-off media file that the next sync would send to your other computers: Shale writes each file itself and checks its size and SHA-256 first (#1582).

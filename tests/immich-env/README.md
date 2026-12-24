# Immich test environment

Immich 4.0 (server, PostgreSQL with VectorChord, Valkey; no machine-learning image), pinned by tag and digest, on
`http://127.0.0.1:18135`. It is the server of the env suite `immich_env` (`src/link_env_tests/immich_env.rs`, and `immich_env/note.rs` for the
download into a note of a whole window): the real helper `shale-source-immich`, started by the real host, against this Immich. Machine learning, the version check, the map and the database
backup are off (`immich.json`); telemetry is off by default. All data is invented.

```sh
tests/immich-env/immich-env.sh up       # start and seed
cargo build --locked -p shale-addon-immich
cargo test --locked -- --ignored immich_env --test-threads=1
tests/immich-env/immich-env.sh reset    # remove the containers, the volumes and the keys
```

The admin `admin@example.org` / `Shale-Test-Admin-Pw-1` is made by the seed through the API. The seed writes to `.work/tokens.env`
(git-ignored, removed by `down` and `reset`) these API keys: `IMMICH_FULL` (`asset.read`, `asset.view`, `asset.download`,
`album.read`), `IMMICH_READ_ONLY` (`asset.read`), `IMMICH_VIEW` (`asset.read`, `asset.view`: a key without download) and
`IMMICH_DELETED` (made and deleted again; Immich's keys do not expire), and the ids of the pictures.

## The pictures

`fixtures/` holds them, all made by `make_fixtures.sh` (ImageMagick, libheif's `heif-enc`, ffmpeg, exiftool); they are committed and
nobody has to run the script. They are colour gradients with invented camera data, so there is no foreign licence.

| File | What it is for |
| --- | --- |
| `lantern-harbour.jpg` | 4400 x 1100, camera data and a place (Greenwich) in EXIF and XMP: every size and location |
| `lantern-orchard.heic` | 2400 x 1600 with the same data: a format Shale cannot open |
| `lantern-meadow.png`, `lantern-river.webp`, `lantern-spin.gif` | the other picture types; the GIF has three frames |
| `lantern-tower.jpg` | gets the description |
| `lantern-river.webp` (again) | gets a description with accents, searched without them (IMM-014) |
| `lantern-square.jpg` | goes into the album "Lantern Walk" |
| `lantern-discarded.jpg` | goes into the trash: no search may find it |
| `lantern-clip.mp4` | a video: only linked |

`SHALE_IMMICH_ENV_COMPOSE` overrides the compose command, `SHALE_IMMICH_ENV_WAIT` the seconds `up` waits for Immich (600).

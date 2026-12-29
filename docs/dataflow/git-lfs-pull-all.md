# Git LFS pull of everything dataflow

Every LFS file of the repository fetched and put in place, the setting `always` after a sync (`lfs::pull_all` in `src/git/lfs.rs`, SYNC-020). The diagram is recorded from a real run against real `git`, git-lfs and a local bare repository (DEV-026).

To regenerate it after a change: `SHALE_UPDATE_DATAFLOW=1 cargo test dev_029_dataflow_of_setting_lfs`, and commit the result.

<!-- dataflow:begin git_lfs_pull_all -->
```mermaid
sequenceDiagram
    participant sync
    participant remote
    sync->>remote: pull
```
<!-- dataflow:end git_lfs_pull_all -->

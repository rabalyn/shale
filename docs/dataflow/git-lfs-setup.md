# Git LFS setup dataflow

Setting Git LFS up in a vault (`lfs::setup` in `src/gitsync/lfs.rs`): it installs the filter for this repository, writes the media block of `.gitattributes` and converts the media files that are already tracked, in a commit of its own. The diagram is recorded from a real run against real `git` and git-lfs (DEV-026).

To regenerate it after a change: `SHALE_UPDATE_DATAFLOW=1 cargo test dev_029_dataflow_of_setting_lfs`, and commit the result.

<!-- dataflow:begin git_lfs_setup -->
```mermaid
sequenceDiagram
    participant sync
    participant git
    participant vault
    sync->>git: install
    sync->>vault: attributes
    sync->>git: convert
    sync->>git: commit
```
<!-- dataflow:end git_lfs_setup -->

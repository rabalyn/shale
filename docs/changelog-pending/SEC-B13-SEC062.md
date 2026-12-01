### Security

- **Every program Shale starts on outside data runs confined or says why not** (SEC-062): the lanes above together mean no start of an external program is left without a sandbox policy or a named reason, and every importer has size budgets and inert output. Still open: on Windows only writes are confined (and only for programs that write to temporary folders), the macOS sandbox profiles are not yet run on a real macOS, and programs that need your own home or keys (the file opener, the updater, `ssh-keygen`, `ssh-add`, `secret-tool`) run as you.

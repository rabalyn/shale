### Fixed

- A sync stops with words, before it looks at any file, when another device sends a file under a name that git keeps for itself (such as `git~1`), on every system (#1575).
- On Windows a file name that is too long is now explained as such when a sync cannot take it (#1575).
- On Windows, building a LaTeX template set names the same wrong file as on Linux (#1575).

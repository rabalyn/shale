### Fixed

- On some Windows systems every upload to a Git LFS server was made twice, because Shale's confined curl may not open the null device there. The answers that nobody reads no longer go there (#1575).

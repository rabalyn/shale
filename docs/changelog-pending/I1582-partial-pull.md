### Fixed

- **A pull that could not write every file no longer deletes notes** (#1582): when git failed or was ended while it wrote the files of a sync (a full disk, a locked file, a failing filter), the next sync could commit the files that were not written as deleted and send that to the other devices. Now the files are put back, and nothing is committed or sent until they are right. With sync switched off, the file history does the same before it keeps a version. A file that another program saves at the very moment Shale puts it back or downloads it stays.

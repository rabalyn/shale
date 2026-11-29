### Changed

- **Windows: programs run at a low integrity level.** The programs Shale starts on outside data (those with a confinement policy) now start through Shale itself, which lowers its own token to the low integrity level, drops its privileges and ends the program when Shale's helper ends. A confined program can no longer write outside the work folders of its policy. Reading files and the network are not confined on Windows yet; Settings → Help says "partly confined" (SEC-060, SEC-061, ADR-0054).

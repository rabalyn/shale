### Changed

- Every external program is now started in one place that either confines it with a policy (files, network and ports, a CPU, file-size and memory budget, a clean environment; Landlock and a network namespace on Linux, `sandbox-exec` on macOS) or names why it runs unconfined. A test keeps the list of programs that still run unconfined from growing (SEC-060).
- Settings → Help shows whether the programs Shale starts are confined on this system, and the first program of a session that could not be confined raises a notice that names it (SEC-061). Windows programs are confined for writes only (see the Windows entry).

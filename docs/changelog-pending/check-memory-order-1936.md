### Internal

- The full check waits for the real-server suites before it compiles the program again with its tests, takes each test server down when its last suite has ended, and leaves no server running when it is stopped (#1936).

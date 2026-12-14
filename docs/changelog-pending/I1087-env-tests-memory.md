### Internal

- The real-server test job of the CI builds with two compile jobs and without line tables for the workspace crates, because its compiler was killed for lack of memory on the runner in a cold build (#1087).

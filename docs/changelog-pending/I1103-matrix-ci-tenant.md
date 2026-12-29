### Internal

- The Matrix real-server tests of the CI have accounts and saved sessions of their own, so the tests that need a second user run there instead of being skipped (#1103). Until the CI's accounts are seeded once, those tests still say so.

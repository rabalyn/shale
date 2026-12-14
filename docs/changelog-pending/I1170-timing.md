### Internal

- A new check (`tests/test_timing.rs`) fails when a test asserts that something took less than a few seconds, and the tests it found now count work or wait for a condition, so that they hold on a busy machine (#1170).

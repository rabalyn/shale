### Internal

- The Matrix client moves into its own crate, `shale-addon-matrix`, which is both a library and the helper program `shale-source-matrix` (#1021). The helper answers the chat requests of protocol 1.2, takes the sign-in session from the host, and reaches the network only through its own limited route. This build still runs it inside the program and does not yet connect the chat window to it.

# NetBox test environment

NetBox 4.7 (netbox-docker 5.1.2) with PostgreSQL and Valkey, pinned by tag and digest, on `http://127.0.0.1:18120`. It is the
server of the env suite `netbox_env` (`src/link_env_tests/netbox_env.rs`): the real helper `shale-source-netbox`, started by the
real host, against this NetBox. No rqworker (nothing here needs one), no release check, no census. All data is invented; addresses
are from the documentation ranges.

```sh
tests/netbox-env/netbox-env.sh up       # start and seed; the first start migrates the database (some minutes)
cargo build --locked -p shale-addon-netbox
cargo test --locked -- --ignored netbox_env --test-threads=1
tests/netbox-env/netbox-env.sh reset    # remove the containers, the volumes and the tokens
```

The admin `admin` / `Shale-Test-Admin-Pw-1` and its token are fixed in `compose.yaml`. The seed makes the users `shale-viewer` (may
view the eleven types) and `shale-partial` (devices and sites only), and writes their tokens to `.work/tokens.env` (git-ignored,
removed by `down` and `reset`): a v2 token, a v1 token, a token that has expired, and the partial user's.

The data: one device, virtual machine, rack, site, cluster, tenant and circuit, four locations (a floor, a hall and two rooms of one name), two prefixes, four addresses (IPv4 and IPv6) and two
VLANs both named `lantern-users`. Every name carries the word `lantern`.

`SHALE_NETBOX_ENV_COMPOSE` overrides the compose command, `SHALE_NETBOX_ENV_WAIT` the seconds `up` waits for NetBox (900).

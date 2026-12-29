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

## The uneven inventory

`seed_uneven.py` (#1737) adds a second, deliberately untidy inventory, as real ones are. `up` does not run it, and `down` and `reset`
treat it like the other data. It only adds what is missing: it deletes nothing and changes nothing that is there (but it gives a device
without a primary address the one it made for it). Sites `C3` (site, building, floor, room) and `D4` (site, room), 218 devices:

| Rooms | What they hold |
| --- | --- |
| `C3\|10/101`, `D4\|01` | complete: types, roles, serials, asset tags, ports, typed and labelled cables, VLANs per port, addresses, modules (one bay empty), rack positions |
| `C3\|10/103`, `D4\|02` | imported: 32 and 28 devices with a bare name (`PC-01`, `pc-02`) and a generic type |
| `C3\|10/104`, `C3\|20/202`, `D4\|03` | half documented: ports without cables, a cable with only a label, a port marked connected, names written in several ways |
| `C3\|20/201` | 120 devices, for paging |

Also: the same names and serial numbers twice, devices without a name, without a location or with the room only in the description;
links from a room straight to a switch in another room (the outlets not documented) beside one way documented through outlet and patch
panel; a `/22` with 320 addresses, an address in two VRFs, DHCP ranges; tags, two tenants and custom fields of every type. The one
required custom field is on modules, so the other seed and the tests can still make devices.

The AV device types have a model name and nothing else. `Touch 7 Control Panel` gets port templates after its devices were made:
NetBox adds the ports of a template only to devices made later, so those devices have no ports.

```sh
tests/netbox-env/netbox-env.sh uneven                            # into the running stack
python3 tests/netbox-env/seed_uneven.py http://127.0.0.1:18120 --plan   # check the data and print the counts; contacts nothing
NETBOX_SEED_TOKEN=nbt_key.secret python3 tests/netbox-env/seed_uneven.py http://127.0.0.1:8000   # another server on this machine
```

`NETBOX_SEED_TOKEN` is an admin token of that server (a v1 token works too); without it the token of this stack is used.

`SHALE_NETBOX_ENV_COMPOSE` overrides the compose command, `SHALE_NETBOX_ENV_WAIT` the seconds `up` waits for NetBox (900).

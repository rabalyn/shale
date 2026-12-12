### Changed

- **Server addresses are checked more strictly**: an address written as a plain number or in a short form (`2130706433`, `0x7f.1`, `127.1`) or with a zone (`fe80::1%eth0`) is refused instead of being interpreted, an IPv4 address inside an IPv6 one (mapped, NAT64, 6to4) is judged as the IPv4 address, and multicast, `0.0.0.0`, `::` and Teredo addresses are never connected to. One refused answer of a name refuses the whole name (#1042).

"""The self-check of the data of seed_uneven.py (--plan): NetBox's rules, so that sending cannot fail half way, and one named check for
every case the data is there to hold, so that a later change cannot lose one silently. Also the table of counts."""

import ipaddress
import json
import re
from collections import Counter

from uneven_data import AV_TYPES, BIG_PREFIX, BULK_ROOMS, LATE_TYPE, PAGING_DEVICES, PAGING_ROOM, PORT_KINDS, Ref

ALLOWED = [ipaddress.ip_network(n) for n in ["192.0.2.0/24", "198.51.100.0/24", "203.0.113.0/24", "2001:db8::/32", "100.64.0.0/10"]]
FORBIDDEN_WORDS = ["lantern", "beacon"]
# dcim/constants.py COMPATIBLE_TERMINATION_TYPES of NetBox 4.7.7, for the three port types used here
COMPATIBLE = {
    "interface": ["interface", "circuittermination", "frontport", "rearport"],
    "frontport": ["consoleport", "consoleserverport", "interface", "frontport", "rearport", "circuittermination"],
    "rearport": ["consoleport", "consoleserverport", "interface", "frontport", "rearport", "circuittermination"],
}


def index(data, kind):
    return {entry["key"]: entry for entry in data[kind]}


def repeated(values):
    return [value for value, count in Counter(values).items() if count > 1]


def ref_key(entry, field):
    ref = entry.get(field)
    return ref.key if ref else None


def low(text):
    return text.lower() if text else text


def walk(value):
    """Every leaf of the data; a Ref is a leaf."""
    if isinstance(value, Ref):
        yield value
    elif isinstance(value, dict):
        for inner in value.values():
            yield from walk(inner)
    elif isinstance(value, (list, tuple)):
        for inner in value:
            yield from walk(inner)
    else:
        yield value


def ends(cable):
    return [cable[side][0]["object_id"] for side in ("a_terminations", "b_terminations")]


def ports(data):
    return {Ref(kind, entry["key"]): entry for kind in PORT_KINDS for entry in data[kind]}


def cabled(data):
    return {end for cable in data["cables"] for end in ends(cable)}


def room_of(entry):
    return ref_key(entry, "location")


def devices_in(data, room):
    return [d for d in data["devices"] if room_of(d) == room]


def device_of_port(data, ref):
    return index(data, "devices")[ports(data)[ref]["device"].key]


# --- NetBox's rules ------------------------------------------------------------------------------------------------------------------


def broken_references(data):
    keys = {kind: set(index(data, kind)) for kind in data}
    for leaf in walk(data):
        if isinstance(leaf, Ref) and leaf.key not in keys.get(leaf.kind, ()):
            yield f"reference to nothing: {leaf.kind} {leaf.key}"


def broken_names(data):
    for kind, entries in data.items():
        yield from (f"{kind}: key twice: {key}" for key in repeated(e["key"] for e in entries))
        for entry in entries:
            for field in ("name", "model", "label", "serial"):
                if field in entry and entry[field] != entry[field].strip():
                    yield f"{kind} {entry['key']}: NetBox trims the blank at the end of its {field}"
    device_names = [(low(d["name"]), ref_key(d, "site"), ref_key(d, "tenant")) for d in data["devices"] if "name" in d]
    yield from (f"device name twice in a site and tenant: {n}" for n in repeated(device_names))
    places = data["buildings"] + data["floors"] + data["rooms"]
    for field in ("name", "slug"):
        yield from (f"location {field} twice below one parent: {n}" for n in repeated((ref_key(p, "site"), ref_key(p, "parent"), low(p[field])) for p in places))
    for kind in ["tags", "tenants", "manufacturers", "roles", "sites"]:
        for field in ("name", "slug"):
            yield from (f"{kind}: {field} twice: {n}" for n in repeated(low(e[field]) for e in data[kind]))
    yield from (f"device type twice: {n}" for n in repeated((ref_key(t, "manufacturer"), t["model"]) for t in data["device_types"]))
    for kind in [*PORT_KINDS, "module_bays"]:
        yield from (f"{kind}: name twice on a device: {n}" for n in repeated((ref_key(e, "device"), low(e["name"])) for e in data[kind]))
    for kind in ["devices", "modules"]:
        yield from (f"{kind}: asset tag twice: {n}" for n in repeated(e["asset_tag"] for e in data[kind] if "asset_tag" in e))
    for field in ("vid", "name"):
        yield from (f"VLAN {field} twice in a group: {n}" for n in repeated((ref_key(v, "group"), v[field]) for v in data["vlans"] if "group" in v))


def broken_networks(data):
    yield from (f"prefix twice in a VRF: {n}" for n in repeated((ref_key(p, "vrf"), p["prefix"]) for p in data["prefixes"]))
    plain = [(ref_key(a, "vrf"), a["address"]) for a in data["addresses"] if a.get("role") != "vip"]
    yield from (f"address twice in a VRF: {n}" for n in repeated(plain))
    for entry in data["addresses"]:
        if str(ipaddress.ip_interface(entry["address"])) != entry["address"]:
            yield f"address not in NetBox's spelling: {entry['address']}"
        if "dns_name" in entry and not re.fullmatch(r"[0-9a-z_-]+(\.[0-9a-z_-]+)*", entry["dns_name"]):
            yield f"DNS name NetBox refuses: {entry['dns_name']}"
    for span in data["ip_ranges"]:
        first, last = (ipaddress.ip_interface(span[f]).ip for f in ("start_address", "end_address"))
        inside = [a["key"] for a in data["addresses"] if "vrf" not in a and ipaddress.ip_interface(a["address"]).version == 4 and first <= ipaddress.ip_interface(a["address"]).ip <= last]
        if span["mark_populated"] and inside:
            yield f"address inside a range marked populated: {inside}"


def broken_cables(data):
    used = [end for cable in data["cables"] for end in ends(cable)]
    yield from (f"cable end used twice: {end.key}" for end in repeated(used))
    known = ports(data)
    for cable in data["cables"]:
        a, b = (cable[side][0]["object_type"].split(".")[1] for side in ("a_terminations", "b_terminations"))
        if b not in COMPATIBLE.get(a, []):
            yield f"these ports may not be connected: {a} and {b} ({cable['key']})"
        for end in ends(cable):
            if end not in known:
                yield f"cable to no port: {end.key}"
            elif known[end].get("mark_connected"):
                yield f"cable to a port marked connected: {end.key}"


def broken_placement(data):
    rooms, racks, vlans = index(data, "rooms"), index(data, "racks"), index(data, "vlans")
    for d in data["devices"]:
        if "location" in d and ref_key(rooms[room_of(d)], "site") != ref_key(d, "site"):
            yield f"device {d['key']}: room of another site"
        if "rack" in d and ref_key(racks[d["rack"].key], "location") != room_of(d):
            yield f"device {d['key']}: rack of another room"
    yield from (f"two devices at one rack position: {n}" for n in repeated((d["rack"].key, d["position"]) for d in data["devices"] if "rack" in d))
    devices = index(data, "devices")
    for port in data["interfaces"]:
        site = ref_key(devices[port["device"].key], "site")
        for vlan in [port.get("untagged_vlan"), *port.get("tagged_vlans", [])]:
            if vlan and ref_key(vlans[vlan.key], "site") not in (None, site):
                yield f"port {port['key']}: VLAN of another site"


def broken_words(data):
    for leaf in walk(data):
        if isinstance(leaf, Ref):
            leaf = leaf.key
        if not isinstance(leaf, str):
            continue
        if any(word in leaf.lower() for word in FORBIDDEN_WORDS):
            yield f"word of the other seed: {leaf}"
        if leaf.lower().startswith("a1"):
            yield f"name of the other seed's site: {leaf}"
        for found in re.findall(r"(?<![\w.])(?:\d{1,3}\.){3}\d{1,3}(?![\w.])|2[0-9a-f]{3}:[0-9a-f:]*:[0-9a-f]*", leaf):
            if not any(ipaddress.ip_address(found) in net for net in ALLOWED):
                yield f"address outside the ranges: {found}"
    for port in data["interfaces"]:
        if "mac_address" in port and not port["mac_address"].startswith("02:00:5e:"):
            yield f"MAC without the local prefix: {port['mac_address']}"


RULES = [broken_references, broken_names, broken_networks, broken_cables, broken_placement, broken_words]


# --- the cases ------------------------------------------------------------------------------------------------------------------------


def complete_rooms(data):
    with_ports = {p["device"].key for p in ports(data).values()}
    for room in ["c3-101", "d4-01"]:
        devices = devices_in(data, room)
        if len(devices) < 8 or any(not all(f in d for f in ("role", "serial", "asset_tag")) or d["key"] not in with_ports for d in devices):
            return False
    full = [c for c in data["cables"] if all(f in c for f in ("type", "color", "length", "label"))]
    return len(full) >= 10


def vlan_port_modes(data):
    modes = {(p.get("mode"), bool(p.get("untagged_vlan")), bool(p.get("tagged_vlans"))) for p in data["interfaces"]}
    return {("access", True, False), ("tagged", True, True), ("tagged-all", True, False)} <= modes


def modules_with_empty_bay(data):
    filled = {m["module_bay"].key for m in data["modules"] if "serial" in m}
    return len(filled) >= 2 and any(b["key"] not in filled for b in data["module_bays"])


def status_mix(data):
    return len({d["status"] for d in data["devices"]}) >= 7


def bulk_rooms(data):
    with_ports = {p["device"].key for p in ports(data).values()}
    for room in BULK_ROOMS:
        devices = devices_in(data, room)
        bare = all(d["status"] == "active" and "serial" not in d and "asset_tag" not in d and d["key"] not in with_ports for d in devices)
        names = [d.get("name", "") for d in devices]
        if not (25 <= len(devices) <= 40 and bare and any(n.startswith("PC-") for n in names) and any(n.startswith("pc-") for n in names)):
            return False
    return True


def half_ports_without_cables(data):
    used = cabled(data)
    return any(ref not in used and room_of(device_of_port(data, ref)) == "c3-104" for ref in ports(data))


def label_only_cable(data):
    return any("label" in c and not any(f in c for f in ("type", "color", "length")) for c in data["cables"])


def device_without_location(data):
    return any("location" not in d and "description" not in d for d in data["devices"])


def room_only_in_description(data):
    return any("location" not in d and "room D4|03" in d.get("description", "") for d in data["devices"])


def marked_connected_port(data):
    used = cabled(data)
    return any(p.get("mark_connected") and ref not in used for ref, p in ports(data).items())


def same_name_in_both_sites(data):
    # the workstations of the imported rooms share names anyway; the case is about the others
    sites = {}
    for d in (d for d in data["devices"] if d["role"].key != "workstation"):
        sites.setdefault(d.get("name"), set()).add(d["site"].key)
    return any(name and len(found) == 2 for name, found in sites.items())


def same_name_two_tenants(data):
    return bool(repeated((d["name"], d["site"].key) for d in data["devices"] if "name" in d and "tenant" in d))


def duplicate_serial(data):
    return bool(repeated(d["serial"] for d in data["devices"] if "serial" in d))


def two_nameless_devices(data):
    return len([d for d in data["devices"] if "name" not in d]) >= 2


def same_room_name_two_buildings(data):
    return bool(repeated(r["name"] for r in data["rooms"]))


def different_levels(data):
    depth = {r["site"].key: "parent" in r for r in data["rooms"]}
    return depth == {"c3": True, "d4": False} and all("parent" in f for f in data["floors"])


def plain_form(text):
    return re.sub(r"[\s-]", "", text.lower())


def misspelt_types_and_names(data):
    for entries, field in [(data["device_types"], "model"), (data["devices"], "name")]:
        texts = [e[field] for e in entries if "kes" in e.get(field, "").lower() or "kets" in e.get(field, "").lower()]
        same = Counter(plain_form(t) for t in set(texts))
        if not (same and max(same.values()) >= 3 and any(t.startswith("Ketsrel") for t in texts)):
            return False
    return True


def trailing_blank_value(data):
    return any(isinstance(v, str) and v != v.rstrip() for d in data["devices"] for v in d.get("custom_fields", {}).values())


def umlauts_and_bars(data):
    names = [d.get("name", "") for d in data["devices"]]
    return any(set(n) & set("äöüÄÖÜ") and "|" in n for n in names)


def bare_av_types(data):
    used = {d["device_type"].key for d in data["devices"]}
    templated = {t["device_type"].key for t in data["interface_templates"]}
    bare = [t for t in data["device_types"] if t["key"] in AV_TYPES and set(t) == {"key", "manufacturer", "model", "slug"}]
    words = " ".join(t["model"] for t in bare if t["key"] in used)
    kinds = ["Matrix", "Transmitter", "Receiver", "Display", "Amp", "Camera", "Microphone", "Control Panel"]
    return len(bare) >= 8 and all(k in words for k in kinds) and templated <= {LATE_TYPE}


def templates_after_devices(data):
    old = [d for d in data["devices"] if d["device_type"].key == LATE_TYPE]
    with_ports = {p["device"].key for p in ports(data).values()}
    return bool(data["interface_templates"]) and bool(old) and not any(d["key"] in with_ports for d in old)


def av_front_and_rear_ports(data):
    for kind in ["front_ports", "rear_ports"]:
        labels = {p.get("label") for p in data[kind] if p["type"] == "other"}
        if not labels:
            return False
    return {"HDMI out 1", "Speaker A"} <= {p.get("label") for p in data["rear_ports"]}


def untyped_colour_cables(data):
    return any("type" not in c and "label" in c and "color" in c for c in data["cables"])


def vlan_groups_and_globals(data):
    return len(data["vlan_groups"]) == 2 and any("group" not in v and "site" not in v for v in data["vlans"])


def same_vlan_id_in_both_groups(data):
    return bool(repeated(v["vid"] for v in data["vlans"] if "group" in v))


def same_vlan_name_two_ids(data):
    return bool(repeated(name for name, _ in {(v["name"], v["vid"]) for v in data["vlans"]}))


def vlan_with_ipv4_and_ipv6(data):
    families = {}
    for p in data["prefixes"]:
        families.setdefault(ref_key(p, "vlan"), set()).add(ipaddress.ip_network(p["prefix"]).version)
    return any(vlan and found == {4, 6} for vlan, found in families.items())


def vlan_without_prefix_and_prefix_without_vlan(data):
    used = {ref_key(p, "vlan") for p in data["prefixes"]}
    return any(v["key"] not in used for v in data["vlans"]) and None in used


def prefix_sizes(data):
    nets = [ipaddress.ip_network(p["prefix"]) for p in data["prefixes"]]
    return {(4, 22), (4, 24), (4, 26), (4, 31), (4, 32), (6, 64)} <= {(n.version, n.prefixlen) for n in nets}


def addresses_in(data, prefix):
    net = ipaddress.ip_network(prefix)
    return [ipaddress.ip_interface(a["address"]).ip for a in data["addresses"] if ipaddress.ip_interface(a["address"]).ip in net]


def paged_prefix(data):
    return len(set(addresses_in(data, BIG_PREFIX))) > 300


def used_addresses_with_gaps(data):
    hosts = sorted(set(addresses_in(data, "203.0.113.0/24")))
    return len(hosts) >= 8 and any(int(b) - int(a) > 5 for a, b in zip(hosts, hosts[1:]))


def both_kinds_of_range(data):
    return {r["mark_populated"] for r in data["ip_ranges"]} == {True, False}


def same_address_in_two_vrfs(data):
    return bool(repeated(a for a, _ in {(a["address"], a["vrf"].key) for a in data["addresses"] if "vrf" in a}))


def unassigned_address(data):
    return any("assigned_object_id" not in a and a.get("description") for a in data["addresses"])


def virtual_address_twice(data):
    return bool(repeated(a["address"] for a in data["addresses"] if a.get("role") == "vip" and "assigned_object_id" in a))


def addresses_with_dns_names(data):
    return len([a for a in data["addresses"] if "dns_name" in a and "assigned_object_id" in a]) >= 10


def with_and_without_primary(data):
    interfaces = index(data, "interfaces")
    owners = {interfaces[a["assigned_object_id"].key]["device"].key for a in data["addresses"] if "assigned_object_id" in a}
    primaries = {p["device"].key for p in data["primaries"]}
    return bool(primaries & owners) and bool(owners - primaries)


def rack_positions_and_faces(data):
    return {d.get("face") for d in data["devices"] if "rack" in d and "position" in d} == {"front", "rear"}


def missing_outlets(data):
    """A cable from a room's device straight to a switch port in another room."""
    found = 0
    for c in data["cables"]:
        a, b = (device_of_port(data, end) for end in ends(c))
        found += a["role"].key == "av-device" and b["role"].key == "av-switch" and room_of(a) != room_of(b)
    return found >= 2


def documented_outlet_way(data):
    hops = [tuple((end.kind, device_of_port(data, end)["device_type"].key) for end in ends(c)) for c in data["cables"]]
    wanted = [
        (("interfaces", "generic-pc"), ("front_ports", "outlet-1")), (("rear_ports", "outlet-1"), ("rear_ports", "panel-24")),
        (("front_ports", "panel-24"), ("interfaces", "switch-24")),
    ]
    return all(hop in hops for hop in wanted) and all("rear_ports" in p for p in data["front_ports"] if p["device"].key in ("c3-101-outlet", "c3-102-panel"))


def used_unused_and_similar_tags(data):
    used = {t.key for d in data["devices"] for t in d.get("tags", [])}
    names = [plain_form(t["name"]) for t in data["tags"]]
    return bool(used) and any(t["key"] not in used for t in data["tags"]) and bool(repeated(names))


def two_tenants(data):
    return len({d["tenant"].key for d in data["devices"] if "tenant" in d}) >= 2


def custom_field_kinds(data):
    fields = [f for f in data["custom_fields"] if f["object_types"] == ["dcim.device"]]
    kinds = {"text", "integer", "boolean", "date", "url", "select", "multiselect", "object"}
    values = {name for d in data["devices"] for name in d.get("custom_fields", {})}
    return kinds <= {f["type"] for f in fields} and any(f.get("unique") for f in fields) and {f["name"] for f in fields} <= values


def required_field_not_on_devices(data):
    required = [f for f in data["custom_fields"] if f.get("required")]
    filled = all(f["name"] in m.get("custom_fields", {}) for f in required for m in data["modules"])
    return bool(required) and all(f["object_types"] == ["dcim.module"] for f in required) and filled


def paging_room(data):
    return len(devices_in(data, PAGING_ROOM)) >= PAGING_DEVICES >= 120


CASES = [
    complete_rooms, vlan_port_modes, addresses_with_dns_names, modules_with_empty_bay, rack_positions_and_faces, status_mix, bulk_rooms,
    half_ports_without_cables, label_only_cable, device_without_location, room_only_in_description, marked_connected_port,
    same_name_in_both_sites, same_name_two_tenants, duplicate_serial, two_nameless_devices, same_room_name_two_buildings, different_levels,
    misspelt_types_and_names, trailing_blank_value, umlauts_and_bars, bare_av_types, templates_after_devices, av_front_and_rear_ports,
    untyped_colour_cables, vlan_groups_and_globals, same_vlan_id_in_both_groups, same_vlan_name_two_ids, vlan_with_ipv4_and_ipv6,
    vlan_without_prefix_and_prefix_without_vlan, prefix_sizes, paged_prefix, used_addresses_with_gaps, both_kinds_of_range,
    same_address_in_two_vrfs, unassigned_address, virtual_address_twice, with_and_without_primary, missing_outlets, documented_outlet_way,
    used_unused_and_similar_tags, two_tenants, custom_field_kinds, required_field_not_on_devices, paging_room,
]


def check(data):
    """The failures, empty when the data is good. A broken reference stops early: the other checks follow references."""
    failures = [f"rule: {message}" for message in broken_references(data)]
    if failures:
        return failures
    failures = [f"rule: {message}" for rule in RULES[1:] for message in rule(data)]
    for case in CASES:
        try:
            held = case(data)
        except KeyError as missing:
            held = False
            failures.append(f"case {case.__name__}: the data has no {missing}")
        if not held:
            failures.append(f"case missing: {case.__name__}")
    return failures


# --- the table ------------------------------------------------------------------------------------------------------------------------

COLUMNS = ["devices", "racks", "module_bays", "modules", "interfaces", "front_ports", "rear_ports", "cables", "addresses"]


def place_of(data, kind, entry):
    """(site, room) an item of a column belongs to; "-" where it has none. A cable counts where its first end is."""
    if kind == "cables":
        entry = device_of_port(data, ends(entry)[0])
    elif kind == "addresses":
        if "assigned_object_id" not in entry:
            return ("-", "on no port")
        entry = device_of_port(data, entry["assigned_object_id"])
    elif "device" in entry:
        entry = index(data, "devices")[entry["device"].key]
    site = entry["site"].key.upper()
    room = room_of(entry)
    return (site, index(data, "rooms")[room]["name"] if room else "(no room)")


def table(data):
    counts = {}
    for kind in COLUMNS:
        for entry in data[kind]:
            counts.setdefault(place_of(data, kind, entry), Counter())[kind] += 1
    for room in data["rooms"]:
        counts.setdefault((room["site"].key.upper(), room["name"]), Counter())
    header = ["site", "room", *COLUMNS]
    rows = [[site, room, *(str(found[kind]) for kind in COLUMNS)] for (site, room), found in sorted(counts.items())]
    rows.append(["total", "", *(str(len(data[kind])) for kind in COLUMNS)])
    widths = [max(len(row[n]) for row in [header, *rows]) for n in range(len(header))]
    lines = ["  ".join(cell.ljust(widths[n]) if n < 2 else cell.rjust(widths[n]) for n, cell in enumerate(row)) for row in [header, *rows]]
    others = {kind: len(entries) for kind, entries in data.items() if kind not in COLUMNS}
    return "\n".join([*lines, "", "also: " + json.dumps(others)])

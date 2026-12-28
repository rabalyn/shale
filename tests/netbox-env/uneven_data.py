"""The data of seed_uneven.py: a deliberately uneven inventory, as plain structures made by pure functions (no randomness, no clock).

Every item is a dict whose "key" names it inside this data and whose other entries are the body NetBox's REST API takes; a Ref stands for
the id of another item and is filled in when sending. Entries that start with "_" describe the item for the checks and are not sent.
All names are invented. Addresses are from the documentation ranges and 100.64.0.0/10, MACs have the prefix 02:00:5e.
"""

import ipaddress
from typing import NamedTuple


class Ref(NamedTuple):
    kind: str
    key: str


KINDS = [
    "tags", "tenants", "manufacturers", "roles", "choice_sets", "custom_fields", "device_types", "module_types", "sites", "buildings", "floors",
    "rooms", "racks", "vlan_groups", "vlans", "vrfs", "prefixes", "devices", "module_bays", "modules", "rear_ports", "front_ports", "interfaces",
    "cables", "addresses", "ip_ranges", "primaries", "interface_templates",
]
PORT_KINDS = {"interfaces": "dcim.interface", "front_ports": "dcim.frontport", "rear_ports": "dcim.rearport"}
# The type whose port templates are sent after its devices: NetBox instantiates templates only when a device is made, so the devices
# of this type that are there by then have NO ports. That is the point (an inventory where the type was improved later).
LATE_TYPE = "touch-7"
BULK_ROOMS = {"c3-103": 32, "d4-02": 28}
PAGING_ROOM, PAGING_DEVICES = "c3-201", 120
BIG_PREFIX, BIG_COUNT = "100.64.0.0/22", 320

# key: (manufacturer, model). The AV ones have a model and nothing else: no part number, no port templates.
AV_TYPES = {
    "vx-88": ("zorvane", "VX-88 Matrix"), "tx-4k": ("zorvane", "TX-4K Transmitter"), "rx-4k": ("zorvane", "RX-4K Receiver"),
    "panorama-75": ("quellbit", "Panorama 75 Display"), "amp-2x120": ("quellbit", "Amp 2x120"), "ptz-12": ("mirrowave", "PTZ-12 Camera"),
    "array-m8": ("mirrowave", "Array M8 Microphone"), LATE_TYPE: ("ombrix", "Touch 7 Control Panel"),
    # one model written four ways, as typed by different people
    "kestrel-dx-200": ("ombrix", "Kestrel DX-200"), "kestrel-dx200": ("ombrix", "Kestrel DX200"),
    "kestrel-dx-200-lower": ("ombrix", "kestrel dx 200"), "ketsrel-dx-200": ("ombrix", "Ketsrel DX-200"),
}
OTHER_TYPES = {
    "switch-24": ("zorvane", "ZS-24 Switch"), "outlet-1": ("nullmark", "Wall Outlet 1P"),
    "panel-24": ("nullmark", "Patch Panel 24P"), "generic-pc": ("nullmark", "Generic PC"),
}


def item(data, kind, key, **body):
    entry = {"key": key, **{name: value for name, value in body.items() if value is not None}}
    data[kind].append(entry)
    return Ref(kind, key)


def named(data, kind, slug, name, **more):
    return item(data, kind, slug, name=name, slug=slug, **more)


def catalogue(data):
    for slug, name, color in [("av-raum", "av-raum", "2196f3"), ("av_raum", "av raum", "03a9f4"), ("av-raeume", "AV-Räume", "9e9e9e"), ("inventur", "Inventur offen", "ff9800")]:
        named(data, "tags", slug, name, color=color)
    for slug, name in [("cobalt-unit", "Cobalt Unit"), ("mauve-unit", "Mauve Unit")]:
        named(data, "tenants", slug, name)
    for slug in ["zorvane", "quellbit", "mirrowave", "ombrix", "nullmark"]:
        named(data, "manufacturers", slug, slug.capitalize())
    for slug, name in [("av-device", "AV device"), ("av-switch", "AV switch"), ("av-passive", "Outlet or panel"), ("workstation", "Workstation")]:
        named(data, "roles", slug, name, color="607d8b")
    for slug, (maker, model) in {**AV_TYPES, **OTHER_TYPES}.items():
        item(data, "device_types", slug, manufacturer=Ref("manufacturers", maker), model=model, slug=slug)
    for slug, model in [("card-in", "IN-4 Input Card"), ("card-out", "OUT-4 Output Card")]:
        item(data, "module_types", slug, manufacturer=Ref("manufacturers", "zorvane"), model=model)


def custom_fields(data):
    """One field of every type NetBox has. None on devices is required: seed_netbox.py and the tests make devices without custom fields
    and would fail. The required one is on modules, which only this seed makes."""
    zones = item(data, "choice_sets", "av-zones", name="av-zones", extra_choices=[["front", "Front of room"], ["rear", "Rear of room"], ["ceiling", "Ceiling"]])
    signals = item(data, "choice_sets", "av-signals", name="av-signals", extra_choices=[["video", "Video"], ["audio", "Audio"], ["control", "Control"]])
    fields = [
        ("av_inventory_no", "text", {"unique": True}), ("av_model_note", "text", {}), ("av_notes", "longtext", {}), ("av_hours", "integer", {}),
        ("av_power", "decimal", {}), ("av_checked", "boolean", {}), ("av_checked_on", "date", {}), ("av_seen_at", "datetime", {}),
        ("av_manual", "url", {}), ("av_config", "json", {}), ("av_zone", "select", {"choice_set": zones}), ("av_signals", "multiselect", {"choice_set": signals}),
        ("av_owner", "object", {"related_object_type": "tenancy.tenant"}), ("av_vlans", "multiobject", {"related_object_type": "ipam.vlan"}),
    ]
    for name, kind, more in fields:
        item(data, "custom_fields", name, name=name, type=kind, object_types=["dcim.device"], **more)
    item(data, "custom_fields", "av_module_batch", name="av_module_batch", type="text", required=True, object_types=["dcim.module"])


def places(data):
    """C3 is site > building > floor > room, D4 only site > room."""
    for slug, name in [("c3", "C3"), ("d4", "D4")]:
        named(data, "sites", slug, name, status="active")
    c3, d4 = Ref("sites", "c3"), Ref("sites", "d4")
    for n in ["10", "20"]:
        building = named(data, "buildings", f"c3-{n}", f"C3|{n}", site=c3, status="active")
        floor = named(data, "floors", f"c3-{n}-{n[0]}", f"C3|{n}/{n[0]}", site=c3, parent=building, status="active")
        # a room of one name below two buildings
        item(data, "rooms", f"c3-{n}-lager", name="Lager", slug=f"c3-{n}-lager", site=c3, parent=floor, status="active")
    for number, floor in [("101", "c3-10-1"), ("102", "c3-10-1"), ("103", "c3-10-1"), ("104", "c3-10-1"), ("201", "c3-20-2"), ("202", "c3-20-2")]:
        building = "10" if floor == "c3-10-1" else "20"
        named(data, "rooms", f"c3-{number}", f"C3|{building}/{number}", site=c3, parent=Ref("floors", floor), status="active")
    for slug, name in [("d4-01", "D4|01"), ("d4-02", "D4|02"), ("d4-03", "D4|03"), ("d4-server", "D4|Serverraum")]:
        named(data, "rooms", slug, name, site=d4, status="active")
    for key, room in [("c3-101-rack", "c3-101"), ("d4-01-rack", "d4-01")]:
        site = Ref("sites", key[:2])
        item(data, "racks", key, name=f"{room.upper()} Rack|1", site=site, location=Ref("rooms", room), status="active", u_height=12)


def vlans(data):
    """One group per site and global VLANs: 100 is in both groups, "media" has the ids 200, 210 and 901."""
    for site in ["c3", "d4"]:
        item(data, "vlan_groups", site, name=f"{site.upper()} VLANs", slug=f"{site}-vlans", scope_type="dcim.site", scope_id=Ref("sites", site))
    for site, vid, name in [("c3", 10, "mgmt"), ("c3", 100, "av-control"), ("c3", 200, "media"), ("d4", 10, "mgmt"), ("d4", 100, "av-control"), ("d4", 210, "media")]:
        item(data, "vlans", f"{site}-{vid}", vid=vid, name=name, group=Ref("vlan_groups", site), site=Ref("sites", site), status="active")
    for vid, name in [(900, "voice"), (901, "media")]:
        item(data, "vlans", f"global-{vid}", vid=vid, name=name, status="active")


def device(data, key, name, device_type, site, room=None, role="av-device", **more):
    location = Ref("rooms", room) if room else None
    return item(data, "devices", key, name=name, device_type=Ref("device_types", device_type), role=Ref("roles", role), site=Ref("sites", site), location=location, **{"status": "active", **more})


def port(data, kind, owner, name, **more):
    more.setdefault("type", "1000base-t" if kind == "interfaces" else "other")
    return item(data, kind, f"{owner.key}:{name}", device=owner, name=name, **more)


def cable(data, a, b, **more):
    ends = {}
    for side, end in [("a_terminations", a), ("b_terminations", b)]:
        ends[side] = [{"object_type": PORT_KINDS[end.kind], "object_id": end}]
    return item(data, "cables", f"{a.key} - {b.key}", status="connected", **ends, **more)


def network_cable(data, a, b, label, color="0000ff", length=3):
    return cable(data, a, b, type="cat6", color=color, length=length, length_unit="m", label=label)


def av_cable(data, a, b, label, color):
    """AV links have no cable type in NetBox's list: only a label and a colour."""
    return cable(data, a, b, label=label, color=color)


def address(data, key, text, interface=None, vrf=None, **more):
    target = {"assigned_object_type": "dcim.interface", "assigned_object_id": interface} if interface else {}
    return item(data, "addresses", key, address=text, vrf=Ref("vrfs", vrf) if vrf else None, status="active", **target, **more)


def primary(data, owner, v4=None, v6=None):
    item(data, "primaries", owner.key, device=owner, primary_ip4=v4, primary_ip6=v6)


def room_switch(data, key, name, site, room, serial, ports, **more):
    """A switch with its ports: (name, mode, untagged VLAN id, tagged VLAN ids)."""
    switch = device(data, key, name, "switch-24", site, room, role="av-switch", serial=serial, asset_tag=f"AT-{serial}", **more)
    made = {}
    for port_name, mode, untagged, tagged in ports:
        made[port_name] = port(data, "interfaces", switch, port_name, mode=mode, untagged_vlan=Ref("vlans", f"{site}-{untagged}"), tagged_vlans=[Ref("vlans", f"{site}-{v}") for v in tagged] or None)
    return switch, made


# the AV devices of a complete room: short name, type, status, its connectors (kind, port, label)
ROOM_DEVICES = [
    ("matrix", "vx-88", "active", [("rear_ports", "in1", "HDMI in 1"), ("rear_ports", "in2", "HDMI in 2"), ("rear_ports", "out1", "HDMI out 1"), ("front_ports", "audio", "Audio in")]),
    ("tx", "tx-4k", "active", [("rear_ports", "out", "HDMI out 1")]),
    ("rx", "rx-4k", "active", [("rear_ports", "in", "HDMI in 1"), ("rear_ports", "out", "HDMI out 1")]),
    ("display", "panorama-75", "staged", [("rear_ports", "in", "HDMI in 1")]),
    ("amp", "amp-2x120", "active", [("rear_ports", "spk-a", "Speaker A"), ("front_ports", "aux", "AUX in")]),
    ("camera", "ptz-12", "failed", [("rear_ports", "out", "HDMI out 1")]),
    ("mic", "array-m8", "offline", [("rear_ports", "out", "Mic out")]),
    ("pc", "generic-pc", "active", []),
]
ROOM_LINKS = [
    ("tx:out", "matrix:in1", "V-01", "f44336"), ("camera:out", "matrix:in2", "V-02", "f44336"), ("matrix:out1", "rx:in", "V-03", "ffeb3b"),
    ("rx:out", "display:in", "V-04", "ffeb3b"), ("mic:out", "amp:aux", "A-01", "4caf50"), ("amp:spk-a", "matrix:audio", "A-02", "4caf50"),
]
ROOM_RACK = {"matrix": (1, "front"), "amp": (3, "front"), "rx": (5, "rear")}


def room_devices(data, room, site, network, first_host, v6=None):
    """The AV devices of a complete room, each with a network port and an address; returns their ports by "short:port"."""
    ports, owners = {}, {}
    net = ipaddress.ip_network(network)
    for n, (short, device_type, status, connectors) in enumerate(ROOM_DEVICES):
        key, serial = f"{room}-{short}", f"{room.upper()}-SN-{n:03}"
        position, face = ROOM_RACK.get(short, (None, None))
        rack = Ref("racks", f"{room}-rack") if face else None
        owners[short] = device(data, key, f"{room.upper()}-{short}", device_type, site, room, status=status, serial=serial, asset_tag=f"AT-{serial}", rack=rack, position=position, face=face)
        for kind, name, label in connectors:
            ports[f"{short}:{name}"] = port(data, kind, owners[short], name, label=label)
        ports[f"{short}:eth0"] = port(data, "interfaces", owners[short], "eth0", mac_address=f"02:00:5e:{int(site[1]):02x}:00:{n + 1:02x}")
        text = f"{net[first_host + n]}/{net.prefixlen}"
        v4 = address(data, f"{key}-v4", text, ports[f"{short}:eth0"], dns_name=f"{key}.av.example.org")
        six = None
        if v6 and short in ("matrix", "tx"):
            six = address(data, f"{key}-v6", f"{ipaddress.ip_network(v6)[first_host + n]}/64", ports[f"{short}:eth0"], dns_name=f"{key}-v6.av.example.org")
        if short in ("matrix", "tx", "display"):
            primary(data, owners[short], v4, six)
    for a, b, label, color in ROOM_LINKS:
        av_cable(data, ports[a], ports[b], label, color)
    return owners, ports


def modules(data, frame):
    """Three bays, two filled: the third stays empty."""
    bays = [item(data, "module_bays", f"{frame.key}:slot{n}", device=frame, name=f"Slot {n}", position=str(n)) for n in (1, 2, 3)]
    for n, (bay, card) in enumerate(zip(bays, ["card-in", "card-out"]), start=1):
        serial = f"{frame.key.upper()}-MOD-{n}"
        item(data, "modules", bay.key, device=frame, module_bay=bay, module_type=Ref("module_types", card), status="active", serial=serial, asset_tag=f"AT-{serial}", custom_fields={"av_module_batch": f"batch-{n}"})


def custom_values(data):
    """Values of every type on devices of the complete rooms."""
    values = {
        "c3-101-matrix": {"av_inventory_no": "INV-0001", "av_model_note": "Kestrel DX-200 ", "av_notes": "Replaces the old frame.\nSecond line.", "av_hours": 4200,
                          "av_power": 87.5, "av_checked": True, "av_checked_on": "2026-03-14", "av_seen_at": "2026-03-14T09:30:00Z", "av_manual": "https://example.org/manuals/vx-88",
                          "av_config": {"inputs": 4, "outputs": 4}, "av_zone": "rear", "av_signals": ["video", "audio"], "av_owner": Ref("tenants", "cobalt-unit"), "av_vlans": [Ref("vlans", "c3-100"), Ref("vlans", "c3-200")]},
        "c3-101-display": {"av_inventory_no": "INV-0002", "av_checked": False, "av_zone": "front", "av_owner": Ref("tenants", "mauve-unit")},
        "d4-01-matrix": {"av_inventory_no": "INV-0003", "av_hours": 12, "av_signals": ["control"], "av_checked_on": "2025-11-02"},
    }
    for entry in data["devices"]:
        if entry["key"] in values:
            entry["custom_fields"] = values[entry["key"]]
            entry["tags"] = [Ref("tags", "av-raum"), Ref("tags", "inventur")]
        elif entry["key"] == "d4-01-display":
            entry["tags"] = [Ref("tags", "av_raum")]


def complete_room_c3(data):
    """C3|10/101 and its distribution room 102. The PC goes the documented way over outlet and patch panel; transmitter and display go
    straight to a switch port in 102 although their way goes over outlets too: those are not documented."""
    owners, ports = room_devices(data, "c3-101", "c3", "203.0.113.0/24", 10, v6="2001:db8:c3:10::/64")
    modules(data, owners["matrix"])
    local_ports = [(f"Gi1/0/{n}", "access", 100, []) for n in range(1, 7)] + [("Gi1/0/23", "tagged", 10, [100, 200]), ("Gi1/0/24", "tagged-all", 10, [])]
    _, local = room_switch(data, "c3-101-sw", "C3-101-SW|1", "c3", "c3-101", "C3-101-SW1", local_ports, rack=Ref("racks", "c3-101-rack"), position=8, face="front")
    for n, short in enumerate(["matrix", "rx", "amp", "camera", "mic"], start=1):
        network_cable(data, ports[f"{short}:eth0"], local[f"Gi1/0/{n}"], f"N-101-{n:02}")
    dist_ports = [("Gi1/0/1", "access", 100, []), ("Gi1/0/2", "access", 100, []), ("Gi1/0/3", "access", 200, []), ("Gi1/0/24", "tagged-all", 10, [])]
    _, dist = room_switch(data, "c3-102-sw", "C3-102-SW", "c3", "c3-102", "C3-102-SW1", dist_ports)
    network_cable(data, ports["tx:eth0"], dist["Gi1/0/1"], "N-102-01", color="9e9e9e", length=35)
    network_cable(data, ports["display:eth0"], dist["Gi1/0/2"], "N-102-02", color="9e9e9e", length=40)
    network_cable(data, local["Gi1/0/24"], dist["Gi1/0/24"], "UP-101-102", color="ff9800", length=30)
    documented_way(data, ports["pc:eth0"], dist["Gi1/0/3"])


def documented_way(data, pc_port, switch_port):
    """PC > wall outlet (front, rear) > patch panel (rear, front) > switch."""
    sides = {}
    for key, name, device_type, room, label in [("c3-101-outlet", "C3-101-Dose 1", "outlet-1", "c3-101", "D1"), ("c3-102-panel", "C3-102-PP|A", "panel-24", "c3-102", "01")]:
        owner = device(data, key, name, device_type, "c3", room, role="av-passive", serial=key.upper(), asset_tag=f"AT-{key.upper()}")
        rear = port(data, "rear_ports", owner, "rear1", type="8p8c", label=label)
        front = port(data, "front_ports", owner, "front1", type="8p8c", label=label)
        data["front_ports"][-1]["rear_ports"] = [{"position": 1, "rear_port": rear, "rear_port_position": 1}]
        sides[key] = (front, rear)
    network_cable(data, pc_port, sides["c3-101-outlet"][0], "PC-D1")
    cable(data, sides["c3-101-outlet"][1], sides["c3-102-panel"][1], type="cat6a", color="9e9e9e", length=32, length_unit="m", label="D1-PP01")
    network_cable(data, sides["c3-102-panel"][0], switch_port, "PP01-SW3", length=1)


def complete_room_d4(data):
    """D4|01; the camera goes straight to the server room, past any outlet."""
    owners, ports = room_devices(data, "d4-01", "d4", "192.0.2.64/26", 2)
    modules(data, owners["matrix"])
    local_ports = [(f"Gi1/0/{n}", "access", 100, []) for n in range(1, 8)] + [("Gi1/0/23", "tagged", 10, [100, 210]), ("Gi1/0/24", "tagged-all", 10, [])]
    _, local = room_switch(data, "d4-01-sw", "D4-01-SW", "d4", "d4-01", "D4-01-SW1", local_ports, rack=Ref("racks", "d4-01-rack"), position=8, face="front")
    for n, short in enumerate(["matrix", "tx", "rx", "display", "amp", "mic", "pc"], start=1):
        network_cable(data, ports[f"{short}:eth0"], local[f"Gi1/0/{n}"], f"N-D4-{n:02}", color="4caf50")
    _, server = room_switch(data, "d4-server-sw", "D4-Server-SW", "d4", "d4-server", "D4-SRV-SW1", [("Gi1/0/1", "access", 100, []), ("Gi1/0/24", "tagged-all", 10, [])])
    network_cable(data, ports["camera:eth0"], server["Gi1/0/1"], "N-SRV-01", color="9e9e9e", length=55)
    network_cable(data, local["Gi1/0/24"], server["Gi1/0/24"], "UP-D4", color="ff9800", length=50)


def bulk_rooms(data):
    """As an import from a spreadsheet leaves them: a name (in mixed case), a generic type and nothing else."""
    for room, count in BULK_ROOMS.items():
        for n in range(1, count + 1):
            prefix = ("PC", "pc", "Pc")[n % 7 % 3]
            device(data, f"{room}-bulk-{n:02}", f"{prefix}-{n:02}", "generic-pc", room[:2], room, role="workstation")


def paging_room(data):
    for n in range(1, PAGING_DEVICES + 1):
        device(data, f"{PAGING_ROOM}-{n:03}", f"TN-{n:03}", "generic-pc", "c3", PAGING_ROOM, role="workstation")


def half_rooms(data):
    cobalt, mauve = Ref("tenants", "cobalt-unit"), Ref("tenants", "mauve-unit")
    # one name in both sites, and twice in C3 for two tenants
    device(data, "info-104", "Info-Display", "panorama-75", "c3", "c3-104", tenant=cobalt, serial="ZV-DUP-0001")
    device(data, "info-202", "Info-Display", "panorama-75", "c3", "c3-202", tenant=mauve, serial="ZV-DUP-0001", status="planned")
    info = device(data, "info-d4", "Info-Display", "panorama-75", "d4", "d4-03", status="inventory")
    # devices only, names written in several ways
    for key, name, device_type, room, status in [
        ("kestrel-1", "Kestrel DX-200", "kestrel-dx-200", "c3-104", "active"), ("kestrel-2", "Kestrel DX200", "kestrel-dx200", "c3-202", "active"),
        ("kestrel-3", "kestrel dx 200", "kestrel-dx-200-lower", "d4-03", "planned"), ("kestrel-4", "Ketsrel DX-200", "ketsrel-dx-200", "d4-03", "decommissioning"),
        ("kestrel-5", "Kestrel  DX-200 Süd", "kestrel-dx-200", "c3-202", "offline"), ("panel-104", "Tür-Panel|Nord", LATE_TYPE, "c3-104", "active"),
        ("panel-d4", "Tür-Panel|Süd", LATE_TYPE, "d4-03", "staged"),
    ]:
        device(data, key, name, device_type, room[:2], room, status=status)
    for key, description in [("noname-1", "small grey box under the table"), ("noname-2", "second box without a label, ceiling")]:
        device(data, key, None, "rx-4k", "c3", "c3-202", description=description)
    device(data, "loose-c3", "Ersatz-Kamera", "ptz-12", "c3", status="inventory")
    device(data, "loose-d4", "Mikrofon Bühne", "array-m8", "d4", description="stands in room D4|03, at the window")
    half_ports(data, info)


def half_ports(data, info):
    """Ports without cables, a cable with a label and nothing else, a port that is "mark connected" without a cable."""
    amp = device(data, "amp-104", "Verstärker 104", "amp-2x120", "c3", "c3-104")
    rx = device(data, "rx-104", "Empfänger 104", "rx-4k", "c3", "c3-104")
    for name in ["eth0", "eth1"]:
        port(data, "interfaces", amp, name)
    port(data, "rear_ports", amp, "spk-a", label="Speaker A")
    a = port(data, "rear_ports", rx, "out", label="HDMI out 1")
    b = port(data, "front_ports", amp, "aux", label="AUX in")
    cable(data, a, b, label="??? grey cable")
    port(data, "interfaces", info, "lan", mark_connected=True)


def networks(data):
    for key, rd in [("av-a", "65000:737"), ("av-b", "65000:738")]:
        item(data, "vrfs", key, name=key, rd=rd)
    for prefix, vlan, site in [
        ("203.0.113.0/24", "c3-100", "c3"), ("2001:db8:c3:10::/64", "c3-100", "c3"), ("192.0.2.64/26", "d4-100", "d4"), (BIG_PREFIX, "c3-200", "c3"),
        ("198.51.100.200/31", None, "c3"), ("198.51.100.210/32", None, "d4"),
    ]:
        item(data, "prefixes", prefix, prefix=prefix, vlan=Ref("vlans", vlan) if vlan else None, scope_type="dcim.site", scope_id=Ref("sites", site), status="active")
    for vrf in ["av-a", "av-b"]:
        item(data, "prefixes", f"{vrf} 192.0.2.0/24", prefix="192.0.2.0/24", vrf=Ref("vrfs", vrf), status="active")
        address(data, f"{vrf}-twin", "192.0.2.200/24", vrf=vrf, dns_name=f"twin.{vrf}.example.org")
    # DHCP: "mark populated" makes NetBox refuse new addresses inside the range; the other one has an address inside
    for key, start, end, populated in [("dhcp", 100, 149, True), ("reserved", 200, 220, False)]:
        item(data, "ip_ranges", key, start_address=f"203.0.113.{start}/24", end_address=f"203.0.113.{end}/24", status="active", mark_populated=populated, description=f"{key} range")
    address(data, "in-reserved", "203.0.113.205/24", dns_name="reserved-host.av.example.org")
    address(data, "unassigned", "203.0.113.40/24", description="set aside, on no port")
    for n, host in enumerate(ipaddress.ip_network(BIG_PREFIX).hosts()):
        if n == BIG_COUNT:
            break
        address(data, f"big-{n}", f"{host}/22")


def special_addresses(data):
    """A /31 link, a /32, and one virtual address on two ports."""
    for key, text, interface in [("link-a", "198.51.100.200/31", "c3-101-sw:Gi1/0/23"), ("link-b", "198.51.100.201/31", "c3-102-sw:Gi1/0/24"), ("loopback", "198.51.100.210/32", "d4-01-sw:Gi1/0/23")]:
        address(data, key, text, Ref("interfaces", interface))
    for key, interface in [("vip-1", "c3-101-sw:Gi1/0/24"), ("vip-2", "c3-102-sw:Gi1/0/3")]:
        address(data, key, "203.0.113.250/24", Ref("interfaces", interface), role="vip", dns_name="gateway.av.example.org")


def late_templates(data):
    for name in ["lan", "serial1"]:
        item(data, "interface_templates", name, device_type=Ref("device_types", LATE_TYPE), name=name, type="1000base-t" if name == "lan" else "other")


def build():
    data = {kind: [] for kind in KINDS}
    for step in [catalogue, custom_fields, places, vlans, networks, complete_room_c3, complete_room_d4, bulk_rooms, half_rooms, paging_room, special_addresses, custom_values, late_templates]:
        step(data)
    return data

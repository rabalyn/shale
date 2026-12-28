#!/usr/bin/env python3
"""A deliberately uneven inventory for a NetBox test server (#1737): complete, bulk imported and half documented rooms.

Usage: seed_uneven.py URL [--plan]

URL must be a server on this machine. --plan contacts nothing: it builds the data (uneven_data.py), checks it (uneven_checks.py) and
prints the counts. Without it, what is missing is added: objects are looked up first, none is deleted, and none that is there is changed
(but for the primary address of a device that has none). The admin token is NETBOX_SEED_TOKEN, else the one of the test stack; it takes
the token alone ("nbt_<key>.<secret>" or a v1 token) or the whole Authorization value.
"""

import os
import sys
import urllib.parse
import urllib.request

sys.dont_write_bytecode = True

from seed_netbox import ADMIN, Api  # noqa: E402 (after the line that keeps the checkout free of byte code)
from uneven_checks import check, table  # noqa: E402
from uneven_data import Ref, build  # noqa: E402

BULK = 100
PAGE = 500
# kind: (path below /api/, the fields that tell whether an object is there), in the order of sending
SENDING = {
    "tags": ("extras/tags", ["slug"]),
    "tenants": ("tenancy/tenants", ["slug"]),
    "manufacturers": ("dcim/manufacturers", ["slug"]),
    "roles": ("dcim/device-roles", ["slug"]),
    "choice_sets": ("extras/custom-field-choice-sets", ["name"]),
    "custom_fields": ("extras/custom-fields", ["name"]),
    "device_types": ("dcim/device-types", ["manufacturer", "model"]),
    "module_types": ("dcim/module-types", ["manufacturer", "model"]),
    "sites": ("dcim/sites", ["slug"]),
    "buildings": ("dcim/locations", ["site", "parent", "slug"]),
    "floors": ("dcim/locations", ["site", "parent", "slug"]),
    "rooms": ("dcim/locations", ["site", "parent", "slug"]),
    "racks": ("dcim/racks", ["site", "location", "name"]),
    "vlan_groups": ("ipam/vlan-groups", ["slug"]),
    "vlans": ("ipam/vlans", ["group", "vid"]),
    "vrfs": ("ipam/vrfs", ["rd"]),
    "prefixes": ("ipam/prefixes", ["prefix", "vrf"]),
    "devices": ("dcim/devices", ["name", "site", "tenant"]),
    "module_bays": ("dcim/module-bays", ["device", "name"]),
    "modules": ("dcim/modules", ["module_bay"]),
    "rear_ports": ("dcim/rear-ports", ["device", "name"]),
    "front_ports": ("dcim/front-ports", ["device", "name"]),
    "interfaces": ("dcim/interfaces", ["device", "name"]),
    "cables": ("dcim/cables", []),
    "addresses": ("ipam/ip-addresses", ["address", "vrf", "assigned_object_id"]),
    "ip_ranges": ("ipam/ip-ranges", ["start_address", "vrf"]),
    "primaries": ("dcim/devices", []),
    # last on purpose: devices made before a template do not get its port
    "interface_templates": ("dcim/interface-templates", ["device_type", "name"]),
}


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """The token must not follow a redirect to another server."""

    def redirect_request(self, *args):
        return None


def local_api(url):
    parts = urllib.parse.urlsplit(url)
    if parts.scheme not in ("http", "https") or parts.hostname not in ("127.0.0.1", "::1", "localhost"):
        raise SystemExit("seed_uneven.py only seeds a server on this machine: http://127.0.0.1, http://[::1] or http://localhost")
    token = os.environ.get("NETBOX_SEED_TOKEN", "").strip()
    if token and " " not in token:
        token = f"{'Bearer' if token.startswith('nbt_') else 'Token'} {token}"
    # no proxy from the environment either: it would see the token
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    return Api(url.rstrip("/"), token or ADMIN, opener.open)


def list_all(api, path):
    found = []
    while True:
        page = api.call("GET", f"/api/{path}/?limit={PAGE}&offset={len(found)}")
        found += page["results"]
        if not page["results"] or len(found) >= page["count"]:
            return found


def plain(value):
    """A value of a body or of an answer in one form: a related object as its id, a choice as its value, text without case."""
    if isinstance(value, dict):
        value = value.get("id", value.get("value"))
    if isinstance(value, str):
        value = value.lower() or None
    return value


def identity(kind, obj, fields):
    found = tuple(plain(obj.get(field)) for field in fields)
    # devices without a name are told apart by their description
    if kind == "devices" and found[0] is None:
        found += (obj.get("description"),)
    return found


def resolve(value, ids):
    if isinstance(value, Ref):
        return ids[value.kind][value.key]
    if isinstance(value, dict):
        return {name: resolve(inner, ids) for name, inner in value.items()}
    if isinstance(value, list):
        return [resolve(inner, ids) for inner in value]
    return value


def body_of(entry, ids):
    return {name: resolve(value, ids) for name, value in entry.items() if name != "key" and not name.startswith("_")}


def create(api, path, bodies):
    made = []
    for start in range(0, len(bodies), BULK):
        made += api.call("POST", f"/api/{path}/", bodies[start : start + BULK])
    return made


def ensure_all(api, kind, entries, ids):
    """Adds the entries of a kind that are not there; returns the ids of all of them by key."""
    path, fields = SENDING[kind]
    there = {identity(kind, obj, fields): obj["id"] for obj in list_all(api, path)}
    bodies = [(entry["key"], body_of(entry, ids)) for entry in entries]
    missing = [(key, body) for key, body in bodies if identity(kind, body, fields) not in there]
    for (_, body), made in zip(missing, create(api, path, [body for _, body in missing])):
        there[identity(kind, body, fields)] = made["id"]
    print(f"{kind}: {len(missing)} added, {len(bodies) - len(missing)} there already")
    return {key: there[identity(kind, body, fields)] for key, body in bodies}


def ensure_cables(api, entries, ids):
    """A cable is added when both of its ports are free; a port that has one keeps it."""
    path = SENDING["cables"][0]
    busy = {(end["object_type"], end["object_id"]) for cable in list_all(api, path) for side in ("a_terminations", "b_terminations") for end in cable[side]}
    missing = []
    for entry in entries:
        body = body_of(entry, ids)
        ends = {(end["object_type"], end["object_id"]) for side in ("a_terminations", "b_terminations") for end in body[side]}
        if not ends & busy:
            missing.append(body)
    create(api, path, missing)
    print(f"cables: {len(missing)} added, {len(entries) - len(missing)} left as they are")


def fill_primaries(api, entries, ids):
    """Only where the device has none: a primary address somebody set stays."""
    path = SENDING["primaries"][0]
    devices = {obj["id"]: obj for obj in list_all(api, path)}
    for entry in entries:
        body = body_of(entry, ids)
        device = body.pop("device")
        missing = {field: value for field, value in body.items() if not devices[device].get(field)}
        if missing:
            api.call("PATCH", f"/api/{path}/{device}/", missing)


def send(api, data):
    ids = {}
    for kind in SENDING:
        if kind == "cables":
            ensure_cables(api, data[kind], ids)
        elif kind == "primaries":
            fill_primaries(api, data[kind], ids)
        else:
            ids[kind] = ensure_all(api, kind, data[kind], ids)


def main():
    arguments = [a for a in sys.argv[1:] if a != "--plan"]
    if len(arguments) != 1:
        raise SystemExit("usage: seed_uneven.py URL [--plan]")
    api = local_api(arguments[0])
    data = build()
    failures = check(data)
    if failures:
        raise SystemExit("\n".join(["the data fails its own check:", *failures]))
    if "--plan" in sys.argv[1:]:
        print(table(data))
        return
    send(api, data)
    print("seeded the uneven inventory")


if __name__ == "__main__":
    main()

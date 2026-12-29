#!/usr/bin/env python3
"""Seed of Shale's NetBox test environment: one set of invented objects of every kind the add-on lists, and the test users and tokens.

Usage: seed_netbox.py URL TOKENS_FILE

Addresses are from the documentation ranges (192.0.2.0/24, 2001:db8::/32), names are example names. It adds what is missing (objects are
looked up first) and makes the seed's tokens anew, writing them to TOKENS_FILE. Every object name carries the word "lantern", so one search
finds all kinds; the VLAN "lantern-users" is there twice, with two ids. The values are asserted by src/link_env_tests/netbox_env.rs.
"""

import json
import sys
import urllib.error
import urllib.parse
import urllib.request

ADMIN = "Bearer nbt_shaleadminky.shaleadmintoken0000000000000000000000000"
PASSWORD = "Shale-Test-User-Pw-1"
KINDS = [
    "dcim.device",
    "virtualization.virtualmachine",
    "ipam.ipaddress",
    "ipam.prefix",
    "ipam.vlan",
    "dcim.site",
    "dcim.location",
    "dcim.rack",
    "circuits.circuit",
    "virtualization.cluster",
    "tenancy.tenant",
]


class Api:
    def __init__(self, base, authorization=ADMIN, opener=urllib.request.urlopen):
        self.base = base
        self.authorization = authorization
        self.opener = opener

    def call(self, method, path, body=None, expect=(200, 201, 204)):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.base + path, data=data, method=method)
        request.add_header("Authorization", self.authorization)
        request.add_header("Accept", "application/json")
        if data is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with self.opener(request, timeout=120) as answer:
                raw = answer.read()
                status = answer.status
        except urllib.error.HTTPError as error:
            raise SystemExit(f"{method} {path}: {error.code} {error.read().decode(errors='replace')}")
        if status not in expect:
            raise SystemExit(f"{method} {path}: {status}")
        return json.loads(raw) if raw else None

    def find(self, path, lookup):
        found = self.call("GET", f"{path}?{urllib.parse.urlencode(lookup)}")
        return found["results"]

    def ensure(self, path, lookup, body):
        found = self.find(path, lookup)
        if found:
            return found[0]["id"]
        return self.call("POST", path, body)["id"]


def base_objects(api):
    ids = {}
    ids["tags"] = [api.ensure("/api/extras/tags/", {"slug": s}, {"name": s, "slug": s}) for s in ["lantern-core", "lantern-edge"]]
    ids["tenant"] = api.ensure("/api/tenancy/tenants/", {"slug": "lantern-labs"}, {"name": "Lantern Labs", "slug": "lantern-labs", "description": "lantern tenant of the invented lab", "tags": ids["tags"]})
    ids["manufacturer"] = api.ensure("/api/dcim/manufacturers/", {"slug": "lantern-works"}, {"name": "Lantern Works", "slug": "lantern-works"})
    ids["device_type"] = api.ensure("/api/dcim/device-types/", {"slug": "lw-r640"}, {"manufacturer": ids["manufacturer"], "model": "LW-R640", "slug": "lw-r640"})
    ids["role"] = api.ensure("/api/dcim/device-roles/", {"slug": "lantern-router"}, {"name": "lantern-router", "slug": "lantern-router", "color": "00ff00", "vm_role": True})
    ids["platform"] = api.ensure("/api/dcim/platforms/", {"slug": "lanternos-9"}, {"name": "LanternOS 9", "slug": "lanternos-9"})
    return ids


def location(api, ids, slug, body):
    return api.ensure("/api/dcim/locations/", {"slug": slug}, {"slug": slug, "site": ids["site"], "status": "active", **body})


def places(api, ids):
    ids["site"] = api.ensure("/api/dcim/sites/", {"slug": "lantern-berlin"}, {"name": "lantern-site-berlin", "slug": "lantern-berlin", "status": "active", "tenant": ids["tenant"], "description": "lantern site in the invented city", "tags": ids["tags"]})
    floor = location(api, ids, "lantern-floor-1", {"name": "lantern-floor-1"})
    hall = {"name": "lantern-hall-a", "parent": floor, "tenant": ids["tenant"], "facility": "LW-FAC-A", "description": "lantern hall on the first floor", "tags": ids["tags"]}
    ids["location"] = location(api, ids, "lantern-hall-a", hall)
    # two rooms of one name, told apart by their parent location
    location(api, ids, "lantern-room-12", {"name": "lantern-room-12", "parent": floor, "status": "planned"})
    location(api, ids, "lantern-room-12-a", {"name": "lantern-room-12", "parent": ids["location"]})
    ids["rack_role"] = api.ensure("/api/dcim/rack-roles/", {"slug": "lantern-compute"}, {"name": "lantern-compute", "slug": "lantern-compute", "color": "0000ff"})
    ids["rack_type"] = api.ensure("/api/dcim/rack-types/", {"slug": "lw-42u"}, {"manufacturer": ids["manufacturer"], "model": "LW-42U", "slug": "lw-42u", "form_factor": "4-post-cabinet"})
    rack = {"name": "lantern-rack-01", "site": ids["site"], "location": ids["location"], "tenant": ids["tenant"], "status": "active", "role": ids["rack_role"], "serial": "LW-RACK-SN-001", "asset_tag": "LW-RACK-001", "rack_type": ids["rack_type"], "description": "lantern rack of hall A", "tags": ids["tags"]}
    ids["rack"] = api.ensure("/api/dcim/racks/", {"name": "lantern-rack-01"}, rack)


def clusters_and_hosts(api, ids):
    cluster_type = api.ensure("/api/virtualization/cluster-types/", {"slug": "lantern-hypervisor"}, {"name": "lantern-hypervisor", "slug": "lantern-hypervisor"})
    cluster = {"name": "lantern-cluster-01", "type": cluster_type, "tenant": ids["tenant"], "status": "active", "scope_type": "dcim.site", "scope_id": ids["site"], "description": "lantern cluster of the lab", "tags": ids["tags"]}
    ids["cluster"] = api.ensure("/api/virtualization/clusters/", {"name": "lantern-cluster-01"}, cluster)
    device = {"name": "lantern-router-01", "device_type": ids["device_type"], "role": ids["role"], "tenant": ids["tenant"], "platform": ids["platform"], "serial": "LW-SN-0001", "asset_tag": "LW-AT-0001", "site": ids["site"], "location": ids["location"], "rack": ids["rack"], "position": 10, "face": "front", "status": "active", "cluster": ids["cluster"], "description": "lantern router of hall A", "tags": ids["tags"]}
    ids["device"] = api.ensure("/api/dcim/devices/", {"name": "lantern-router-01"}, device)
    vm = {"name": "lantern-vm-01", "role": ids["role"], "status": "active", "site": ids["site"], "cluster": ids["cluster"], "platform": ids["platform"], "vcpus": 4, "memory": 8192, "disk": 102400, "serial": "LW-VM-0001", "tenant": ids["tenant"], "description": "lantern virtual machine", "tags": ids["tags"]}
    ids["vm"] = api.ensure("/api/virtualization/virtual-machines/", {"name": "lantern-vm-01"}, vm)
    ids["nic"] = api.ensure("/api/dcim/interfaces/", {"device_id": ids["device"], "name": "eth0"}, {"device": ids["device"], "name": "eth0", "type": "1000base-t"})
    ids["vnic"] = api.ensure("/api/virtualization/interfaces/", {"virtual_machine_id": ids["vm"], "name": "eth0"}, {"virtual_machine": ids["vm"], "name": "eth0"})


def vlans(api, ids):
    ids["ipam_role"] = api.ensure("/api/ipam/roles/", {"slug": "lantern-net"}, {"name": "lantern-net", "slug": "lantern-net"})
    for key, group, vid in [("vlan", "lantern-group-a", 110), ("vlan_again", "lantern-group-b", 210)]:
        gid = api.ensure("/api/ipam/vlan-groups/", {"slug": group}, {"name": group, "slug": group})
        body = {"group": gid, "vid": vid, "name": "lantern-users", "site": ids["site"], "tenant": ids["tenant"], "status": "active", "role": ids["ipam_role"], "description": f"lantern users {vid}"}
        ids[key] = api.ensure("/api/ipam/vlans/", {"group_id": gid, "vid": vid}, body)


def addresses(api, ids):
    vrf = api.ensure("/api/ipam/vrfs/", {"name": "lantern-vrf"}, {"name": "lantern-vrf", "rd": "65000:1", "tenant": ids["tenant"]})
    for prefix, text in [("192.0.2.0/24", "lantern net v4"), ("2001:db8:0:1::/64", "lantern net v6")]:
        body = {"prefix": prefix, "vrf": vrf, "scope_type": "dcim.site", "scope_id": ids["site"], "tenant": ids["tenant"], "vlan": ids["vlan"], "status": "active", "role": ids["ipam_role"], "description": text, "tags": ids["tags"]}
        api.ensure("/api/ipam/prefixes/", {"prefix": prefix, "vrf_id": vrf}, body)
    hosts = [
        ("192.0.2.10/24", "lantern-router-01.example.org", "dcim.interface", ids["nic"]),
        ("2001:db8:0:1::10/64", "lantern-router-01-v6.example.org", "dcim.interface", ids["nic"]),
        ("192.0.2.20/24", "lantern-vm-01.example.org", "virtualization.vminterface", ids["vnic"]),
        ("2001:db8:0:1::20/64", "lantern-vm-01-v6.example.org", "virtualization.vminterface", ids["vnic"]),
    ]
    made = []
    for address, name, kind, interface in hosts:
        body = {"address": address, "vrf": vrf, "tenant": ids["tenant"], "status": "active", "role": "vip", "assigned_object_type": kind, "assigned_object_id": interface, "dns_name": name, "description": f"lantern address of {name}", "tags": ids["tags"]}
        made.append(api.ensure("/api/ipam/ip-addresses/", {"address": address, "vrf_id": vrf}, body))
    api.call("PATCH", f"/api/dcim/devices/{ids['device']}/", {"primary_ip4": made[0], "primary_ip6": made[1]})
    api.call("PATCH", f"/api/virtualization/virtual-machines/{ids['vm']}/", {"primary_ip4": made[2], "primary_ip6": made[3]})


def spares(api):
    """More objects than one page of a list holds (NBX-011), all found by "beacon" and by no other query of the tests."""
    for n in range(1, 26):
        address = f"198.51.100.{n}/24"
        api.ensure("/api/ipam/ip-addresses/", {"address": address}, {"address": address, "status": "active", "dns_name": f"beacon-{n:02}.example.org"})


def circuits(api, ids):
    provider = api.ensure("/api/circuits/providers/", {"slug": "lantern-carrier"}, {"name": "Lantern Carrier", "slug": "lantern-carrier"})
    circuit_type = api.ensure("/api/circuits/circuit-types/", {"slug": "lantern-fibre"}, {"name": "lantern-fibre", "slug": "lantern-fibre"})
    body = {"cid": "lantern-circuit-01", "provider": provider, "type": circuit_type, "status": "active", "tenant": ids["tenant"], "description": "lantern circuit to the invented carrier", "tags": ids["tags"]}
    api.ensure("/api/circuits/circuits/", {"cid": "lantern-circuit-01"}, body)


def user(api, name, object_types):
    uid = api.ensure("/api/users/users/", {"username": name}, {"username": name, "password": PASSWORD})
    permission = {"name": f"shale-seed {name}", "object_types": object_types, "actions": ["view"], "users": [uid]}
    api.ensure("/api/users/permissions/", {"name": f"shale-seed {name}"}, permission)
    return uid


def token(api, uid, description, version):
    # (matched here and not by a filter: a filter that the server does not know would name every token, the admin's too)
    for old in api.call("GET", "/api/users/tokens/?limit=500")["results"]:
        if old["description"] == description:
            api.call("DELETE", f"/api/users/tokens/{old['id']}/")
    made = api.call("POST", "/api/users/tokens/", {"user": uid, "version": version, "write_enabled": False, "description": description})
    # v2 shows the key and the secret apart, and a client sends `nbt_<key>.<secret>`; v1 is the one 40-letter string
    return f"nbt_{made['key']}.{made['token']}" if version == 2 else made["token"]


def names_with_a_bar(api, ids):
    """Area, building and room written `A1|22/224`: a `|` in a name stays in the link of it (NBX-015)."""
    site = api.ensure("/api/dcim/sites/", {"slug": "a1"}, {"name": "A1", "slug": "a1", "status": "active"})
    building = api.ensure("/api/dcim/locations/", {"slug": "a1-22"}, {"slug": "a1-22", "name": "A1|22", "site": site, "status": "active"})
    room = api.ensure("/api/dcim/locations/", {"slug": "a1-22-224"}, {"slug": "a1-22-224", "name": "A1|22/224", "site": site, "parent": building, "status": "active"})
    device = {"name": "A1|22/224-sw", "device_type": ids["device_type"], "role": ids["role"], "site": site, "location": room, "status": "active"}
    api.ensure("/api/dcim/devices/", {"name": "A1|22/224-sw"}, device)


def rooms_in_two_sites(api):
    """A room of one name in two sites: several words find the one of the site named (NBX-017)."""
    for city in ["berlin", "kiel"]:
        site = api.ensure("/api/dcim/sites/", {"slug": f"lantern-{city}"}, {"name": f"lantern-site-{city}", "slug": f"lantern-{city}", "status": "active"})
        slug = f"lantern-{city}-224"
        api.ensure("/api/dcim/locations/", {"slug": slug}, {"slug": slug, "name": "lantern-room-224", "site": site, "status": "active"})


def custom_fields(api):
    """Custom fields of locations, one of each way they are searched (NBX-019, NBX-020), with values on the hall."""
    choices = {"name": "lantern-grades", "extra_choices": [["g1", "Gold grade"], ["s2", "Silver grade"]]}
    grades = api.ensure("/api/extras/custom-field-choice-sets/", {"name": "lantern-grades"}, choices)
    fields = [
        ("lantern_wing", "text", "loose", {}),
        ("lantern_code", "text", "exact", {}),
        ("lantern_secret", "text", "disabled", {}),
        ("lantern_grade", "select", "loose", {"choice_set": grades}),
        ("lantern_owner", "object", "loose", {"related_object_type": "tenancy.tenant"}),
        ("lantern_seats", "integer", "loose", {}),
    ]
    for name, kind, logic, more in fields:
        body = {"name": name, "type": kind, "filter_logic": logic, "object_types": ["dcim.location"], **more}
        api.ensure("/api/extras/custom-fields/", {"name": name}, body)
    hall = api.find("/api/dcim/locations/", {"slug": "lantern-hall-a"})[0]["id"]
    labs = api.find("/api/tenancy/tenants/", {"slug": "lantern-labs"})[0]["id"]
    values = {"lantern_wing": "northwing", "lantern_code": "LW-77-AB", "lantern_secret": "hushhush", "lantern_grade": "g1", "lantern_owner": labs, "lantern_seats": 4711}
    api.call("PATCH", f"/api/dcim/locations/{hall}/", {"custom_fields": values})


def users_and_tokens(api, path):
    viewer = user(api, "shale-viewer", KINDS)
    partial = user(api, "shale-partial", ["dcim.device", "dcim.site"])
    every = user(api, "shale-custom", KINDS + ["extras.customfield", "extras.customfieldchoiceset"])
    plain = user(api, "shale-custom-values", KINDS + ["extras.customfield"])
    lines = [
        ("NETBOX_CUSTOM", token(api, every, "shale-seed custom", 2)),
        ("NETBOX_CUSTOM_VALUES", token(api, plain, "shale-seed custom values", 2)),
        ("NETBOX_VIEWER_V2", token(api, viewer, "shale-seed viewer v2", 2)),
        ("NETBOX_VIEWER_V1", token(api, viewer, "shale-seed viewer v1", 1)),
        ("NETBOX_EXPIRED", token(api, viewer, "shale-seed expired", 2)),
        ("NETBOX_PARTIAL", token(api, partial, "shale-seed partial", 2)),
    ]
    with open(path, "w", encoding="utf-8") as out:
        out.writelines(f"{name}={value}\n" for name, value in lines)


def main():
    api = Api(sys.argv[1].rstrip("/"))
    ids = base_objects(api)
    places(api, ids)
    clusters_and_hosts(api, ids)
    vlans(api, ids)
    addresses(api, ids)
    circuits(api, ids)
    spares(api)
    names_with_a_bar(api, ids)
    rooms_in_two_sites(api)
    custom_fields(api)
    users_and_tokens(api, sys.argv[2])
    print(f"seeded NetBox; tokens written to {sys.argv[2]}")


if __name__ == "__main__":
    main()

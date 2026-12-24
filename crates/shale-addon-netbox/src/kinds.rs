//! The types of objects the add-on knows (NBX-004 to NBX-007): where each is asked for, what a search and a card read of it, and how a
//! value of NetBox becomes text. A nested object, a choice (`{"value", "label"}`), a text and a number are all read the same way.

use crate::clean;
use serde_json::Value;
use shale_source_protocol::MAX_LINK_LINE;

/// One field of a card.
#[derive(Debug)]
pub struct Field {
    /// Stable: the host translates the keys it knows.
    pub key: &'static str,
    pub label: &'static str,
    /// The text keeps its line breaks.
    pub long: bool,
    pub read: fn(&Value) -> String,
}

/// One type of object.
#[derive(Debug)]
pub struct Kind {
    pub label: &'static str,
    /// The word after "may not view".
    pub plural: &'static str,
    /// The path of the list in the API and of the page on the web.
    pub path: &'static str,
    /// The object type as a custom field definition names it (NBX-019).
    pub model: &'static str,
    /// The account's checkbox of the type.
    pub setting: &'static str,
    pub on_by_default: bool,
    /// The key that names an object.
    pub name_key: &'static str,
    pub search_fields: &'static str,
    /// The list takes `site_id` and an object of it says its site (NBX-017). NetBox ignores a filter it does not know, so it is
    /// sent to no other type.
    pub in_site: bool,
    pub card_fields: &'static str,
    pub fields: &'static [Field],
}

/// The text of a value: of an object its name, of a choice its label.
pub fn named(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
            _ => n.to_string(),
        },
        Value::Object(o) => ["name", "display", "label", "model", "cid", "prefix", "address"].iter().filter_map(|k| o.get(*k)?.as_str()).find(|s| !s.trim().is_empty()).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// A number of megabytes; empty without one.
fn megabytes(v: &Value) -> String {
    let n = named(v);
    if n.is_empty() {
        n
    } else {
        format!("{n} MB")
    }
}

/// The disk is in MB since NetBox 4.1 and in GB before; only a 4.1 answer has `display_url`, so older ones are shown as plain numbers.
fn disk(v: &Value) -> String {
    if v["display_url"].is_string() {
        megabytes(&v["disk"])
    } else {
        named(&v["disk"])
    }
}

/// A number of related objects; empty when there is none.
fn count(v: &Value) -> String {
    let n = named(v);
    if n == "0" {
        String::new()
    } else {
        n
    }
}

/// The first of the keys that has a text.
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter().map(|k| named(&v[*k])).find(|s| !s.is_empty()).unwrap_or_default()
}

/// The site: its own key, or the scope of a prefix or cluster when that is a site (NetBox 4.2 and later).
pub fn site(v: &Value) -> String {
    let own = named(&v["site"]);
    if own.is_empty() && v["scope_type"] == "dcim.site" {
        named(&v["scope"])
    } else {
        own
    }
}

/// The interface and the device or virtual machine an address is on.
fn assigned(v: &Value) -> String {
    let on = &v["assigned_object"];
    let interface = named(on);
    let host = first(on, &["device", "virtual_machine"]);
    match (interface.is_empty(), host.is_empty()) {
        (false, false) => format!("{interface} on {host}"),
        (false, true) => interface,
        _ => host,
    }
}

const ROLE: Field = Field { key: "role", label: "Role", long: false, read: |v| first(v, &["role", "device_role"]) };
const TYPE: Field = Field { key: "type", label: "Type", long: false, read: |v| first(v, &["device_type", "rack_type", "type"]) };
const MANUFACTURER: Field = Field { key: "manufacturer", label: "Manufacturer", long: false, read: |v| named(&v["device_type"]["manufacturer"]) };
const SITE: Field = Field { key: "site", label: "Site", long: false, read: site };
const LOCATION: Field = Field { key: "location", label: "Location", long: false, read: |v| named(&v["location"]) };
const PARENT: Field = Field { key: "parent", label: "Parent location", long: false, read: |v| named(&v["parent"]) };
const FACILITY: Field = Field { key: "facility", label: "Facility", long: false, read: |v| named(&v["facility"]) };
const RACK_COUNT: Field = Field { key: "rack_count", label: "Racks", long: false, read: |v| count(&v["rack_count"]) };
const DEVICE_COUNT: Field = Field { key: "device_count", label: "Devices", long: false, read: |v| count(&v["device_count"]) };
const RACK: Field = Field { key: "rack", label: "Rack", long: false, read: |v| named(&v["rack"]) };
const POSITION: Field = Field { key: "position", label: "Position", long: false, read: |v| named(&v["position"]) };
const PLATFORM: Field = Field { key: "platform", label: "Platform", long: false, read: |v| named(&v["platform"]) };
const SERIAL: Field = Field { key: "serial", label: "Serial number", long: false, read: |v| named(&v["serial"]) };
const ASSET_TAG: Field = Field { key: "asset_tag", label: "Asset tag", long: false, read: |v| named(&v["asset_tag"]) };
const PRIMARY_IP4: Field = Field { key: "primary_ip4", label: "Primary IPv4", long: false, read: |v| named(&v["primary_ip4"]) };
const PRIMARY_IP6: Field = Field { key: "primary_ip6", label: "Primary IPv6", long: false, read: |v| named(&v["primary_ip6"]) };
const CLUSTER: Field = Field { key: "cluster", label: "Cluster", long: false, read: |v| named(&v["cluster"]) };
const CPU: Field = Field { key: "cpu", label: "vCPUs", long: false, read: |v| named(&v["vcpus"]) };
const MEMORY: Field = Field { key: "memory", label: "Memory", long: false, read: |v| megabytes(&v["memory"]) };
const DISK: Field = Field { key: "disk", label: "Disk", long: false, read: disk };
const VRF: Field = Field { key: "vrf", label: "VRF", long: false, read: |v| named(&v["vrf"]) };
/// The VLAN of a prefix, with its ID as NetBox writes it in `display`.
const VLAN: Field = Field { key: "vlan", label: "VLAN", long: false, read: |v| first(&v["vlan"], &["display", "name"]) };
/// The ID of a VLAN itself.
const VLAN_ID: Field = Field { key: "vlan", label: "VLAN", long: false, read: |v| named(&v["vid"]) };
const DNS_NAME: Field = Field { key: "dns_name", label: "DNS name", long: false, read: |v| named(&v["dns_name"]) };
const ASSIGNED: Field = Field { key: "assigned_object", label: "Assigned to", long: false, read: assigned };
const PROVIDER: Field = Field { key: "provider", label: "Provider", long: false, read: |v| named(&v["provider"]) };
const TENANT: Field = Field { key: "tenant", label: "Tenant", long: false, read: |v| named(&v["tenant"]) };
const DESCRIPTION: Field = Field { key: "description", label: "Description", long: true, read: |v| named(&v["description"]) };

/// Every type, in the order of the account's checkboxes and of the hits.
pub static KINDS: [Kind; 11] = [
    Kind {
        label: "Device",
        plural: "devices",
        path: "dcim/devices",
        model: "dcim.device",
        setting: "search_devices",
        on_by_default: true,
        name_key: "name",
        search_fields: "id,display,display_url,name,status,site",
        in_site: true,
        card_fields: "id,display,name,status,role,device_role,device_type,site,location,rack,position,platform,serial,asset_tag,primary_ip4,primary_ip6,cluster,tenant,description,tags,last_updated",
        fields: &[ROLE, TYPE, MANUFACTURER, SITE, LOCATION, RACK, POSITION, PLATFORM, SERIAL, ASSET_TAG, PRIMARY_IP4, PRIMARY_IP6, CLUSTER, TENANT, DESCRIPTION],
    },
    Kind {
        label: "Virtual machine",
        plural: "virtual machines",
        path: "virtualization/virtual-machines",
        model: "virtualization.virtualmachine",
        setting: "search_virtual_machines",
        on_by_default: true,
        name_key: "name",
        search_fields: "id,display,display_url,name,status,site",
        in_site: true,
        card_fields: "id,display,display_url,name,status,role,site,cluster,platform,serial,primary_ip4,primary_ip6,vcpus,memory,disk,tenant,description,tags,last_updated",
        fields: &[ROLE, SITE, CLUSTER, PLATFORM, SERIAL, PRIMARY_IP4, PRIMARY_IP6, CPU, MEMORY, DISK, TENANT, DESCRIPTION],
    },
    Kind {
        label: "IP address",
        plural: "IP addresses",
        path: "ipam/ip-addresses",
        model: "ipam.ipaddress",
        setting: "search_ip_addresses",
        on_by_default: true,
        name_key: "address",
        search_fields: "id,display,display_url,address,status,assigned_object_type,assigned_object",
        in_site: false,
        card_fields: "id,display,address,status,role,vrf,dns_name,assigned_object_type,assigned_object,tenant,description,tags,last_updated",
        fields: &[ROLE, VRF, DNS_NAME, ASSIGNED, TENANT, DESCRIPTION],
    },
    Kind {
        label: "Prefix",
        plural: "prefixes",
        path: "ipam/prefixes",
        model: "ipam.prefix",
        setting: "search_prefixes",
        on_by_default: true,
        name_key: "prefix",
        search_fields: "id,display,display_url,prefix,status,site,scope_type,scope",
        in_site: true,
        card_fields: "id,display,prefix,status,role,site,scope_type,scope,vrf,vlan,tenant,description,tags,last_updated",
        fields: &[ROLE, SITE, VRF, VLAN, TENANT, DESCRIPTION],
    },
    Kind {
        label: "VLAN",
        plural: "VLANs",
        path: "ipam/vlans",
        model: "ipam.vlan",
        setting: "search_vlans",
        on_by_default: true,
        name_key: "name",
        search_fields: "id,display,display_url,name,vid,status,site",
        in_site: true,
        card_fields: "id,display,name,vid,status,role,site,tenant,description,tags,last_updated",
        fields: &[VLAN_ID, ROLE, SITE, TENANT, DESCRIPTION],
    },
    Kind {
        label: "Site",
        plural: "sites",
        path: "dcim/sites",
        model: "dcim.site",
        setting: "search_sites",
        on_by_default: true,
        name_key: "name",
        search_fields: "id,display,display_url,name,status",
        in_site: false,
        card_fields: "id,display,name,status,tenant,description,tags,last_updated",
        fields: &[TENANT, DESCRIPTION],
    },
    // a room of a site, often; rooms of one name in several sites are told apart by their site and parent
    Kind {
        label: "Location",
        plural: "locations",
        path: "dcim/locations",
        model: "dcim.location",
        setting: "search_locations",
        on_by_default: true,
        name_key: "name",
        search_fields: "id,display,display_url,name,status,site,parent",
        in_site: true,
        card_fields: "id,display,name,status,site,parent,facility,tenant,description,tags,rack_count,device_count,last_updated",
        fields: &[SITE, PARENT, FACILITY, TENANT, DESCRIPTION, RACK_COUNT, DEVICE_COUNT],
    },
    Kind {
        label: "Rack",
        plural: "racks",
        path: "dcim/racks",
        model: "dcim.rack",
        setting: "search_racks",
        on_by_default: false,
        name_key: "name",
        search_fields: "id,display,display_url,name,status,site",
        in_site: true,
        card_fields: "id,display,name,status,role,rack_type,type,site,location,serial,asset_tag,tenant,description,tags,last_updated",
        fields: &[ROLE, TYPE, SITE, LOCATION, SERIAL, ASSET_TAG, TENANT, DESCRIPTION],
    },
    Kind {
        label: "Circuit",
        plural: "circuits",
        path: "circuits/circuits",
        model: "circuits.circuit",
        setting: "search_circuits",
        on_by_default: false,
        name_key: "cid",
        search_fields: "id,display,display_url,cid,status",
        in_site: false,
        card_fields: "id,display,cid,status,type,provider,tenant,description,tags,last_updated",
        fields: &[TYPE, PROVIDER, TENANT, DESCRIPTION],
    },
    Kind {
        label: "Cluster",
        plural: "clusters",
        path: "virtualization/clusters",
        model: "virtualization.cluster",
        setting: "search_clusters",
        on_by_default: false,
        name_key: "name",
        search_fields: "id,display,display_url,name,status,site,scope_type,scope",
        in_site: true,
        card_fields: "id,display,name,status,type,site,scope_type,scope,tenant,description,tags,last_updated",
        fields: &[TYPE, SITE, TENANT, DESCRIPTION],
    },
    Kind {
        label: "Tenant",
        plural: "tenants",
        path: "tenancy/tenants",
        model: "tenancy.tenant",
        setting: "search_tenants",
        on_by_default: false,
        name_key: "name",
        search_fields: "id,display,display_url,name",
        in_site: false,
        card_fields: "id,display,name,description,tags,last_updated",
        fields: &[DESCRIPTION],
    },
];

impl Kind {
    /// The name of an object of this type, one line; a nameless one (a device may have no name) is its `display` text or its number.
    pub fn title(&self, object: &Value, id: u64) -> String {
        let name = [self.name_key, "display"].iter().map(|k| clean::line(&named(&object[*k]), MAX_LINK_LINE)).find(|s| !s.is_empty());
        name.unwrap_or_else(|| format!("{} {id}", self.label))
    }

    /// What tells a hit apart from another of the same name: status and site (and for a location its parent), or for an address
    /// what it is on. A VLAN's ID comes first, because many VLANs share a name.
    pub fn detail(&self, object: &Value) -> String {
        let on = assigned(object);
        let parts = if on.is_empty() { vec![named(&object["status"]), site(object), named(&object["parent"])] } else { vec![on] };
        let vid = named(&object["vid"]);
        let vlan = (!vid.is_empty()).then(|| format!("VLAN {vid}"));
        let said: Vec<String> = vlan.into_iter().chain(parts).filter(|p| !p.is_empty()).collect();
        clean::line(&said.join(" · "), MAX_LINK_LINE)
    }
}

#[cfg(test)]
#[path = "kinds_tests.rs"]
mod tests;

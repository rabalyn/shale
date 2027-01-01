//! A manifest builder (EXT-251): builds the [`Manifest`] of the protocol crate and checks it the way the host does, so an add-on that builds one
//! cannot ship a manifest the host refuses. The host reads `manifest.toml` of the package; the add-ons keep that file, and [`check`] runs the same checks on
//! what they parse from it.

use serde_json::{json, Map, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, Capabilities, Family, Hello, Manifest, ProtocolVersion};

/// Builds a [`Manifest`]. The protocol range starts as `1.0` to `1.1`; every other field as the manifest's own default.
#[derive(Debug, Clone)]
pub struct ManifestBuilder {
    fields: Map<String, Value>,
    families: Vec<String>,
    targets: Vec<String>,
}

impl ManifestBuilder {
    pub fn new(id: &str, version: &str) -> ManifestBuilder {
        let mut fields = Map::new();
        fields.insert("id".into(), json!(id));
        fields.insert("version".into(), json!(version));
        let mut b = ManifestBuilder { fields, families: Vec::new(), targets: Vec::new() };
        b.protocol(ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1));
        b
    }

    /// The name the host shows for the add-on.
    pub fn name(&mut self, name: &str) -> &mut Self {
        self.fields.insert("name".into(), json!(name));
        self
    }

    /// The protocol versions the add-on speaks, inclusive.
    pub fn protocol(&mut self, min: ProtocolVersion, max: ProtocolVersion) -> &mut Self {
        self.fields.insert("protocol".into(), json!({"min": min.to_string(), "max": max.to_string()}));
        self
    }

    /// A family of items the add-on delivers.
    pub fn family(&mut self, family: &Family) -> &mut Self {
        self.families.push(family.as_str().to_string());
        self
    }

    /// What the add-on needs the host for (everything is off unless set).
    pub fn capabilities(&mut self, capabilities: &Capabilities) -> &mut Self {
        self.fields.insert("capabilities".into(), serde_json::to_value(capabilities).unwrap_or(Value::Null));
        self
    }

    /// A Rust target triple the package is built for.
    pub fn target(&mut self, triple: &str) -> &mut Self {
        self.targets.push(triple.to_string());
        self
    }

    /// The add-on ships switched on (EXT-144).
    pub fn default_enabled(&mut self) -> &mut Self {
        self.fields.insert("default_enabled".into(), json!(true));
        self
    }

    /// Any other field of the manifest by its name (a `[[sinks]]` table, the `note_layout`, ...), as the JSON the TOML table reads as.
    pub fn field(&mut self, name: &str, value: Value) -> &mut Self {
        self.fields.insert(name.to_string(), value);
        self
    }

    /// The manifest, or why the protocol crate refuses it (a field that does not read, a size, a bad id).
    pub fn build(&self) -> Result<Manifest, String> {
        let mut fields = self.fields.clone();
        fields.insert("families".into(), json!(self.families));
        fields.insert("targets".into(), json!(self.targets));
        let manifest: Manifest = serde_json::from_value(Value::Object(fields)).map_err(|e| format!("the manifest does not read: {e}"))?;
        manifest.validate().map_err(|e| e.to_string())?;
        Ok(manifest)
    }
}

/// The checks the host makes of a package's manifest (`validate`, EXT-005; a target, and a protocol range the add-on's versions fit, EXT-030), and that it
/// agrees with the add-on's `hello`: the same id and version (EXT-004), and a sink, an engine, an importer, shared lists or languages in the manifest only with the
/// feature that announces it. Returns every problem, none when the manifest is fine.
pub fn check(manifest: &Manifest, hello: &Hello) -> Vec<String> {
    let mut problems = Vec::new();
    if let Err(e) = manifest.validate() {
        problems.push(format!("the manifest is refused: {e}"));
    }
    if manifest.targets.is_empty() {
        problems.push("the manifest names no target".to_string());
    }
    match &hello.extension {
        None => problems.push("the hello does not say which add-on it is".to_string()),
        Some(e) => {
            if e.id != manifest.id {
                problems.push(format!("the hello says {:?}, the manifest {:?}", e.id, manifest.id));
            }
            if e.version != manifest.version {
                problems.push(format!("the hello says version {:?}, the manifest {:?}", e.version, manifest.version));
            }
        }
    }
    let (low, high) = (hello.protocol.iter().min(), hello.protocol.iter().max());
    if let (Some(low), Some(high)) = (low, high) {
        if manifest.protocol.min > *low || manifest.protocol.max < *high {
            problems.push(format!("the manifest's protocol range {} to {} does not hold the hello's {low} to {high}", manifest.protocol.min, manifest.protocol.max));
        }
    }
    let announced = |name: &str| hello.features.iter().any(|f| f == name);
    for (present, name, what) in [
        (!manifest.sinks.is_empty(), feature::SINKS, "sinks"),
        (!manifest.engines.is_empty(), feature::ENGINES, "engines"),
        (!manifest.file_formats.is_empty(), feature::DIAGRAMS, "file_formats"),
        (!manifest.importers.is_empty(), feature::IMPORTERS, "importers"),
        (manifest.shared_lists.is_some(), feature::SHARED_LISTS, "shared_lists"),
        (manifest.shared_lists.as_ref().is_some_and(|l| !l.write.is_empty()), feature::SHARED_LISTS_WRITE, "shared_lists.write"),
        (!manifest.languages.is_empty(), feature::TEXTS, "languages"),
    ] {
        if present && !announced(name) {
            problems.push(format!("the manifest declares {what} but the hello does not list the feature {name:?}"));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hello::{hello, V1_1};

    fn good() -> Manifest {
        ManifestBuilder::new("demo", "1.0.0").name("Demo").family(&Family::Generic).target("x86_64-unknown-linux-gnu").build().unwrap()
    }

    // spec: EXT-251
    #[test]
    fn ext_251_a_built_manifest_passes_the_check_with_a_matching_hello() {
        let m = good();
        assert_eq!((m.id.as_str(), m.name.as_deref(), m.families.len(), m.targets.len()), ("demo", Some("Demo"), 1, 1));
        assert_eq!(check(&m, &hello("demo", "1.0.0", "", &V1_1, &[])), Vec::<String>::new());
    }

    // spec: EXT-251
    #[test]
    fn ext_251_the_builder_refuses_what_the_protocol_crate_refuses() {
        assert!(ManifestBuilder::new("Bad Id", "1").target("t").build().is_err(), "an id with a capital and a space");
        assert!(ManifestBuilder::new("demo", "1").protocol(ProtocolVersion::new(1, 2), ProtocolVersion::new(1, 0)).build().is_err(), "min above max");
        assert!(ManifestBuilder::new("demo", "1").field("capabilities", json!("no")).build().is_err(), "a field that does not read");
    }

    // spec: EXT-251
    #[test]
    fn ext_251_the_check_names_every_mismatch_between_the_manifest_and_the_hello() {
        let m = good();
        let other = hello("other", "2.0.0", "", &[ProtocolVersion::new(1, 0), ProtocolVersion::new(1, 2)], &[]);
        let found = check(&m, &other);
        assert_eq!(found.len(), 3, "{found:?}");
        let found = check(&ManifestBuilder::new("demo", "1.0.0").build().unwrap(), &Hello::new(vec![], &[]));
        assert_eq!(found.len(), 2, "no target and no extension in the hello: {found:?}");
        let sinks = ManifestBuilder::new("demo", "1.0.0").target("t").field("sinks", json!([{"id": "s", "name": "S", "push_label": "Push"}])).build().expect("a manifest with a sink");
        assert!(check(&sinks, &hello("demo", "1.0.0", "", &V1_1, &[])).iter().any(|p| p.contains("sinks")));
        assert!(check(&sinks, &hello("demo", "1.0.0", "", &V1_1, &[feature::SINKS])).iter().all(|p| !p.contains("sinks")));
    }

    // spec: EXT-561
    #[test]
    fn ext_561_shared_lists_and_languages_need_their_features_in_the_hello() {
        let m = ManifestBuilder::new("demo", "1.0.0").target("t").field("shared_lists", json!({"name": "Lists", "icon": "list"})).field("languages", json!(["en"])).build().expect("a manifest with lists");
        let found = check(&m, &hello("demo", "1.0.0", "", &V1_1, &[]));
        assert!(found.iter().any(|p| p.contains("shared_lists")) && found.iter().any(|p| p.contains("languages")), "{found:?}");
        let found = check(&m, &hello("demo", "1.0.0", "", &V1_1, &[feature::SHARED_LISTS, feature::TEXTS]));
        assert!(found.iter().all(|p| !p.contains("shared_lists") && !p.contains("languages")), "{found:?}");
    }

    // spec: EXT-593
    #[test]
    fn ext_593_a_manifest_with_write_forms_needs_the_feature_in_the_hello_and_one_without_does_not() {
        let with = |write: serde_json::Value| {
            ManifestBuilder::new("demo", "1.0.0").target("t").field("read_only", json!(true)).field("shared_lists", json!({"name": "Lists", "icon": "list", "write": write})).build().expect("a manifest with lists")
        };
        let old = hello("demo", "1.0.0", "", &V1_1, &[feature::SHARED_LISTS]);
        assert!(check(&with(json!([])), &old).iter().all(|p| !p.contains("shared_lists")));
        let writes = with(json!([{"method": "PUT", "path": "/api/a/{id}"}]));
        assert!(check(&writes, &old).iter().any(|p| p.contains("shared_lists.write")));
        let new = hello("demo", "1.0.0", "", &V1_1, &[feature::SHARED_LISTS, feature::SHARED_LISTS_WRITE]);
        assert!(check(&writes, &new).iter().all(|p| !p.contains("shared_lists")));
    }

    // spec: EXT-343
    #[test]
    fn ext_343_a_manifest_with_file_formats_must_announce_the_feature_diagrams() {
        let format = json!([{"id": "f", "name": "F", "kind": "diagram", "suffixes": [".fdia"], "limits": {"max_bytes": 1000, "max_pages": 1, "max_items": 10}}]);
        let m = ManifestBuilder::new("demo", "1.0.0").target("t").field("file_formats", format).build().expect("a manifest with a file format");
        assert!(check(&m, &hello("demo", "1.0.0", "", &V1_1, &[])).iter().any(|p| p.contains("file_formats")));
        assert!(check(&m, &hello("demo", "1.0.0", "", &V1_1, &[feature::DIAGRAMS])).iter().all(|p| !p.contains("file_formats")));
    }
}

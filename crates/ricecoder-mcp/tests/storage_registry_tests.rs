use std::{path::Path, sync::Arc};

use ricecoder_mcp::{
    error::Error,
    metadata::{ParameterMetadata, ToolMetadata, ToolSource},
    JsonToolRegistryStorage, ToolRegistry, ToolRegistryCache, ToolRegistryPersistence,
    ToolRegistryStorage,
};

fn tool(id: &str, category: &str, server: Option<&str>) -> ToolMetadata {
    let mut t = ToolMetadata::new(
        id.into(),
        format!("{id} name"),
        "desc".into(),
        category.into(),
        "string".into(),
        ToolSource::Custom,
    );
    t.add_parameter(
        ParameterMetadata::new("p".into(), "string".into(), "pd".into(), true)
            .with_default(serde_json::json!("d")),
    );
    if let Some(s) = server {
        t.set_server_id(s.into());
    }
    t
}

fn registry() -> ToolRegistry {
    let mut r = ToolRegistry::default();
    r.register_tool(tool("a", "files", Some("s1"))).unwrap();
    r.register_tool(tool("b", "files", Some("s2"))).unwrap();
    r.register_tool(tool("c", "net", None)).unwrap();
    r
}

#[test]
fn registry_rejects_duplicates_and_filters() {
    let mut r = registry();
    assert_eq!(r.tool_count(), 3);
    assert!(matches!(
        r.register_tool(tool("a", "x", None)),
        Err(Error::NamingConflict(m)) if m.contains("'a'")
    ));
    assert_eq!(r.get_tool("c").unwrap().category, "net");
    assert!(r.get_tool("zzz").is_none());
    assert_eq!(r.list_tools_by_category("files").len(), 2);
    assert_eq!(r.list_tools_by_server("s2").len(), 1);
    assert!(r.list_tools_by_server("none").is_empty());
    assert_eq!(r.list_tools().len(), 3);
}

/// A mutation that should make metadata invalid, paired with the expected error text
type InvalidCase = (Box<dyn Fn(&mut ToolMetadata)>, &'static str);

#[test]
fn metadata_documentation_and_validation() {
    let t = tool("a", "files", None);
    let doc = t.get_documentation();
    assert!(doc.starts_with("# a name\n"));
    assert!(doc.contains("**Category**: files"));
    assert!(doc.contains("- **p** (string, required): pd"));
    assert!(doc.contains("Default: \"d\""));
    assert!(doc.ends_with("## Returns\n\nstring\n"));
    let bare = ToolMetadata::new(
        "x".into(),
        "X".into(),
        "d".into(),
        "c".into(),
        "r".into(),
        ToolSource::BuiltIn,
    );
    assert!(!bare.get_documentation().contains("## Parameters"));

    assert!(t.validate().is_ok());
    let cases: Vec<InvalidCase> = vec![
        (Box::new(|t| t.id.clear()), "ID"),
        (Box::new(|t| t.name.clear()), "name cannot"),
        (Box::new(|t| t.description.clear()), "description cannot"),
        (Box::new(|t| t.category.clear()), "category"),
        (Box::new(|t| t.return_type.clear()), "return type"),
        (Box::new(|t| t.parameters[0].name.clear()), "Parameter name"),
        (
            Box::new(|t| t.parameters[0].type_.clear()),
            "Parameter type",
        ),
        (
            Box::new(|t| t.parameters[0].description.clear()),
            "Parameter description",
        ),
    ];
    for (mutate, needle) in cases {
        let mut bad = tool("a", "files", None);
        mutate(&mut bad);
        let e = bad.validate().unwrap_err();
        assert!(e.contains(needle), "{e}");
    }
}

#[test]
fn json_storage_round_trips_registries_and_tools() {
    let dir = tempfile::tempdir().unwrap();
    let s = JsonToolRegistryStorage;
    let reg_path = dir.path().join("registry.json");
    s.save_registry(&registry(), &reg_path).unwrap();
    let loaded = s.load_registry(&reg_path).unwrap();
    assert_eq!(loaded.tool_count(), 3);
    assert_eq!(
        loaded.get_tool("a").unwrap().server_id.as_deref(),
        Some("s1")
    );

    let tool_path = dir.path().join("t.json");
    s.save_tool(&tool("solo", "c", None), &tool_path).unwrap();
    let t = s.load_tool(&tool_path).unwrap();
    assert_eq!(t.id, "solo");
    assert_eq!(t.parameters[0].default, Some(serde_json::json!("d")));

    assert!(matches!(
        s.load_tool(&dir.path().join("missing.json")),
        Err(Error::IoError(_))
    ));
    std::fs::write(dir.path().join("bad.json"), "{").unwrap();
    assert!(matches!(
        s.load_tool(&dir.path().join("bad.json")),
        Err(Error::SerializationError(_))
    ));
    assert!(matches!(
        s.load_registry(&dir.path().join("bad.json")),
        Err(Error::SerializationError(_))
    ));
    assert!(s
        .save_registry(&registry(), &dir.path().join("no").join("r.json"))
        .is_err());
}

#[test]
fn loading_a_registry_with_duplicate_ids_reports_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let dup = serde_json::to_string(&vec![tool("a", "x", None), tool("a", "x", None)]).unwrap();
    let p = dir.path().join("dup.json");
    std::fs::write(&p, dup).unwrap();
    assert!(matches!(
        JsonToolRegistryStorage::new().load_registry(&p),
        Err(Error::NamingConflict(_))
    ));
}

#[test]
fn list_tools_skips_unreadable_and_non_json_files() {
    let dir = tempfile::tempdir().unwrap();
    let s = JsonToolRegistryStorage::new();
    assert!(s.list_tools(&dir.path().join("absent")).unwrap().is_empty());
    s.save_tool(&tool("one", "c", None), &dir.path().join("one.json"))
        .unwrap();
    s.save_tool(&tool("two", "c", None), &dir.path().join("two.json"))
        .unwrap();
    std::fs::write(dir.path().join("broken.json"), "nope").unwrap();
    std::fs::write(dir.path().join("readme.txt"), "x").unwrap();
    let mut ids: Vec<_> = s
        .list_tools(dir.path())
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["one", "two"]);
}

fn persistence(root: &Path) -> ToolRegistryPersistence {
    ToolRegistryPersistence::new(
        Arc::new(JsonToolRegistryStorage::new()),
        root.join("nested").join("registry.json"),
        root.join("tools"),
    )
}

#[test]
fn persistence_creates_directories_and_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let p = persistence(dir.path());
    assert_eq!(
        p.load_registry().unwrap().tool_count(),
        0,
        "missing file yields an empty registry"
    );
    p.save_registry(&registry()).unwrap();
    assert_eq!(p.load_registry().unwrap().tool_count(), 3);

    assert!(p.list_tools().unwrap().is_empty());
    p.save_tool(&tool("solo", "c", None)).unwrap();
    assert!(dir.path().join("tools").join("solo.json").exists());
    assert_eq!(p.load_tool("solo").unwrap().name, "solo name");
    assert_eq!(p.list_tools().unwrap().len(), 1);
    assert!(p.load_tool("ghost").is_err());
}

#[test]
fn export_and_import_support_json_and_yaml_only() {
    let dir = tempfile::tempdir().unwrap();
    let p = persistence(dir.path());
    for (fmt, name) in [("json", "e.json"), ("yaml", "e.yaml")] {
        let path = dir.path().join(name);
        p.export_registry(&registry(), &path, fmt).unwrap();
        let back = p.import_registry(&path, fmt).unwrap();
        assert_eq!(back.tool_count(), 3, "{fmt}");
        assert_eq!(back.get_tool("b").unwrap().server_id.as_deref(), Some("s2"));
    }
    let path = dir.path().join("e.toml");
    assert!(
        matches!(p.export_registry(&registry(), &path, "toml"), Err(Error::ConfigError(m)) if m.contains("export format: toml"))
    );
    assert!(
        matches!(p.import_registry(&path, "toml"), Err(Error::ConfigError(m)) if m.contains("import format: toml"))
    );
    assert!(matches!(
        p.import_registry(&dir.path().join("missing.json"), "json"),
        Err(Error::IoError(_))
    ));
    assert!(matches!(
        p.import_registry(&dir.path().join("missing.yaml"), "yaml"),
        Err(Error::IoError(_))
    ));
    std::fs::write(dir.path().join("bad.yaml"), "- [").unwrap();
    assert!(matches!(
        p.import_registry(&dir.path().join("bad.yaml"), "yaml"),
        Err(Error::ConfigError(_))
    ));
    std::fs::write(dir.path().join("bad.json"), "[").unwrap();
    assert!(matches!(
        p.import_registry(&dir.path().join("bad.json"), "json"),
        Err(Error::SerializationError(_))
    ));
}

#[tokio::test]
async fn cache_returns_fresh_entries_and_honours_ttl() {
    let c = ToolRegistryCache::new(3600);
    assert!(c.get("k").await.is_none());
    c.set("k".into(), registry()).await;
    assert_eq!(c.get("k").await.unwrap().tool_count(), 3);
    c.cleanup_expired().await;
    assert!(c.get("k").await.is_some());
    c.clear().await;
    assert!(c.get("k").await.is_none());

    // a zero TTL expires immediately
    let zero = ToolRegistryCache::new(0);
    zero.set("k".into(), registry()).await;
    assert!(zero.get("k").await.is_none());
    zero.cleanup_expired().await;
    assert!(zero.get("k").await.is_none());
}

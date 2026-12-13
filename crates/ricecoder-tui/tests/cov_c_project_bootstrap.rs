use std::path::PathBuf;

use ricecoder_tui::project_bootstrap::{Language, ProjectBootstrap, ProjectInfo, ProjectType};
use tempfile::TempDir;

fn dir_with(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    for (name, body) in files {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, body).unwrap();
    }
    dir
}

async fn run(files: &[(&str, &str)]) -> ricecoder_tui::project_bootstrap::BootstrapResult {
    let dir = dir_with(files);
    ProjectBootstrap::new(dir.path().to_path_buf())
        .bootstrap()
        .await
        .unwrap()
}

#[test]
fn new_bootstrap_is_blank() {
    let b = ProjectBootstrap::new(PathBuf::from("/some/where"));
    assert_eq!(b.working_directory, PathBuf::from("/some/where"));
    assert!(b.project_type.is_none() && b.primary_language.is_none());
    assert!(b.project_config.is_empty());
    assert!(!b.bootstrapped);
    assert!(b.get_project_info().is_none());
}

#[tokio::test]
async fn rust_project_loads_cargo_and_defaults() {
    let r = run(&[(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )])
    .await;
    assert_eq!(r.primary_language, Language::Rust);
    assert_eq!(r.configurations["cargo"]["package"]["name"], "demo");
    assert_eq!(r.configurations["language"]["lsp"], "rust-analyzer");
    assert_eq!(r.configurations["language"]["test_runner"], "cargo test");
    assert_eq!(
        r.integrations,
        vec!["rust-analyzer", "cargo", "rustfmt", "git", "file_watcher"]
    );
}

#[tokio::test]
async fn rust_project_with_invalid_cargo_toml_skips_cargo_entry() {
    let r = run(&[("Cargo.toml", "this is = = not toml")]).await;
    assert!(!r.configurations.contains_key("cargo"));
    assert_eq!(r.configurations["language"]["name"], "rust");
}

#[tokio::test]
async fn python_project_loads_pyproject_and_requirements() {
    let r = run(&[
        ("pyproject.toml", "[project]\nname = \"pydemo\"\n"),
        ("requirements.txt", "requests==2.0\n"),
    ])
    .await;
    assert_eq!(r.primary_language, Language::Python);
    assert_eq!(r.configurations["pyproject"]["project"]["name"], "pydemo");
    assert_eq!(r.configurations["requirements"], "requests==2.0\n");
    assert_eq!(r.configurations["language"]["formatter"], "black");
    assert_eq!(
        r.integrations,
        vec!["pylsp", "black", "pytest", "git", "file_watcher"]
    );
}

#[tokio::test]
async fn typescript_project_loads_package_and_tsconfig() {
    let r = run(&[
        ("package.json", r#"{"name":"web","version":"1.0.0"}"#),
        ("tsconfig.json", r#"{"compilerOptions":{"strict":true}}"#),
    ])
    .await;
    assert_eq!(r.primary_language, Language::TypeScript);
    assert_eq!(r.configurations["package"]["name"], "web");
    assert_eq!(
        r.configurations["tsconfig"]["compilerOptions"]["strict"],
        true
    );
    assert_eq!(r.configurations["language"]["formatter"], "prettier");
    assert_eq!(
        r.integrations,
        vec![
            "typescript-language-server",
            "prettier",
            "eslint",
            "git",
            "file_watcher"
        ]
    );
}

#[tokio::test]
async fn typescript_project_ignores_malformed_json() {
    let r = run(&[("package.json", "{not json")]).await;
    assert!(!r.configurations.contains_key("package"));
    assert!(!r.configurations.contains_key("tsconfig"));
}

#[tokio::test]
async fn go_project_loads_go_mod() {
    let r = run(&[("go.mod", "module example.com/m\n")]).await;
    assert_eq!(r.primary_language, Language::Go);
    assert_eq!(r.configurations["go_mod"], "module example.com/m\n");
    assert_eq!(r.configurations["language"]["lsp"], "gopls");
    assert_eq!(
        r.integrations,
        vec!["gopls", "gofmt", "go", "git", "file_watcher"]
    );
}

#[tokio::test]
async fn java_and_php_use_generic_config_without_language_integrations() {
    for (file, lang) in [
        ("pom.xml", Language::Java),
        ("build.gradle", Language::Java),
        ("composer.json", Language::Php),
    ] {
        let r = run(&[(file, "x")]).await;
        assert_eq!(r.primary_language, lang, "{file}");
        assert_eq!(r.configurations["language"]["name"], "unknown");
        assert!(r.configurations["language"]["lsp"].is_null());
        assert_eq!(r.integrations, vec!["git", "file_watcher"]);
    }
}

#[tokio::test]
async fn empty_directory_is_unknown() {
    let r = run(&[]).await;
    assert_eq!(r.primary_language, Language::Other("Unknown".to_string()));
    assert_eq!(r.configurations.len(), 1);
    assert_eq!(r.integrations, vec!["git", "file_watcher"]);
}

#[tokio::test]
async fn ricecoder_project_config_is_loaded() {
    let r = run(&[
        ("Cargo.toml", "[package]\nname=\"x\"\n"),
        (".ricecoder/config.yaml", "theme: dark\nlevel: 3\n"),
    ])
    .await;
    assert_eq!(r.configurations["ricecoder_project"]["theme"], "dark");
    assert_eq!(r.configurations["ricecoder_project"]["level"], 3);
}

#[tokio::test]
async fn ricecoder_dir_without_config_adds_nothing() {
    let r = run(&[(".ricecoder/other.txt", "hi")]).await;
    assert!(!r.configurations.contains_key("ricecoder_project"));
}

#[tokio::test]
async fn bootstrap_sets_state_and_rejects_second_run() {
    let dir = dir_with(&[("Cargo.toml", "[package]\nname=\"x\"\n")]);
    let mut b = ProjectBootstrap::new(dir.path().to_path_buf());
    let result = b.bootstrap().await.unwrap();
    assert!(b.bootstrapped);
    assert_eq!(b.primary_language, Some(Language::Rust));
    assert_eq!(b.project_type, Some(result.project_type.clone()));
    let err = b.bootstrap().await.unwrap_err().to_string();
    assert!(err.contains("already bootstrapped"), "{err}");
}

#[tokio::test]
async fn project_info_reflects_bootstrapped_configuration() {
    let dir = dir_with(&[("Cargo.toml", "[package]\nname=\"x\"\n")]);
    let mut b = ProjectBootstrap::new(dir.path().to_path_buf());
    let result = b.bootstrap().await.unwrap();
    let info = b.get_project_info().expect("info after bootstrap");
    assert_eq!(info.primary_language, Language::Rust);
    assert_eq!(info.working_directory, dir.path());
    let mut keys = info.config_keys.clone();
    keys.sort();
    let mut expected: Vec<String> = result.configurations.keys().cloned().collect();
    expected.sort();
    assert_eq!(keys, expected);
}

fn info(project_type: ProjectType, lang: Language) -> ProjectInfo {
    ProjectInfo {
        project_type,
        primary_language: lang,
        working_directory: PathBuf::new(),
        config_keys: vec![],
    }
}

#[test]
fn project_type_display_names() {
    for (t, s) in [
        (ProjectType::Library, "Library"),
        (ProjectType::Application, "Application"),
        (ProjectType::Service, "Service"),
        (ProjectType::Monorepo, "Monorepo"),
        (ProjectType::Unknown, "Unknown"),
    ] {
        assert_eq!(info(t, Language::Rust).project_type_display(), s);
    }
}

#[test]
fn language_display_names() {
    for (l, s) in [
        (Language::Rust, "Rust"),
        (Language::Python, "Python"),
        (Language::TypeScript, "TypeScript"),
        (Language::Go, "Go"),
        (Language::Java, "Java"),
        (Language::Kotlin, "Kotlin"),
        (Language::CSharp, "C#"),
        (Language::Php, "PHP"),
        (Language::Ruby, "Ruby"),
        (Language::Swift, "Swift"),
        (Language::Dart, "Dart"),
        (Language::Other("Zig".into()), "Zig"),
    ] {
        assert_eq!(info(ProjectType::Library, l).language_display(), s);
    }
}

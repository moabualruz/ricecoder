//! Rename refactoring behavior across language providers

use std::path::PathBuf;

use ricecoder_refactoring::{
    adapters::{
        GenericRefactoringProvider, PythonRefactoringProvider, RustRefactoringProvider,
        TypeScriptRefactoringProvider,
    },
    Refactoring, RefactoringOptions, RefactoringProvider, RefactoringTarget, RefactoringType,
};

fn rename(new_name: Option<&str>) -> Refactoring {
    Refactoring {
        id: "r".to_string(),
        refactoring_type: RefactoringType::Rename,
        target: RefactoringTarget {
            file: PathBuf::from("f.txt"),
            symbol: "old_name".to_string(),
            range: None,
        },
        options: RefactoringOptions {
            new_name: new_name.map(str::to_string),
            ..RefactoringOptions::default()
        },
    }
}

const CODE: &str = "let old_name = 1; old_name + old_name_suffix";
const EXPECTED: &str = "let fresh = 1; fresh + old_name_suffix";

fn check(provider: &dyn RefactoringProvider, language: &str) {
    let out = provider
        .apply_refactoring(CODE, language, &rename(Some("fresh")))
        .unwrap();
    assert_eq!(out, EXPECTED);
    assert!(provider
        .apply_refactoring(CODE, language, &rename(None))
        .is_err());
}

#[test]
fn rust_rename_uses_new_name() {
    check(&RustRefactoringProvider::new(), "rust");
}

#[test]
fn python_rename_uses_new_name() {
    check(&PythonRefactoringProvider::new(), "python");
}

#[test]
fn typescript_rename_uses_new_name() {
    check(&TypeScriptRefactoringProvider::new(), "typescript");
}

#[test]
fn generic_rename_uses_new_name() {
    check(&GenericRefactoringProvider::new(), "unknown");
}

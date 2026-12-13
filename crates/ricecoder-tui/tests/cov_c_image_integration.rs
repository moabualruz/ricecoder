use std::path::PathBuf;

use ricecoder_tui::ImageIntegration;
use tempfile::TempDir;

fn file(dir: &TempDir, name: &str) -> PathBuf {
    let p = dir.path().join(name);
    std::fs::write(&p, b"img").unwrap();
    p
}

#[test]
fn defaults() {
    let i = ImageIntegration::default();
    assert!(i.enabled);
    assert_eq!(i.max_images_per_prompt, 10);
    assert!(!i.has_images());
    assert_eq!(i.image_count(), 0);
    assert!(i.get_images().is_empty());
}

#[test]
fn drop_adds_existing_files_in_order() {
    let d = TempDir::new().unwrap();
    let (a, b) = (file(&d, "a.png"), file(&d, "b.png"));
    let mut i = ImageIntegration::new();
    let (added, errors) = i.handle_drag_drop_event(vec![a.clone(), b.clone()]);
    assert_eq!(added, vec![a.clone(), b.clone()]);
    assert!(errors.is_empty());
    assert_eq!(i.get_images(), &[a, b]);
    assert!(i.has_images());
    assert_eq!(i.image_count(), 2);
}

#[test]
fn drop_reports_missing_directory_and_duplicate() {
    let d = TempDir::new().unwrap();
    let a = file(&d, "a.png");
    let missing = d.path().join("nope.png");
    let mut i = ImageIntegration::new();
    let (added, errors) = i.handle_drag_drop_event(vec![
        a.clone(),
        a.clone(),
        missing.clone(),
        d.path().to_path_buf(),
    ]);
    assert_eq!(added, vec![a.clone()]);
    assert_eq!(errors.len(), 3);
    assert!(errors[0].starts_with("Image already in context:"));
    assert!(errors[1].starts_with("File does not exist:") && errors[1].contains("nope.png"));
    assert!(errors[2].starts_with("Path is not a file:"));
    assert_eq!(i.image_count(), 1);
}

#[test]
fn drop_stops_at_maximum() {
    let d = TempDir::new().unwrap();
    let files: Vec<_> = (0..4).map(|n| file(&d, &format!("{n}.png"))).collect();
    let mut i = ImageIntegration::new();
    i.set_max_images(2);
    let (added, errors) = i.handle_drag_drop_event(files.clone());
    assert_eq!(added, files[..2].to_vec());
    assert_eq!(
        errors,
        vec!["Maximum number of images (2) reached".to_string()]
    );
    assert_eq!(i.image_count(), 2);
}

#[test]
fn remove_and_clear() {
    let d = TempDir::new().unwrap();
    let (a, b) = (file(&d, "a.png"), file(&d, "b.png"));
    let mut i = ImageIntegration::new();
    i.handle_drag_drop_event(vec![a.clone(), b.clone()]);
    assert!(i.remove_image(&a));
    assert!(!i.remove_image(&a));
    assert_eq!(i.get_images(), &[b]);
    i.clear_images();
    assert!(!i.has_images());
}

#[test]
fn enable_disable_toggle() {
    let mut i = ImageIntegration::new();
    i.disable();
    assert!(!i.enabled);
    i.enable();
    assert!(i.enabled);
}

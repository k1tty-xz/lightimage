use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use lightimage_core::folder::{Direction, FolderList, filter_images};

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(|n| Path::new("/d").join(n)).collect()
}

fn list(names: &[&str], current: &str) -> FolderList {
    FolderList::new(paths(names), &Path::new("/d").join(current), by_name)
}

fn by_name(a: &str, b: &str) -> Ordering {
    a.cmp(b)
}

fn current_name(list: &FolderList) -> &str {
    list.current().file_name().unwrap().to_str().unwrap()
}

#[test]
fn filters_junk() {
    let input = paths(&[
        "IMG_1.JPG",
        "img_10.jpeg",
        "notes.txt",
        "desktop.ini",
        "photo.HEIC",
        "noext",
    ]);
    assert_eq!(
        filter_images(input),
        paths(&["IMG_1.JPG", "img_10.jpeg", "photo.HEIC"])
    );
}

#[test]
fn position_and_steps() {
    let mut l = list(&["a.png", "b.png", "c.png"], "b.png");
    assert_eq!(l.position(), (2, 3));
    assert!(l.step(Direction::Next));
    assert_eq!(l.position(), (3, 3));
    assert!(!l.step(Direction::Next));
    assert_eq!(l.position(), (3, 3));
    assert_eq!(l.peek(Direction::Previous), Some(Path::new("/d/b.png")));
    assert_eq!(l.peek(Direction::Next), None);
}

#[test]
fn current_missing_from_scan_is_inserted() {
    let l = list(&["a.png", "c.png"], "b.png");
    assert_eq!(l.position(), (2, 3));
    assert_eq!(current_name(&l), "b.png");
}

#[test]
fn current_in_another_case_is_not_listed_twice() {
    let l = list(&["A.PNG", "B.PNG"], "a.png");
    assert_eq!(l.position(), (1, 2));
    assert_eq!(current_name(&l), "a.png");
    assert_eq!(l.peek(Direction::Next), Some(Path::new("/d/B.PNG")));
}

#[test]
fn exact_case_wins() {
    let l = list(&["A.png", "a.png"], "a.png");
    assert_eq!(l.position(), (2, 2));
}

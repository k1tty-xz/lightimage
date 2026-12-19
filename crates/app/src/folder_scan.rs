//! Listing a folder's images, sorted as Explorer sorts names.

use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::thread;

use lightimage_core::folder::filter_images;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::HSTRING;

use crate::decode_worker::{Results, WorkerResult, queue_result};

/// `FILE_ATTRIBUTE_HIDDEN`.
const HIDDEN: u32 = 2;

/// Compares two file names as Explorer orders them: case-insensitive, digit runs by value.
#[must_use]
pub(crate) fn str_cmp_logical(a: &str, b: &str) -> Ordering {
    // SAFETY: both arguments are live, null-terminated wide strings for the call.
    unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}

/// The image files directly in `folder` (no directories, nothing hidden), in no particular
/// order: those with a known extension. An unreadable folder has none.
#[must_use]
pub(crate) fn scan_folder(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let files = entries
        .flatten()
        .filter(|entry| {
            entry
                .metadata()
                .is_ok_and(|m| !m.is_dir() && m.file_attributes() & HIDDEN == 0)
        })
        .map(|entry| entry.path());
    filter_images(files)
}

/// Scans `folder` on a short-lived thread, then queues the result for the window.
pub(crate) fn spawn_scan(hwnd: HWND, results: Results, folder: PathBuf) {
    let hwnd = hwnd.0 as usize;
    thread::spawn(move || {
        let files = scan_folder(&folder);
        queue_result(&results, hwnd, WorkerResult::Scanned { folder, files });
    });
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    fn str_cmp_logical_matches_explorer() {
        let mut names = ["img10.jpg", "img2.jpg", "img1.jpg"];
        names.sort_by(|a, b| str_cmp_logical(a, b));
        assert_eq!(names, ["img1.jpg", "img2.jpg", "img10.jpg"]);
        assert_eq!(
            str_cmp_logical("Größe 2.png", "größe 10.png"),
            Ordering::Less
        );
    }

    #[test]
    fn scan_skips_dirs_and_junk() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["a.jpg", "b.PNG", "notes.txt"] {
            std::fs::write(dir.path().join(file), b"").unwrap();
        }
        std::fs::create_dir(dir.path().join("x.png")).unwrap();
        let mut files = scan_folder(dir.path());
        files.sort();
        assert_eq!(files, [dir.path().join("a.jpg"), dir.path().join("b.PNG")]);
    }

    #[test]
    fn scan_skips_hidden_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.jpg"), b"").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .attributes(HIDDEN)
            .open(dir.path().join("._a.jpg"))
            .unwrap();
        assert_eq!(scan_folder(dir.path()), [dir.path().join("a.jpg")]);
    }
}

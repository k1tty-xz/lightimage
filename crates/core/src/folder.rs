//! The ordered list of image files in the current folder, with navigation.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::format::is_image_extension;

/// Direction of travel through the folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Towards the end of the list.
    Next,
    /// Towards the start of the list.
    Previous,
}

/// Compares two file names for sorting.
pub type NameCmp = fn(&str, &str) -> Ordering;

/// Keeps the paths whose extension is a known image extension.
#[must_use]
pub fn filter_images(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|p| {
            p.extension()
                .is_some_and(|e| is_image_extension(&e.to_string_lossy()))
        })
        .collect()
}

/// The file name of `path`, for display and sorting.
pub(crate) fn name(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// The image files of a folder in display order, and the current position.
#[derive(Debug)]
pub struct FolderList {
    files: Vec<PathBuf>,
    index: usize,
    cmp: NameCmp,
}

impl FolderList {
    /// Sorts `files` by name with `cmp`; `current` is added if the scan missed it. A path
    /// typed in another case is the same file on Windows: it takes that file's place.
    #[must_use]
    pub fn new(files: Vec<PathBuf>, current: &Path, cmp: NameCmp) -> Self {
        let mut list = Self {
            files,
            index: 0,
            cmp,
        };
        list.files.sort_by(|a, b| cmp(&name(a), &name(b)));
        let lower = |p: &Path| name(p).to_lowercase();
        let files = list.files.iter();
        let found = (files.clone().position(|p| p == current))
            .or_else(|| files.clone().position(|p| lower(p) == lower(current)));
        if let Some(at) = found {
            list.files[at] = current.to_path_buf();
            list.index = at;
        } else {
            list.index = list.insertion_point(current);
            list.files.insert(list.index, current.to_path_buf());
        }
        list
    }

    fn insertion_point(&self, path: &Path) -> usize {
        let key = name(path);
        self.files
            .partition_point(|p| (self.cmp)(&name(p), &key) == Ordering::Less)
    }

    /// The current file.
    #[must_use]
    pub fn current(&self) -> &Path {
        &self.files[self.index]
    }

    /// The 1-based index of the current file and the total.
    #[must_use]
    pub fn position(&self) -> (usize, usize) {
        (self.index + 1, self.files.len())
    }

    /// The neighbouring file in `dir`, if any.
    #[must_use]
    pub fn peek(&self, dir: Direction) -> Option<&Path> {
        let at = match dir {
            Direction::Next => self.index + 1,
            Direction::Previous => self.index.checked_sub(1)?,
        };
        self.files.get(at).map(PathBuf::as_path)
    }

    /// Moves one file in `dir`; returns false at either end.
    pub fn step(&mut self, dir: Direction) -> bool {
        let moved = self.peek(dir).is_some();
        if moved {
            match dir {
                Direction::Next => self.index += 1,
                Direction::Previous => self.index -= 1,
            }
        }
        moved
    }
}

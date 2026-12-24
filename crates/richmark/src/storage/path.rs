//! Validated, normalized POSIX relative paths scoped to a mounted [`crate::storage::DirectoryBackend`].

use super::StorageError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Validated forward-slash relative path inside an open directory.
///
/// An empty string (`""`) denotes the directory root. Non-root paths contain one or more
/// validated segments separated by `/`, with no leading or trailing slashes, `.` or `..`
/// segments, backslashes, or NUL bytes.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[cfg_attr(not(target_family = "wasm"), schemars(transparent))]
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VfsPath(String);

impl VfsPath {
    /// Returns the directory root path (`""`).
    pub const fn root() -> Self {
        Self(String::new())
    }

    /// Parses and validates a canonical forward-slash relative path.
    pub fn parse(raw: &str) -> Result<Self, StorageError> {
        if raw.is_empty() {
            return Ok(Self::root());
        }
        if raw.starts_with('/') || raw.ends_with('/') {
            return Err(StorageError::InvalidPath(format!(
                "path must not start or end with '/': {raw}"
            )));
        }
        if raw.contains('\\') || raw.contains('\0') {
            return Err(StorageError::InvalidPath(format!(
                "path contains invalid separator or NUL: {raw}"
            )));
        }

        let mut normalized = String::with_capacity(raw.len());
        for (index, segment) in raw.split('/').enumerate() {
            validate_segment(segment)?;
            if index > 0 {
                normalized.push('/');
            }
            normalized.push_str(segment);
        }
        Ok(Self(normalized))
    }

    /// Parses a user-entered path (for example in a Save or Move dialog), trimming surrounding
    /// whitespace and leading/trailing slashes and normalizing backslashes to `/`.
    pub fn parse_user_input(raw: &str) -> Result<Self, StorageError> {
        let trimmed = raw.trim().replace('\\', "/");
        let stripped = trimmed.trim_matches('/');
        if stripped.is_empty() {
            return Ok(Self::root());
        }
        Self::parse(stripped)
    }

    /// Builds a [`VfsPath`] from a relative OS [`Path`].
    pub fn from_relative_os_path(path: &Path) -> Result<Self, StorageError> {
        let mut segments = Vec::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::Normal(part) => {
                    let segment = part.to_string_lossy();
                    validate_segment(&segment)?;
                    segments.push(segment.into_owned());
                }
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(StorageError::InvalidPath(format!(
                        "non-relative OS path component in {}",
                        path.display()
                    )));
                }
            }
        }
        Ok(Self(segments.join("/")))
    }

    /// Returns `true` when this path denotes the directory root.
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the underlying forward-slash relative path string (`""` for root).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns `"/"` for root or the relative path string otherwise, for error messages.
    pub fn display_or_root(&self) -> &str {
        if self.0.is_empty() { "/" } else { &self.0 }
    }

    /// Appends a single validated entry name segment to this directory path.
    pub fn join_segment(&self, name: &str) -> Result<Self, StorageError> {
        let valid = validate_entry_name(name).map_err(StorageError::InvalidPath)?;
        if self.0.is_empty() {
            Ok(Self(valid.to_owned()))
        } else {
            Ok(Self(format!("{}/{valid}", self.0)))
        }
    }

    /// Appends another relative [`VfsPath`] onto `self`.
    pub fn join_relative(&self, other: &Self) -> Self {
        if self.0.is_empty() {
            other.clone()
        } else if other.0.is_empty() {
            self.clone()
        } else {
            Self(format!("{}/{}", self.0, other.0))
        }
    }

    /// Returns the parent directory path, or `None` if `self` is the root.
    pub fn parent(&self) -> Option<Self> {
        if self.0.is_empty() {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some((prefix, _)) => Some(Self(prefix.to_owned())),
            None => Some(Self::root()),
        }
    }

    /// Returns the final path segment (file or directory name), or `None` for root.
    pub fn file_name(&self) -> Option<&str> {
        if self.0.is_empty() {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some((_, name)) => Some(name),
            None => Some(self.0.as_str()),
        }
    }

    /// Returns the basename without its final extension, or `None` for root.
    pub fn file_stem(&self) -> Option<&str> {
        let name = self.file_name()?;
        match name.rsplit_once('.') {
            Some(("", _)) | None => Some(name),
            Some((stem, _)) => Some(stem),
        }
    }

    /// Returns the final file extension (without leading dot), if any.
    pub fn extension(&self) -> Option<&str> {
        let name = self.file_name()?;
        match name.rsplit_once('.') {
            Some(("", _)) | Some((_, "")) | None => None,
            Some((_, ext)) => Some(ext),
        }
    }

    /// Returns `true` if the entry name starts with `.`.
    pub fn is_hidden(&self) -> bool {
        self.file_name().is_some_and(|name| name.starts_with('.'))
    }

    /// Returns `true` when `self` equals `prefix` or resides inside `prefix`.
    pub fn is_within(&self, prefix: &Self) -> bool {
        if prefix.is_root() {
            return true;
        }
        self.0 == prefix.0
            || self
                .0
                .strip_prefix(prefix.0.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Returns `true` when `self` is strictly nested inside `prefix` (excluding `prefix` itself).
    pub fn is_strict_descendant_of(&self, prefix: &Self) -> bool {
        if prefix.is_root() {
            return !self.is_root();
        }
        self.0
            .strip_prefix(prefix.0.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Strips `prefix` from `self` on a segment boundary.
    pub fn strip_prefix(&self, prefix: &Self) -> Option<Self> {
        if prefix.is_root() {
            return Some(self.clone());
        }
        if self.0 == prefix.0 {
            return Some(Self::root());
        }
        let remainder = self.0.strip_prefix(prefix.0.as_str())?;
        let remainder = remainder.strip_prefix('/')?;
        Some(Self(remainder.to_owned()))
    }

    /// Remaps `self` when `old_prefix` is renamed or moved to `new_prefix`.
    pub fn remap_prefix(&self, old_prefix: &Self, new_prefix: &Self) -> Option<Self> {
        let suffix = self.strip_prefix(old_prefix)?;
        Some(new_prefix.join_relative(&suffix))
    }

    /// Converts this relative path into an OS-native relative [`PathBuf`].
    pub fn to_native_relative(&self) -> PathBuf {
        let mut path = PathBuf::new();
        if !self.0.is_empty() {
            for segment in self.0.split('/') {
                path.push(segment);
            }
        }
        path
    }

    /// Resolves a relative POSIX link (such as `../assets/logo.png`) against this file's parent
    /// directory, returning `None` if the link escapes above the workspace root.
    pub fn resolve_relative_link(&self, relative_href: &str) -> Option<Self> {
        let normalized = relative_href.trim().replace('\\', "/");
        if normalized.is_empty() || normalized.starts_with('/') {
            return None;
        }

        let parent = self.parent();
        let mut stack: Vec<&str> = match parent.as_ref() {
            Some(parent) if !parent.is_root() => parent.as_str().split('/').collect(),
            _ => Vec::new(),
        };

        for segment in normalized.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    stack.pop()?;
                }
                part => {
                    if part.contains('\0') {
                        return None;
                    }
                    stack.push(part);
                }
            }
        }

        if stack.is_empty() {
            None
        } else {
            Some(Self(stack.join("/")))
        }
    }

    /// Computes a non-colliding sibling path for duplicating `self` given an existence predicate.
    pub fn next_duplicate_with(&self, mut exists: impl FnMut(&Self) -> bool) -> Option<Self> {
        let parent = self.parent()?;
        let stem = self.file_stem()?;
        let extension = self
            .extension()
            .map(|ext| format!(".{ext}"))
            .unwrap_or_default();

        let first = parent
            .join_segment(&format!("{stem} copy{extension}"))
            .ok()?;
        if !exists(&first) {
            return Some(first);
        }

        for counter in 2..=10_000 {
            let candidate = parent
                .join_segment(&format!("{stem} copy {counter}{extension}"))
                .ok()?;
            if !exists(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    /// Computes a non-colliding path inside `parent` for `file_name` (used when importing uploads).
    pub fn next_available_in(
        parent: &Self,
        raw_file_name: &str,
        mut exists: impl FnMut(&Self) -> bool,
    ) -> Option<Self> {
        let clean = validate_entry_name(raw_file_name).ok()?;
        let initial = parent.join_segment(clean).ok()?;
        if !exists(&initial) {
            return Some(initial);
        }

        let (stem, extension) = match clean.rsplit_once('.') {
            Some(("", _)) | None => (clean, String::new()),
            Some((stem, ext)) => (stem, format!(".{ext}")),
        };

        for counter in 2..=10_000 {
            let candidate = parent
                .join_segment(&format!("{stem} {counter}{extension}"))
                .ok()?;
            if !exists(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

/// Validates a single directory entry name entered by the user.
pub fn validate_entry_name(raw_name: &str) -> Result<&str, String> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty.".to_owned());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("Name cannot be '.' or '..'.".to_owned());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("Name cannot contain path separators.".to_owned());
    }
    Ok(trimmed)
}

fn validate_segment(segment: &str) -> Result<(), StorageError> {
    if segment.is_empty() {
        return Err(StorageError::InvalidPath(
            "path contains an empty segment".to_owned(),
        ));
    }
    if segment == "." || segment == ".." {
        return Err(StorageError::InvalidPath(
            "path cannot contain '.' or '..'".to_owned(),
        ));
    }
    if segment.contains('/') || segment.contains('\\') || segment.contains('\0') {
        return Err(StorageError::InvalidPath(
            "path segment contains invalid separator".to_owned(),
        ));
    }
    Ok(())
}

impl fmt::Debug for VfsPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "VfsPath({:?})", self.0)
    }
}

impl fmt::Display for VfsPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for VfsPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Serialize for VfsPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for VfsPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

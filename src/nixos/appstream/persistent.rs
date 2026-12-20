use std::{
    collections::HashSet,
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
// Persist small local theme icons so removing their owning package does not remove the
// last known icon source from the next application launch.
const MAX_PERSISTED_ICON_DATA_URL_BYTES: usize = 512 * 1024;
const MAX_PERSISTED_ICON_CACHE_ENTRIES: usize = 512;
const MAX_PERSISTED_ICON_CACHE_BYTES: u64 = 32 * 1024 * 1024;
static PERSISTED_ICON_CACHE_WRITES: AtomicUsize = AtomicUsize::new(0);
static PERSISTED_ICON_CACHE_FILES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// Return the per-user cache directory, respecting XDG_CACHE_HOME when it is absolute.
pub(super) fn persistent_icon_cache_dir() -> Option<PathBuf> {
    let cache_home = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".cache"))
        })?;
    Some(cache_home.join("nixos-json-controller").join("icons"))
}

/// Hash a cache key into a filesystem-safe filename. The stored header prevents collisions
/// from ever returning an icon for a different package alias sequence.
pub(super) fn persisted_icon_cache_filename(key: &str) -> String {
    let hash = key
        .as_bytes()
        .iter()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
    format!("{hash:016x}.icon")
}

/// Accept only bounded image data URLs produced by the local icon reader.
pub(super) fn is_persistable_icon(icon: &str) -> bool {
    if icon.len() > MAX_PERSISTED_ICON_DATA_URL_BYTES {
        return false;
    }

    let Some((mime, payload)) = icon.split_once(',') else {
        return false;
    };
    if !matches!(
        mime,
        "data:image/png;base64" | "data:image/svg+xml;base64" | "data:image/jpeg;base64"
    ) {
        return false;
    }

    !payload.is_empty()
        && payload
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
}

/// Read a previously saved icon only when its key and image data are valid.
pub(super) fn read_persisted_icon_cache(root: &Path, key: &str) -> Option<String> {
    let path = root.join(persisted_icon_cache_filename(key));
    let metadata = fs::metadata(&path).ok()?;
    if metadata.len() > (MAX_PERSISTED_ICON_DATA_URL_BYTES + 8192) as u64 {
        return None;
    }

    let contents = fs::read_to_string(path).ok()?;
    let (stored_key, icon) = contents.split_once('\n')?;
    if stored_key != key || !is_persistable_icon(icon) {
        return None;
    }
    Some(icon.to_string())
}

/// Atomically persist a local icon once per key during the current icon-index generation.
pub(super) fn write_persisted_icon_cache(root: &Path, key: &str, icon: &str) {
    let written_files = PERSISTED_ICON_CACHE_FILES.get_or_init(|| Mutex::new(HashSet::new()));
    if !write_persisted_icon_cache_once(root, key, icon, written_files) {
        return;
    }

    // Avoid scanning the cache directory on every visible app; prune in small batches.
    if PERSISTED_ICON_CACHE_WRITES.fetch_add(1, Ordering::Relaxed) % 16 == 15 {
        if let Ok(mut written_files) = written_files.lock() {
            for removed_file in prune_persisted_icon_cache(root) {
                written_files.remove(&root.join(removed_file).to_string_lossy().into_owned());
            }
        }
    }
}

pub(super) fn reset_write_tracking() {
    clear_persisted_icon_cache_write_keys(
        PERSISTED_ICON_CACHE_FILES.get_or_init(|| Mutex::new(HashSet::new())),
    );
}

/// Clear write tracking after the local icon index is refreshed so changed icons can be saved.
pub(super) fn clear_persisted_icon_cache_write_keys(written_files: &Mutex<HashSet<String>>) {
    if let Ok(mut written_files) = written_files.lock() {
        written_files.clear();
    }
}

/// Write atomically unless this process has already saved the same cache filename.
/// The tracking lock covers the write, preventing concurrent searches from duplicating it.
pub(super) fn write_persisted_icon_cache_once(
    root: &Path,
    key: &str,
    icon: &str,
    written_files: &Mutex<HashSet<String>>,
) -> bool {
    if !is_persistable_icon(icon) {
        return false;
    }

    let file_name = persisted_icon_cache_filename(key);
    let path = root.join(&file_name);
    let tracking_key = path.to_string_lossy().into_owned();
    let Ok(mut written_files) = written_files.lock() else {
        return false;
    };
    if written_files.contains(&tracking_key) && path.is_file() {
        return false;
    }
    // Another process or a cache-cleanup task may remove the persisted file.
    // Drop stale tracking so the next successful lookup can recreate it.
    written_files.remove(&tracking_key);
    if fs::create_dir_all(root).is_err() {
        return false;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary_path = root.join(format!(".{file_name}.{}.{}.tmp", std::process::id(), nonce));
    let contents = format!("{key}\n{icon}");

    let write_result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
            .ok()?;
        file.write_all(contents.as_bytes()).ok()?;
        file.flush().ok()?;
        drop(file);
        fs::rename(&temporary_path, &path).ok()?;
        Some(())
    })();

    if write_result.is_none() {
        let _ = fs::remove_file(&temporary_path);
        return false;
    }

    written_files.insert(tracking_key);
    true
}

/// Keep the on-disk icon cache bounded by both entry count and total bytes.
pub(super) fn prune_persisted_icon_cache(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut files = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension().and_then(|extension| extension.to_str()) == Some("icon"))
                .then(|| {
                    let metadata = fs::metadata(&path).ok()?;
                    Some((
                        path,
                        metadata.len(),
                        metadata.modified().unwrap_or(UNIX_EPOCH),
                    ))
                })
                .flatten()
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|(_, _, modified)| *modified);

    let mut total_bytes = files.iter().map(|(_, size, _)| *size).sum::<u64>();
    let mut removed_files = Vec::new();
    while files.len() > MAX_PERSISTED_ICON_CACHE_ENTRIES
        || total_bytes > MAX_PERSISTED_ICON_CACHE_BYTES
    {
        if files.is_empty() {
            break;
        }
        let (path, size, _) = files.remove(0);
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string);
        if fs::remove_file(path).is_ok() {
            total_bytes = total_bytes.saturating_sub(size);
            if let Some(file_name) = file_name {
                removed_files.push(file_name);
            }
        }
    }
    removed_files
}

/// Build a stable on-disk key from the primary package identifier.
/// Additional aliases may be supplied by AppStream on normal searches, while the install event
/// only has the package identifier. The primary identifier is shared by both paths.
pub(super) fn persisted_icon_cache_key(candidates: &[&str]) -> String {
    let primary = candidates
        .first()
        .map(|candidate| candidate.trim().to_lowercase())
        .unwrap_or_default();
    format!("persisted|{}:{primary}", primary.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistence_limit_includes_the_data_header() {
        let mut icon = String::from("data:image/png;base64,");
        icon.push_str(&"A".repeat(MAX_PERSISTED_ICON_DATA_URL_BYTES - icon.len()));
        assert!(is_persistable_icon(&icon));
        icon.push('A');
        assert!(!is_persistable_icon(&icon));
    }
}

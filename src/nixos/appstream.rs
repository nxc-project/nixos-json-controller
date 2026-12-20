//! Resolve ordered candidates using metadata and theme snapshots. Keep memory
//! locks and refresh coordination here. Persistent storage owns disk limits and
//! write tracking, and never acquires an index lock.
mod metadata;
mod persistent;
mod theme;

use metadata::{icon_source_priority, load_index};
use persistent::{
    is_persistable_icon, persisted_icon_cache_key, persistent_icon_cache_dir,
    prune_persisted_icon_cache, read_persisted_icon_cache, write_persisted_icon_cache,
};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use theme::build_stock_icon_index;

static INDEX: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
static ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
static STOCK_ICON_INDEX: OnceLock<Mutex<HashMap<String, Vec<PathBuf>>>> = OnceLock::new();

/// Maximum number of icon URLs exposed per package without making search responses excessive.
const MAX_ICON_CANDIDATES: usize = 5;
const MAX_CACHED_ICON_CANDIDATES: usize = 2;
const MAX_APPSTREAM_STOCK_ICON_CANDIDATES: usize = 1;
/// Enable opt-in diagnostics for missing or invisible application icons.
pub(crate) fn icon_debug_enabled() -> bool {
    matches!(
        env::var("NXC_ICON_DEBUG").as_deref(),
        Ok("1" | "true" | "yes")
    )
}

fn debug_icon(message: impl std::fmt::Display) {
    if icon_debug_enabled() {
        eprintln!("[nxc-icon-debug] {message}");
    }
}

/// Resolve the first usable AppStream icon for the supplied package aliases.
pub fn icon_for_package(candidates: &[&str]) -> Option<String> {
    resolve_icon_candidates(candidates, 1).into_iter().next()
}

/// Return ordered AppStream and local icon-theme candidates for frontend fallback.
///
/// AppStream does not contain an entry for every installed desktop application.
/// After checking metadata-provided icons, also try package aliases directly in
/// the current icon theme so applications such as Firefox can still resolve an
/// installed desktop icon when the AppStream component is missing.
pub fn icon_candidates_for_package(candidates: &[&str]) -> Vec<String> {
    resolve_icon_candidates(candidates, MAX_ICON_CANDIDATES)
}

fn resolve_icon_candidates(candidates: &[&str], limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }

    // Prune the on-disk cache at most once per process, not once per package.
    static CACHE_PRUNED: OnceLock<()> = OnceLock::new();
    let cache_root = persistent_icon_cache_dir();
    if let Some(root) = cache_root.as_deref() {
        CACHE_PRUNED.get_or_init(|| {
            if root.is_dir() {
                prune_persisted_icon_cache(root);
            }
        });
    }

    // Lock indexes in AppStream -> stock order, matching refresh_local_icon_cache().
    let index = INDEX.get_or_init(|| Mutex::new(load_index()));
    let Ok(index) = index.lock() else {
        return Vec::new();
    };
    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let stock_index = STOCK_ICON_INDEX.get_or_init(|| Mutex::new(build_stock_icon_index()));
    let Ok(stock_index) = stock_index.lock() else {
        return Vec::new();
    };

    resolve_icon_candidates_from_index(
        candidates,
        limit,
        &index,
        &stock_index,
        cache,
        cache_root.as_deref(),
    )
}

/// Refresh the local icon index and in-memory lookup cache after a successful system change.
///
/// The icon index is intentionally cached during normal search to avoid repeated filesystem
/// scans. A package install/removal changes the available icon files, so the GUI should call
/// this after a rebuild has been verified.
pub fn refresh_local_icon_cache() {
    // Scan outside the locks so normal lookups are not blocked during filesystem traversal.
    let new_appstream_index = load_index();
    let new_stock_index = build_stock_icon_index();

    // Always acquire AppStream before the stock index; resolve_icon_candidates uses this order too.
    let appstream_index = INDEX.get_or_init(|| Mutex::new(HashMap::new()));
    let mut appstream_index = appstream_index
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let stock_index = STOCK_ICON_INDEX.get_or_init(|| Mutex::new(HashMap::new()));
    let mut stock_index = stock_index
        .lock()
        .unwrap_or_else(|error| error.into_inner());

    let cache = ICON_CACHE.get();
    refresh_icon_indexes_and_cache(
        &mut appstream_index,
        &mut stock_index,
        cache,
        new_appstream_index,
        new_stock_index,
    );
    persistent::reset_write_tracking();
}

/// Replace both local icon indexes and invalidate cached hits and misses as one refresh operation.
fn refresh_icon_indexes_and_cache(
    appstream_index: &mut HashMap<String, Vec<String>>,
    stock_index: &mut HashMap<String, Vec<PathBuf>>,
    cache: Option<&Mutex<HashMap<String, Option<String>>>>,
    new_appstream_index: HashMap<String, Vec<String>>,
    new_stock_index: HashMap<String, Vec<PathBuf>>,
) {
    *appstream_index = new_appstream_index;
    *stock_index = new_stock_index;
    if let Some(cache) = cache {
        if let Ok(mut cache) = cache.lock() {
            cache.clear();
        }
    }
}

/// Resolve local AppStream and theme icons while excluding remote URLs that cannot be inspected for blank content.
fn resolve_icon_candidates_from_index(
    candidates: &[&str],
    limit: usize,
    index: &HashMap<String, Vec<String>>,
    stock_index: &HashMap<String, Vec<PathBuf>>,
    cache: &Mutex<HashMap<String, Option<String>>>,
    cache_root: Option<&Path>,
) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }

    // Only return local assets. Remote AppStream URLs cannot be reliably checked for blank
    // content inside the WebView due to cross-origin canvas restrictions; an opaque blank
    // remote image can hide the generic icon behind it. The frontend uses Package as fallback.
    let mut entries_by_priority: [Vec<String>; 2] = [Vec::new(), Vec::new()];

    for candidate in candidates {
        let icon_entries = index
            .get(*candidate)
            .or_else(|| index.get(&candidate.to_lowercase()));

        let Some(icon_entries) = icon_entries else {
            continue;
        };

        for entry in icon_entries {
            let priority = icon_source_priority(entry) as usize;
            if priority < entries_by_priority.len()
                && !entries_by_priority[priority].contains(entry)
            {
                entries_by_priority[priority].push(entry.clone());
            }
        }
    }

    let mut resolved = Vec::new();

    // Keep multiple cached icons for recovery from empty or low-contrast assets.
    let mut cached_count = 0;
    for entry in &entries_by_priority[0] {
        if let Some(icon) = resolve_cached_entry(entry, cache) {
            if push_icon_candidate(&mut resolved, icon, limit) {
                cached_count += 1;
            }
        }
        if cached_count >= MAX_CACHED_ICON_CANDIDATES || resolved.len() >= limit {
            break;
        }
    }

    if resolved.len() >= limit {
        log_icon_resolution(candidates, &entries_by_priority, stock_index, &resolved);
        return resolved;
    }

    // AppStream-declared stock icons take precedence over guessed aliases.
    let mut appstream_stock_count = 0;
    let mut appstream_stock_icon_to_persist: Option<String> = None;
    for entry in &entries_by_priority[1] {
        // Use the already-held index snapshot to avoid re-locking STOCK_ICON_INDEX.
        // Cache these results so we only persist the icon when it is first resolved.
        let cached = cache
            .lock()
            .ok()
            .and_then(|icons| icons.get(entry).cloned());
        let icon = match cached {
            Some(icon) => icon,
            None => {
                let icon = load_icon_with_stock_index(entry, Some(stock_index));
                if let Ok(mut icons) = cache.lock() {
                    icons.insert(entry.clone(), icon.clone());
                }
                icon
            }
        };

        if entry.starts_with("stock|") && appstream_stock_icon_to_persist.is_none() {
            if let Some(icon) = icon.as_deref().filter(|icon| is_persistable_icon(icon)) {
                appstream_stock_icon_to_persist = Some(icon.to_string());
            }
        }

        if let Some(icon) = icon {
            if push_icon_candidate(&mut resolved, icon, limit) {
                appstream_stock_count += 1;
            }
        }
        if appstream_stock_count >= MAX_APPSTREAM_STOCK_ICON_CANDIDATES || resolved.len() >= limit {
            break;
        }
    }

    if resolved.len() >= limit {
        if let (Some(root), Some(icon)) = (cache_root, appstream_stock_icon_to_persist.as_deref()) {
            write_persisted_icon_cache(root, &persisted_icon_cache_key(candidates), icon);
        }
        log_icon_resolution(candidates, &entries_by_priority, stock_index, &resolved);
        return resolved;
    }

    // Reserve room for the system/profile icon matching the package name.
    if let Some(icon) =
        resolve_direct_stock_icon_with_cache_root(candidates, stock_index, cache, cache_root)
    {
        push_icon_candidate(&mut resolved, icon, limit);
    }

    // Preserve AppStream's higher priority when a direct alias also resolves to an icon.
    if let (Some(root), Some(icon)) = (cache_root, appstream_stock_icon_to_persist.as_deref()) {
        write_persisted_icon_cache(root, &persisted_icon_cache_key(candidates), icon);
    }

    log_icon_resolution(candidates, &entries_by_priority, stock_index, &resolved);
    resolved
}

/// Log counts and image data types without dumping large base64 icon contents.
fn log_icon_resolution(
    candidates: &[&str],
    appstream_entries: &[Vec<String>; 2],
    stock_index: &HashMap<String, Vec<PathBuf>>,
    resolved: &[String],
) {
    if !icon_debug_enabled() {
        return;
    }

    let aliases = stock_icon_aliases(candidates);
    let stock_matches = aliases
        .iter()
        .filter(|alias| stock_index.contains_key(*alias))
        .cloned()
        .collect::<Vec<_>>();
    let resolved_summary = resolved
        .iter()
        .map(|icon| {
            if let Some(data) = icon.strip_prefix("data:image/png;base64,") {
                format!("png({} chars)", data.len())
            } else if let Some(data) = icon.strip_prefix("data:image/svg+xml;base64,") {
                format!("svg({} chars)", data.len())
            } else if let Some(data) = icon.strip_prefix("data:image/jpeg;base64,") {
                format!("jpeg({} chars)", data.len())
            } else if icon.starts_with("data:") {
                "other-data-url".to_string()
            } else if icon.starts_with("http://") || icon.starts_with("https://") {
                "remote-url".to_string()
            } else {
                "unknown-source".to_string()
            }
        })
        .collect::<Vec<_>>();

    debug_icon(format!(
        "resolve aliases={candidates:?}; appstream_cached_entries={}; appstream_stock_entries={}; stock_index_alias_hits={stock_matches:?}; resolved_count={}; resolved={resolved_summary:?}",
        appstream_entries[0].len(),
        appstream_entries[1].len(),
        resolved.len(),
    ));
}

/// Resolve and cache an AppStream icon entry while avoiding a filesystem read on cache hits.
fn resolve_cached_entry(
    entry: &str,
    cache: &Mutex<HashMap<String, Option<String>>>,
) -> Option<String> {
    let cached = cache
        .lock()
        .ok()
        .and_then(|icons| icons.get(entry).cloned());

    if let Some(cached) = cached {
        return cached;
    }

    let icon = load_icon(entry);
    if let Ok(mut icons) = cache.lock() {
        icons.insert(entry.to_string(), icon.clone());
    }
    icon
}

/// Resolve the current theme icon first, then fall back to a previously persisted copy.
fn resolve_direct_stock_icon_with_cache_root(
    candidates: &[&str],
    index: &HashMap<String, Vec<PathBuf>>,
    cache: &Mutex<HashMap<String, Option<String>>>,
    cache_root: Option<&Path>,
) -> Option<String> {
    let key = direct_stock_cache_key(candidates);
    let cached = cache.lock().ok().and_then(|icons| icons.get(&key).cloned());

    if let Some(icon) = cached {
        return icon;
    }

    // The in-memory lookup key includes every alias, but persisted entries must survive callers
    // supplying different alias lists for the same package (e.g. the post-install GUI refresh).
    let persisted_key = persisted_icon_cache_key(candidates);
    // Prefer the currently installed theme asset (which may have been updated). Only use the
    // persisted copy when this alias no longer resolves, e.g. after uninstall or garbage collection.
    let local_icon = direct_stock_icon_from_index(candidates, index);
    let icon = match local_icon {
        Some(icon) => {
            if let Some(root) = cache_root {
                write_persisted_icon_cache(root, &persisted_key, &icon);
            }
            Some(icon)
        }
        None => cache_root.and_then(|root| read_persisted_icon_cache(root, &persisted_key)),
    };

    if let Ok(mut icons) = cache.lock() {
        icons.insert(key, icon.clone());
    }
    icon
}

/// Build a collision-resistant key for the original candidate sequence.
fn direct_stock_cache_key(candidates: &[&str]) -> String {
    let mut key = String::from("direct|");
    for candidate in candidates {
        use std::fmt::Write as _;
        // Length prefixes avoid collisions if an alias contains the separator.
        let _ = write!(key, "{}:{candidate}", candidate.len());
        key.push('|');
    }
    key
}

/// Look for stock icons using package IDs, ID leaves, and package names even without AppStream data.
fn stock_icon_aliases(candidates: &[&str]) -> Vec<String> {
    let mut aliases = Vec::new();

    for candidate in candidates {
        let leaf = candidate.rsplit('.').next().unwrap_or(candidate);
        for alias in [*candidate, leaf] {
            let alias = alias
                .strip_suffix(".desktop")
                .unwrap_or(alias)
                .to_lowercase();
            if !alias.is_empty() && !aliases.contains(&alias) {
                aliases.push(alias);
            }
        }
    }

    aliases
}

fn direct_stock_icon_from_index(
    candidates: &[&str],
    index: &HashMap<String, Vec<PathBuf>>,
) -> Option<String> {
    let aliases = stock_icon_aliases(candidates);

    aliases.iter().find_map(|alias| {
        index
            .get(alias)
            .and_then(|paths| paths.iter().find_map(|path| read_icon(path)))
    })
}

/// Add one unique candidate while respecting the response-size bound.
fn push_icon_candidate(icons: &mut Vec<String>, icon: String, limit: usize) -> bool {
    if icons.len() >= limit || icons.contains(&icon) {
        return false;
    }
    icons.push(icon);
    true
}

/// Load an AppStream icon from cached data, the system icon theme, or a remote URL.
fn load_icon(entry: &str) -> Option<String> {
    load_icon_with_stock_index(entry, None)
}

/// Resolve using a supplied stock-index snapshot when the caller already holds one.
/// This avoids re-locking the global index while resolving AppStream stock candidates.
fn load_icon_with_stock_index(
    entry: &str,
    stock_index: Option<&HashMap<String, Vec<PathBuf>>>,
) -> Option<String> {
    if let Some(url) = entry.strip_prefix("remote|") {
        return Some(url.to_string());
    }

    if let Some(icon_name) = entry.strip_prefix("stock|") {
        if let Some(index) = stock_index {
            return index
                .get(&icon_name.to_lowercase())
                .and_then(|paths| paths.iter().find_map(|path| read_icon(path)));
        }
        return load_stock_icon(icon_name);
    }

    let entry = entry.strip_prefix("cached|").unwrap_or(entry);
    let (root, icon_name) = entry.split_once('|')?;
    let root = Path::new(root);

    let mut names = vec![icon_name.to_string()];
    if let Some(name) = icon_name.strip_suffix(".desktop") {
        names.push(name.to_string());
    }

    // Prefer scalable/high-resolution assets so the App Store does not upscale
    // a small cached icon when a better source is already available.
    let preferred_sizes = [
        "scalable",
        "256x256",
        "128x128@2",
        "128x128",
        "96x96@2",
        "96x96",
        "64x64@2",
        "64x64",
        "48x48@2",
        "48x48",
    ];

    for size in preferred_sizes {
        for name in &names {
            if let Some(data_url) = read_icon(&root.join(size).join(name)) {
                return Some(data_url);
            }
        }
    }

    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        for name in &names {
            if let Some(data_url) = read_icon(&path.join(name)) {
                return Some(data_url);
            }
        }
    }

    None
}

/// Resolve stock icon names against icon themes available to the current user/system.
///
/// XDG data directories are included because profile-installed icon themes may live outside
/// `/run/current-system/sw`. Icon files are converted to data URLs so the web frontend does
/// not need direct filesystem access.
fn load_stock_icon(icon_name: &str) -> Option<String> {
    let index = STOCK_ICON_INDEX.get_or_init(|| Mutex::new(build_stock_icon_index()));
    let index = index.lock().ok()?;
    let paths = index.get(&icon_name.to_lowercase())?;

    paths.iter().find_map(|path| read_icon(path))
}

/// Read a supported local image and encode it as a data URL.
fn read_icon(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let mime = match path.extension().and_then(|extension| extension.to_str()) {
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        _ => return None,
    };

    Some(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = *chunk.get(1).unwrap_or(&0);
        let c = *chunk.get(2).unwrap_or(&0);

        output.push(TABLE[(a >> 2) as usize] as char);
        output.push(TABLE[(((a & 0x03) << 4) | (b >> 4)) as usize] as char);

        if chunk.len() > 1 {
            output.push(TABLE[(((b & 0x0f) << 2) | (c >> 6)) as usize] as char);
        } else {
            output.push('=');
        }

        if chunk.len() > 2 {
            output.push(TABLE[(c & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::metadata::{find_xml_from_roots, merge_icon_candidate, parse_index};
    use super::persistent::{
        clear_persisted_icon_cache_write_keys, persisted_icon_cache_filename,
        write_persisted_icon_cache_once,
    };
    use super::theme::build_stock_icon_index_from_roots;
    use super::*;
    use std::collections::HashSet;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Verifies each supported AppStream catalog layout is detected.
    #[test]
    fn discovers_swcatalog_and_app_info_layouts() {
        let temp =
            std::env::temp_dir().join(format!("nxc-appstream-path-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);

        let expected = [
            (
                "share/swcatalog/xml/nixos-unstable.xml.gz",
                "share/swcatalog/icons/nixos-unstable",
            ),
            (
                "share/app-info/xml/nixos-unstable-unfree.xml.gz",
                "share/app-info/icons/nixos-unstable-unfree",
            ),
            (
                "share/app-info/xmls/nixos-unstable.xml.gz",
                "share/app-info/icons/nixos-unstable",
            ),
        ];

        for (xml, _) in expected {
            let path = temp.join(xml);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"test catalog").unwrap();
        }

        let found = find_xml_from_roots(std::slice::from_ref(&temp));
        assert_eq!(found.len(), expected.len());

        for (xml, icons) in expected {
            assert!(found.contains(&(temp.join(xml), temp.join(icons),)));
        }

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn persists_each_icon_key_once_until_refresh_and_keeps_package_keys_separate() {
        let temp = std::env::temp_dir().join(format!(
            "nxc-persisted-icon-write-once-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        let written_files = Mutex::new(HashSet::new());
        let original_icon = "data:image/svg+xml;base64,PHN2Zy8+";
        let updated_icon = "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=";
        let package_one_key = "persisted|package-one";
        let package_two_key = "persisted|package-two";

        assert!(write_persisted_icon_cache_once(
            &temp,
            package_one_key,
            original_icon,
            &written_files,
        ));
        assert!(!write_persisted_icon_cache_once(
            &temp,
            package_one_key,
            updated_icon,
            &written_files,
        ));
        assert_eq!(
            read_persisted_icon_cache(&temp, package_one_key).as_deref(),
            Some(original_icon),
            "repeat lookups must not rewrite a package's cached icon"
        );

        assert!(write_persisted_icon_cache_once(
            &temp,
            package_two_key,
            original_icon,
            &written_files,
        ));
        assert_eq!(
            read_persisted_icon_cache(&temp, package_two_key).as_deref(),
            Some(original_icon),
            "the same stock icon must still be saved for a different package key"
        );

        clear_persisted_icon_cache_write_keys(&written_files);
        assert!(write_persisted_icon_cache_once(
            &temp,
            package_one_key,
            updated_icon,
            &written_files,
        ));
        assert_eq!(
            read_persisted_icon_cache(&temp, package_one_key).as_deref(),
            Some(updated_icon),
            "refreshing the icon index must permit saving an updated icon"
        );

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn recreates_persisted_icon_if_an_external_cleanup_removes_it() {
        let root = std::env::temp_dir().join(format!(
            "nxc-persisted-icon-external-delete-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let written_files = Mutex::new(HashSet::new());
        let key = "persisted|external-delete-test";
        let icon = "data:image/svg+xml;base64,PHN2Zy8+";
        let path = root.join(persisted_icon_cache_filename(key));

        assert!(write_persisted_icon_cache_once(
            &root,
            key,
            icon,
            &written_files
        ));
        assert!(path.is_file());
        fs::remove_file(&path).unwrap();

        assert!(
            write_persisted_icon_cache_once(&root, key, icon, &written_files),
            "a cache file removed externally must be recreated despite stale tracking"
        );
        assert_eq!(read_persisted_icon_cache(&root, key).as_deref(), Some(icon));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn direct_stock_cache_key_distinguishes_candidate_sequences() {
        assert_ne!(
            direct_stock_cache_key(&["firefox", "mozilla"]),
            direct_stock_cache_key(&["firefox|mozilla"])
        );
    }

    #[test]
    fn caches_negative_direct_stock_lookups() {
        let temp = std::env::temp_dir().join(format!(
            "nxc-direct-stock-cache-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();

        let empty_index = HashMap::new();
        let cache = Mutex::new(HashMap::new());
        assert!(
            resolve_direct_stock_icon_with_cache_root(&["firefox"], &empty_index, &cache, None)
                .is_none()
        );

        // Repeated searches reuse a cached miss instead of scanning the index again.
        let icon_path = temp.join("hicolor/scalable/apps/firefox.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><circle cx=\"1\" cy=\"1\" r=\"1\"/></svg>",
        )
        .unwrap();
        let populated_index = build_stock_icon_index_from_roots(std::slice::from_ref(&temp));
        assert!(
            resolve_direct_stock_icon_with_cache_root(
                &["firefox"],
                &populated_index,
                &cache,
                None,
            )
            .is_none()
        );

        let cached_key = direct_stock_cache_key(&["firefox"]);
        assert!(
            cache.lock().unwrap().contains_key(&cached_key),
            "negative lookups must be stored in the cache"
        );
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn resolves_stock_icon_by_package_alias_without_appstream_metadata() {
        let temp =
            std::env::temp_dir().join(format!("nxc-direct-stock-icon-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let icon_path = temp.join("hicolor/scalable/apps/firefox.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><circle cx=\"1\" cy=\"1\" r=\"1\"/></svg>",
        )
        .unwrap();

        let index = build_stock_icon_index_from_roots(std::slice::from_ref(&temp));
        let resolved = direct_stock_icon_from_index(&["org.mozilla.firefox", "firefox"], &index);

        assert!(resolved.unwrap().starts_with("data:image/svg+xml;base64,"));
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn keeps_icon_candidates_unique_and_within_limit() {
        let mut icons = Vec::new();
        push_icon_candidate(&mut icons, "first".to_string(), 2);
        push_icon_candidate(&mut icons, "first".to_string(), 2);
        push_icon_candidate(&mut icons, "second".to_string(), 2);
        push_icon_candidate(&mut icons, "third".to_string(), 2);

        assert_eq!(icons, vec!["first".to_string(), "second".to_string()]);
    }

    #[test]
    fn parses_multiple_cached_icons_and_aliases() {
        let xml = r#"
            <component type="desktop-application">
              <id>org.mozilla.Firefox</id>
              <pkgname>firefox</pkgname>
              <launchable type="desktop-id">firefox.desktop</launchable>
              <icon type="cached">org.mozilla.firefox-64.png</icon>
              <icon type="cached">org.mozilla.firefox-128.png</icon>
            </component>
        "#;

        let index = parse_index(xml);
        let expected = vec![
            "org.mozilla.firefox-64.png".to_string(),
            "org.mozilla.firefox-128.png".to_string(),
        ];
        assert_eq!(index.get("firefox"), Some(&expected));
        assert_eq!(index.get("org.mozilla.Firefox"), Some(&expected));
        assert_eq!(index.get("org.mozilla.firefox"), Some(&expected));
    }

    #[test]
    fn merges_cached_icons_before_remote_icons_across_components() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="remote">https://example.com/remote.png</icon>
            </component>
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="cached">example.png</icon>
            </component>
        "#;

        let index = parse_index(xml);
        assert_eq!(
            index.get("example"),
            Some(&vec![
                "example.png".to_string(),
                "remote|https://example.com/remote.png".to_string()
            ])
        );
    }

    #[test]
    fn merge_icon_candidate_keeps_cached_first() {
        let mut entries = vec!["remote|https://example.com/remote.png".to_string()];

        merge_icon_candidate(&mut entries, "cached|/icons|example.png".to_string());

        assert_eq!(
            entries,
            vec![
                "cached|/icons|example.png".to_string(),
                "remote|https://example.com/remote.png".to_string()
            ]
        );
    }

    #[test]
    fn parses_stock_icons_and_keeps_cached_first_remote_last() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="remote">https://example.com/remote.png</icon>
              <icon type="stock">applications-internet</icon>
              <icon type="cached">example.png</icon>
            </component>
        "#;

        let index = parse_index(xml);
        assert_eq!(
            index.get("example"),
            Some(&vec![
                "example.png".to_string(),
                "stock|applications-internet".to_string(),
                "remote|https://example.com/remote.png".to_string()
            ])
        );
    }

    #[test]
    fn merge_icon_candidate_keeps_stock_between_cached_and_remote() {
        let mut entries = vec![
            "remote|https://example.com/remote.png".to_string(),
            "stock|applications-internet".to_string(),
        ];

        merge_icon_candidate(&mut entries, "cached|/icons|example.png".to_string());

        assert_eq!(
            entries,
            vec![
                "cached|/icons|example.png".to_string(),
                "stock|applications-internet".to_string(),
                "remote|https://example.com/remote.png".to_string()
            ]
        );
    }

    #[test]
    fn does_not_expose_unvalidated_remote_only_icons() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example-remote-only</pkgname>
              <icon type="remote">https://example.com/blank.png</icon>
            </component>
        "#;
        let index = parse_index(xml);
        let empty_stock_index: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let cache = Mutex::new(HashMap::new());

        let resolved = resolve_icon_candidates_from_index(
            &["example-remote-only"],
            MAX_ICON_CANDIDATES,
            &index,
            &empty_stock_index,
            &cache,
            None,
        );

        assert!(resolved.is_empty());
    }

    #[test]
    fn resolves_stock_icons_from_icon_theme_roots() {
        let temp = std::env::temp_dir().join(format!("nxc-stock-icon-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let icon_path = temp.join("hicolor/scalable/apps/example-stock.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();

        let index = build_stock_icon_index_from_roots(std::slice::from_ref(&temp));
        let resolved = index
            .get("example-stock")
            .and_then(|paths| paths.iter().find_map(|path| read_icon(path)));

        assert!(resolved.unwrap().starts_with("data:image/svg+xml;base64,"));
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn parses_absolute_remote_icons() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="remote">https://example.com/icon.png</icon>
            </component>
        "#;

        let index = parse_index(xml);
        assert_eq!(
            index.get("example"),
            Some(&vec!["remote|https://example.com/icon.png".to_string()])
        );
    }

    #[test]
    fn prefers_cached_icon_when_remote_comes_first() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="remote">https://example.com/remote.png</icon>
              <icon type="cached">example.png</icon>
            </component>
        "#;

        let index = parse_index(xml);
        assert_eq!(
            index.get("example"),
            Some(&vec![
                "example.png".to_string(),
                "remote|https://example.com/remote.png".to_string()
            ])
        );
    }

    #[test]
    fn prefers_cached_icon_when_remote_comes_after_cached() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="cached">example.png</icon>
              <icon type="remote">https://example.com/remote.png</icon>
            </component>
        "#;

        let index = parse_index(xml);
        assert_eq!(
            index.get("example"),
            Some(&vec![
                "example.png".to_string(),
                "remote|https://example.com/remote.png".to_string()
            ])
        );
    }

    #[test]
    fn falls_back_to_remote_when_cached_icon_is_missing() {
        let temp = std::env::temp_dir().join(format!(
            "nxc-appstream-fallback-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("64x64")).unwrap();

        let cached = format!("cached|{}|missing.png", temp.display());
        let remote = "remote|https://example.com/icon.png";
        assert!(
            load_icon(&cached).is_none(),
            "missing cached icon must fall back to the next source"
        );
        assert_eq!(
            load_icon(remote),
            Some("https://example.com/icon.png".to_string())
        );

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn decodes_remote_icon_xml_entities() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="remote">https://example.com/icon.png?a=1&amp;b=2</icon>
            </component>
        "#;

        let index = parse_index(xml);
        assert_eq!(
            index.get("example"),
            Some(&vec![
                "remote|https://example.com/icon.png?a=1&b=2".to_string()
            ])
        );
    }

    #[test]
    fn ignores_relative_remote_icons() {
        let xml = r#"
            <component type="desktop-application">
              <pkgname>example</pkgname>
              <icon type="remote">icons/example.png</icon>
            </component>
        "#;

        assert!(parse_index(xml).is_empty());
    }

    #[test]
    fn resolves_unusual_cached_icon_size() {
        let temp = std::env::temp_dir().join(format!("nxc-appstream-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("72x72")).unwrap();
        fs::write(temp.join("72x72").join("example.png"), b"png").unwrap();

        let icon = load_icon(&format!("{}|example.png", temp.display()));
        assert!(icon.is_some());

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn loads_appstream_stock_icon_from_the_existing_index_snapshot() {
        let root = std::env::temp_dir().join(format!(
            "nxc-appstream-stock-icon-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let icon_path = root.join("applications-internet.svg");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            &icon_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();

        let index = HashMap::from([("applications-internet".to_string(), vec![icon_path])]);
        let icon = load_icon_with_stock_index("stock|applications-internet", Some(&index));

        assert!(
            icon.is_some(),
            "stock icon should resolve from the supplied snapshot"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn refreshes_negative_icon_lookup_after_package_install() {
        let root = std::env::temp_dir().join(format!(
            "nxc-refresh-icon-index-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let icon_path = root.join("hicolor/scalable/apps/firefox.svg");
        let empty_index = HashMap::new();
        let cache = Mutex::new(HashMap::new());

        assert!(
            resolve_direct_stock_icon_with_cache_root(&["firefox"], &empty_index, &cache, None)
                .is_none()
        );

        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();
        let installed_index = build_stock_icon_index_from_roots(std::slice::from_ref(&root));
        let mut active_appstream_index = HashMap::new();
        let mut active_stock_index = empty_index;
        refresh_icon_indexes_and_cache(
            &mut active_appstream_index,
            &mut active_stock_index,
            Some(&cache),
            HashMap::new(),
            installed_index,
        );

        assert!(
            resolve_direct_stock_icon_with_cache_root(
                &["firefox"],
                &active_stock_index,
                &cache,
                None,
            )
            .is_some(),
            "refresh must invalidate the cached miss and discover the newly installed icon"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn refreshes_appstream_stock_candidates_after_catalog_changes() {
        let root = std::env::temp_dir().join(format!(
            "nxc-refresh-appstream-index-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let icon_path = root.join("hicolor/scalable/apps/vendor-selected-name.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();

        let package_id = "com.example.special-editor";
        let stock_icon_name = "vendor-selected-name";
        let mut appstream_index = HashMap::new();
        let mut stock_index = HashMap::new();
        let cache = Mutex::new(HashMap::from([(format!("stock|{stock_icon_name}"), None)]));
        let appstream_after_install = HashMap::from([(
            package_id.to_string(),
            vec![format!("stock|{stock_icon_name}")],
        )]);
        let stock_after_install = build_stock_icon_index_from_roots(std::slice::from_ref(&root));

        refresh_icon_indexes_and_cache(
            &mut appstream_index,
            &mut stock_index,
            Some(&cache),
            appstream_after_install,
            stock_after_install,
        );

        let resolved = resolve_icon_candidates_from_index(
            &[package_id],
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &stock_index,
            &cache,
            None,
        );
        assert!(
            resolved
                .first()
                .is_some_and(|icon| icon.starts_with("data:image/svg+xml;base64,")),
            "refresh must load newly available AppStream stock aliases and clear stale negative entries"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn resolves_stock_icon_by_display_name_alias() {
        let root = std::env::temp_dir().join(format!(
            "nxc-display-name-icon-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let icon_path = root.join("display-name.svg");
        fs::write(
            &icon_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();
        let index = HashMap::from([("editor pro".to_string(), vec![icon_path])]);

        assert!(
            direct_stock_icon_from_index(&["com.example.editor"], &index).is_none(),
            "the package ID alone does not match this icon"
        );
        assert!(
            direct_stock_icon_from_index(&["com.example.editor", "Editor Pro"], &index).is_some(),
            "the display-name alias should resolve the icon"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn keeps_a_local_app_icon_after_its_source_file_is_removed() {
        let root = std::env::temp_dir().join(format!(
            "nxc-persisted-icon-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let icon_root = root.join("system-icons");
        let cache_root = root.join("cache");
        let icon_path = icon_root.join("hicolor/scalable/apps/firefox.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><circle cx=\"1\" cy=\"1\" r=\"1\"/></svg>",
        )
        .unwrap();

        let index = build_stock_icon_index_from_roots(std::slice::from_ref(&icon_root));
        let first_cache = Mutex::new(HashMap::new());
        let first = resolve_direct_stock_icon_with_cache_root(
            &["firefox"],
            &index,
            &first_cache,
            Some(&cache_root),
        )
        .expect("the installed package icon resolves");

        fs::remove_file(&icon_path).unwrap();

        // Simulate a fresh process: no in-memory result and no source file remain.
        let empty_index = HashMap::new();
        let fresh_cache = Mutex::new(HashMap::new());
        let restored = resolve_direct_stock_icon_with_cache_root(
            &["firefox", "firefox", "Firefox"],
            &empty_index,
            &fresh_cache,
            Some(&cache_root),
        )
        .expect("the persisted icon survives source removal and a different alias list");

        assert_eq!(restored, first);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn persists_appstream_stock_icon_when_name_differs_from_package_aliases() {
        let root = std::env::temp_dir().join(format!(
            "nxc-appstream-stock-persist-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let icon_root = root.join("system-icons");
        let cache_root = root.join("cache");
        let icon_path = icon_root.join("hicolor/scalable/apps/custom-brand-name.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();

        let candidates = ["com.example.editor"];
        let appstream_index = HashMap::from([(
            candidates[0].to_string(),
            vec!["stock|custom-brand-name".to_string()],
        )]);
        let stock_index = build_stock_icon_index_from_roots(std::slice::from_ref(&icon_root));
        let cache = Mutex::new(HashMap::new());
        let original = resolve_icon_candidates_from_index(
            &candidates,
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &stock_index,
            &cache,
            Some(&cache_root),
        )
        .into_iter()
        .next()
        .expect("AppStream stock icon resolves");

        fs::remove_file(&icon_path).unwrap();

        // Simulate a new process: no memory cache remains and the stock source is gone.
        let empty_stock_index = HashMap::new();
        let fresh_cache = Mutex::new(HashMap::new());
        let restored = resolve_icon_candidates_from_index(
            &candidates,
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &empty_stock_index,
            &fresh_cache,
            Some(&cache_root),
        )
        .into_iter()
        .next()
        .expect("the AppStream stock icon is restored from the package-keyed cache");

        assert_eq!(restored, original);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn persists_shared_appstream_stock_icon_for_each_package() {
        let root = std::env::temp_dir().join(format!(
            "nxc-shared-appstream-stock-persist-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let icon_root = root.join("system-icons");
        let cache_root = root.join("cache");
        let icon_path = icon_root.join("hicolor/scalable/apps/shared-brand-icon.svg");
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
        fs::write(
            &icon_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();

        let first_package = ["com.example.editor-one"];
        let second_package = ["com.example.editor-two"];
        let shared_entry = vec!["stock|shared-brand-icon".to_string()];
        let appstream_index = HashMap::from([
            (first_package[0].to_string(), shared_entry.clone()),
            (second_package[0].to_string(), shared_entry),
        ]);
        let stock_index = build_stock_icon_index_from_roots(std::slice::from_ref(&icon_root));
        let shared_cache = Mutex::new(HashMap::new());

        let first_icon = resolve_icon_candidates_from_index(
            &first_package,
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &stock_index,
            &shared_cache,
            Some(&cache_root),
        )
        .into_iter()
        .next()
        .expect("the first package resolves the shared stock icon");
        let second_icon = resolve_icon_candidates_from_index(
            &second_package,
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &stock_index,
            &shared_cache,
            Some(&cache_root),
        )
        .into_iter()
        .next()
        .expect("the second package reuses the cached stock icon");

        assert_eq!(first_icon, second_icon);
        assert!(
            read_persisted_icon_cache(&cache_root, &persisted_icon_cache_key(&first_package),)
                .is_some(),
            "the first package has its own persisted cache entry"
        );
        assert!(
            read_persisted_icon_cache(&cache_root, &persisted_icon_cache_key(&second_package),)
                .is_some(),
            "a cache hit must also persist the second package's icon entry"
        );

        fs::remove_file(&icon_path).unwrap();

        // Simulate a new process after the shared source has disappeared.
        let empty_stock_index = HashMap::new();
        let fresh_cache = Mutex::new(HashMap::new());
        let restored_first = resolve_icon_candidates_from_index(
            &first_package,
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &empty_stock_index,
            &fresh_cache,
            Some(&cache_root),
        )
        .into_iter()
        .next()
        .expect("the first package restores its persisted icon");
        let restored_second = resolve_icon_candidates_from_index(
            &second_package,
            MAX_ICON_CANDIDATES,
            &appstream_index,
            &empty_stock_index,
            &fresh_cache,
            Some(&cache_root),
        )
        .into_iter()
        .next()
        .expect("the second package restores its persisted icon");

        assert_eq!(restored_first, first_icon);
        assert_eq!(restored_second, second_icon);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn persisted_icon_cache_key_is_stable_when_extra_aliases_are_added() {
        assert_eq!(
            persisted_icon_cache_key(&["firefox"]),
            persisted_icon_cache_key(&["firefox", "firefox", "Firefox"]),
        );
    }

    #[test]
    fn persisted_icon_cache_rejects_invalid_data_and_key_mismatches() {
        let root = std::env::temp_dir().join(format!(
            "nxc-persisted-icon-validation-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let key = persisted_icon_cache_key(&["firefox"]);
        let path = root.join(persisted_icon_cache_filename(&key));
        fs::write(&path, format!("{key}\ndata:text/html;base64,PHNjcmlwdD4=")).unwrap();
        assert!(read_persisted_icon_cache(&root, &key).is_none());

        fs::write(&path, "direct|6:chrome|\ndata:image/png;base64,aGVsbG8=").unwrap();
        assert!(read_persisted_icon_cache(&root, &key).is_none());

        let _ = fs::remove_dir_all(root);
    }
}

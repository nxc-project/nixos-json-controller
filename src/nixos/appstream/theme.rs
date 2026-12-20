use super::{debug_icon, icon_debug_enabled};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};
pub(super) fn build_stock_icon_index() -> HashMap<String, Vec<PathBuf>> {
    build_stock_icon_index_from_roots(&stock_icon_roots())
}

pub(super) fn build_stock_icon_index_from_roots(
    roots: &[PathBuf],
) -> HashMap<String, Vec<PathBuf>> {
    let mut index: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut visited = HashSet::new();

    for root in roots {
        index_stock_icon_dir(root, &mut index, &mut visited, 0);
    }

    for paths in index.values_mut() {
        paths.sort_by_key(|path| (stock_icon_path_priority(path), path.clone()));
    }

    let file_count = index.values().map(Vec::len).sum::<usize>();
    debug_icon(format!(
        "icon theme index: roots={}, icon_names={}, files={file_count}",
        roots.len(),
        index.len()
    ));
    if icon_debug_enabled() {
        for root in roots {
            debug_icon(format!(
                "icon theme root={} exists={}",
                root.display(),
                root.is_dir()
            ));
        }
    }
    index
}

fn stock_icon_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();

    if let Ok(data_dirs) = env::var("XDG_DATA_DIRS") {
        for data_dir in data_dirs.split(':').filter(|value| !value.is_empty()) {
            let data_dir = PathBuf::from(data_dir);
            roots.push(data_dir.join("icons"));
            roots.push(data_dir.join("pixmaps"));
        }
    }

    if let Ok(home) = env::var("HOME") {
        let home = PathBuf::from(home);
        roots.extend([
            home.join(".local/share/icons"),
            home.join(".icons"),
            home.join(".local/share/pixmaps"),
            home.join(".nix-profile/share/icons"),
            home.join(".nix-profile/share/pixmaps"),
        ]);
    }

    roots.extend([
        PathBuf::from("/run/current-system/sw/share/icons"),
        PathBuf::from("/run/current-system/sw/share/pixmaps"),
        PathBuf::from("/usr/share/icons"),
        PathBuf::from("/usr/share/pixmaps"),
        PathBuf::from("/usr/local/share/icons"),
        PathBuf::from("/usr/local/share/pixmaps"),
    ]);

    let mut seen = HashSet::new();
    roots
        .into_iter()
        .filter(|root| root.is_dir())
        .filter(|root| {
            let identity = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            seen.insert(identity)
        })
        .collect()
}

fn index_stock_icon_dir(
    directory: &Path,
    index: &mut HashMap<String, Vec<PathBuf>>,
    visited: &mut HashSet<PathBuf>,
    depth: usize,
) {
    // Icon theme directories are shallow; cap traversal and guard against symlink cycles.
    if depth > 12 {
        return;
    }

    let Ok(metadata) = fs::metadata(directory) else {
        return;
    };
    if !metadata.is_dir() {
        return;
    }

    let identity = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    if !visited.insert(identity) {
        return;
    }

    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            index_stock_icon_dir(&path, index, visited, depth + 1);
            continue;
        }

        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            continue;
        };
        if !matches!(
            extension.to_ascii_lowercase().as_str(),
            "png" | "svg" | "jpg" | "jpeg"
        ) {
            continue;
        }

        let Some(name) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        index.entry(name.to_lowercase()).or_default().push(path);
    }
}

fn stock_icon_path_priority(path: &Path) -> (u8, u8) {
    let normalized = path.to_string_lossy().to_lowercase();
    let size_priority = if normalized.contains("/scalable/") {
        0
    } else if normalized.contains("/256x256/") || normalized.contains("/256x256@2/") {
        1
    } else if normalized.contains("/128x128/") || normalized.contains("/128x128@2/") {
        2
    } else if normalized.contains("/96x96/") || normalized.contains("/96x96@2/") {
        3
    } else if normalized.contains("/64x64/") || normalized.contains("/64x64@2/") {
        4
    } else if normalized.contains("/48x48/") || normalized.contains("/48x48@2/") {
        5
    } else {
        6
    };

    let category_priority = if normalized.contains("/apps/") {
        0
    } else if normalized.contains("/mimetypes/") {
        1
    } else {
        2
    };

    (size_priority, category_priority)
}

use super::debug_icon;
use std::{
    collections::{HashMap, HashSet},
    env,
    path::PathBuf,
    process::Command,
};
/// Load AppStream component aliases and retain every icon candidate for fallback resolution.
pub(super) fn load_index() -> HashMap<String, Vec<String>> {
    let mut index: HashMap<String, Vec<String>> = HashMap::new();
    let catalogs = find_xml();
    let catalog_count = catalogs.len();

    debug_icon(format!(
        "NXC_APPSTREAM_DATA={:?}; found_catalogs={}",
        env::var("NXC_APPSTREAM_DATA").ok(),
        catalogs.len()
    ));
    for (xml_path, icon_root) in &catalogs {
        debug_icon(format!(
            "catalog={} exists={}; icon_root={} exists={}",
            xml_path.display(),
            xml_path.is_file(),
            icon_root.display(),
            icon_root.is_dir()
        ));
    }

    for (xml_path, icon_root) in catalogs {
        let Ok(output) = Command::new("gzip").args(["-dc"]).arg(&xml_path).output() else {
            eprintln!(
                "failed to start gzip for AppStream data {}",
                xml_path.display()
            );
            continue;
        };

        if !output.status.success() {
            eprintln!(
                "failed to decompress AppStream data {}: status={}, stderr={}",
                xml_path.display(),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
            continue;
        }

        for (package, icons) in parse_index(&String::from_utf8_lossy(&output.stdout)) {
            let entries = index.entry(package).or_default();
            for icon in icons {
                let source = if icon.starts_with("remote|") || icon.starts_with("stock|") {
                    icon.clone()
                } else {
                    format!("cached|{}|{}", icon_root.display(), icon)
                };
                merge_icon_candidate(entries, source);
            }
        }
    }

    let aliases = index.len();
    let candidates = index.values().map(Vec::len).sum::<usize>();
    let cached = index
        .values()
        .flatten()
        .filter(|entry| entry.starts_with("cached|"))
        .count();
    let stock = index
        .values()
        .flatten()
        .filter(|entry| entry.starts_with("stock|"))
        .count();
    let remote = index
        .values()
        .flatten()
        .filter(|entry| entry.starts_with("remote|"))
        .count();

    debug_icon(format!(
        "AppStream index loaded: catalogs={catalog_count}, aliases={aliases}, entries={candidates} (cached={cached}, stock={stock}, remote={remote})"
    ));
    index
}

/// Finds AppStream catalog files from system, profile, and XDG data roots.
fn find_xml() -> Vec<(PathBuf, PathBuf)> {
    let mut roots = Vec::new();

    if let Ok(root) = env::var("NXC_APPSTREAM_DATA") {
        roots.push(PathBuf::from(root));
    }

    roots.extend([
        PathBuf::from("/run/current-system/sw"),
        PathBuf::from("/usr"),
        PathBuf::from("/usr/local"),
    ]);

    // Nix profiles and XDG data directories may hold AppStream metadata
    // without it being linked into the system profile.
    if let Ok(home) = env::var("HOME") {
        let home = PathBuf::from(home);
        roots.extend([
            home.join(".nix-profile"),
            home.join(".local"),
            home.join(".local/state/nix/profiles/profile"),
        ]);
    }

    if let Ok(data_dirs) = env::var("XDG_DATA_DIRS") {
        for data_dir in data_dirs.split(':').filter(|value| !value.is_empty()) {
            let data_dir = PathBuf::from(data_dir);
            if data_dir.file_name().and_then(|name| name.to_str()) == Some("share") {
                if let Some(prefix) = data_dir.parent() {
                    roots.push(prefix.to_path_buf());
                }
            }
        }
    }

    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        let data_home = PathBuf::from(data_home);
        if data_home.file_name().and_then(|name| name.to_str()) == Some("share") {
            if let Some(prefix) = data_home.parent() {
                roots.push(prefix.to_path_buf());
            }
        }
    }

    let mut seen = HashSet::new();
    roots.retain(|root| seen.insert(root.clone()));

    let catalogs = find_xml_from_roots(&roots);
    debug_icon(format!(
        "catalog search roots={} (NXC_APPSTREAM_DATA first), matches={}",
        roots.len(),
        catalogs.len()
    ));
    catalogs
}

/// Discover AppStream catalogs from both the freedesktop swcatalog layout and
/// the app-info layouts used by AppStream data packages.
pub(super) fn find_xml_from_roots(roots: &[PathBuf]) -> Vec<(PathBuf, PathBuf)> {
    let layouts = [
        ("share/swcatalog/xml", "share/swcatalog/icons"),
        ("share/app-info/xml", "share/app-info/icons"),
        ("share/app-info/xmls", "share/app-info/icons"),
    ];

    roots
        .iter()
        .flat_map(|root| {
            layouts.into_iter().flat_map(move |(xml_dir, icon_dir)| {
                ["nixos-unstable", "nixos-unstable-unfree"]
                    .into_iter()
                    .filter_map(move |section| {
                        let xml = root.join(xml_dir).join(format!("{section}.xml.gz"));
                        let icons = root.join(icon_dir).join(section);
                        xml.is_file().then_some((xml, icons))
                    })
            })
        })
        .collect()
}

/// Merge icon candidates in order: cached/local file, stock theme icon, then remote URL.
pub(super) fn merge_icon_candidate(entries: &mut Vec<String>, candidate: String) {
    if entries.contains(&candidate) {
        return;
    }

    entries.push(candidate);
    entries.sort_by_key(|entry| icon_source_priority(entry));
}

pub(super) fn icon_source_priority(entry: &str) -> u8 {
    if entry.starts_with("remote|") {
        2
    } else if entry.starts_with("stock|") {
        1
    } else {
        0
    }
}

/// Parse AppStream components into package aliases and ordered icon candidates.
pub(super) fn parse_index(xml: &str) -> HashMap<String, Vec<String>> {
    let mut index: HashMap<String, Vec<String>> = HashMap::new();
    let mut offset = 0;

    while let Some(start) = xml[offset..].find("<component ") {
        let start = offset + start;
        let Some(end_rel) = xml[start..].find("</component>") else {
            break;
        };
        let end = start + end_rel + "</component>".len();
        let component = &xml[start..end];

        let icons = icon_sources(component);
        if icons.is_empty() {
            offset = end;
            continue;
        }

        let mut packages = Vec::new();

        if let Some(pkgname) = element_text(component, "pkgname") {
            packages.extend(pkgname.split_whitespace().map(str::to_string));
        }

        if let Some(id) = element_text(component, "id") {
            packages.push(id.clone());
            if let Some(leaf) = id.rsplit('.').next() {
                packages.push(leaf.to_string());
            }
        }

        for launchable in element_texts(component, "launchable") {
            if let Some(desktop_id) = launchable.strip_suffix(".desktop") {
                packages.push(desktop_id.to_string());
            }
        }

        for package in packages {
            let aliases = [package.clone(), package.to_lowercase()];
            for alias in aliases {
                let entries = index.entry(alias).or_default();
                for icon in &icons {
                    merge_icon_candidate(entries, icon.clone());
                }
            }
        }

        offset = end;
    }

    index
}

/// Extract cached, stock-theme, and absolute remote icon references from one AppStream component.
fn icon_sources(input: &str) -> Vec<String> {
    let mut cached_icons = Vec::new();
    let mut stock_icons = Vec::new();
    let mut remote_icons = Vec::new();
    let mut offset = 0;

    while let Some(relative_start) = input[offset..].find("<icon") {
        let start = offset + relative_start;
        let Some(tag_end_rel) = input[start..].find('>') else {
            break;
        };
        let tag_end = start + tag_end_rel;
        let tag = &input[start..=tag_end];

        if tag.starts_with("<icon ") || tag.starts_with("<icon>") {
            let icon_type = element_attribute(tag, "icon", "type");
            let content_start = tag_end + 1;
            if let Some(close_rel) = input[content_start..].find("</icon>") {
                let value = input[content_start..content_start + close_rel].trim();
                if !value.is_empty() {
                    let value = decode_xml_entities(value);
                    match icon_type.as_deref() {
                        Some("cached") | None => cached_icons.push(value),
                        Some("stock") => stock_icons.push(format!("stock|{value}")),
                        Some("remote")
                            if value.starts_with("https://") || value.starts_with("http://") =>
                        {
                            remote_icons.push(format!("remote|{value}"));
                        }
                        _ => {}
                    }
                }
                offset = content_start + close_rel + "</icon>".len();
                continue;
            }
        }

        offset = tag_end + 1;
    }

    cached_icons.extend(stock_icons);
    cached_icons.extend(remote_icons);
    cached_icons
}

/// Decode the XML entities that can occur in AppStream text nodes.
fn decode_xml_entities(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Return the first non-empty text value for an XML element name.
fn element_text(input: &str, element: &str) -> Option<String> {
    element_texts(input, element).into_iter().next()
}

/// Return all non-empty text values for an XML element name.
fn element_texts(input: &str, element: &str) -> Vec<String> {
    let open = format!("<{element}");
    let close = format!("</{element}>");
    let mut values = Vec::new();
    let mut offset = 0;

    while let Some(relative_start) = input[offset..].find(&open) {
        let start = offset + relative_start;
        let Some(content_start_rel) = input[start..].find('>') else {
            break;
        };
        let content_start = start + content_start_rel + 1;
        let Some(content_end_rel) = input[content_start..].find(&close) else {
            break;
        };
        let content_end = content_start + content_end_rel;
        let value = input[content_start..content_end].trim();
        if !value.is_empty() {
            values.push(value.to_string());
        }
        offset = content_end + close.len();
    }

    values
}

/// Read a quoted attribute from the first matching XML start tag.
fn element_attribute(input: &str, element: &str, attribute: &str) -> Option<String> {
    let open = format!("<{element}");
    let start = input.find(&open)?;
    let tag_end = input[start..].find('>')? + start;
    let tag = &input[start..tag_end];
    let marker = format!("{attribute}=\"");
    let value_start = tag.find(&marker)? + marker.len();
    let value_end = tag[value_start..].find('"')? + value_start;
    Some(tag[value_start..value_end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_component_cannot_supply_an_alias() {
        assert!(parse_index(r#"<component type="desktop-application"><pkgname>partial</pkgname><icon type="stock">partial</icon>"#).is_empty());
    }
}

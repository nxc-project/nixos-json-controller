//! Capture index entries independently of worktree backups.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone)]
pub struct StagedFile {
    pub path: PathBuf,
    pub previous_index: Option<String>,
}

/// Stage only files newly created by NXC so Git-backed flakes can see them during evaluation.
pub fn stage_new_file(flake_root: &Path, path: &Path) -> Result<Option<StagedFile>, String> {
    let output = match Command::new("git")
        .args([
            "-C",
            flake_root.to_string_lossy().as_ref(),
            "rev-parse",
            "--is-inside-work-tree",
        ])
        .output()
    {
        Ok(output) => output,
        Err(_) => return Ok(None),
    };

    if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != "true" {
        return Ok(None);
    }

    let canonical_root = fs::canonicalize(flake_root).map_err(|error| {
        format!(
            "failed to resolve flake root {}: {}",
            flake_root.display(),
            error
        )
    })?;
    let canonical_path = fs::canonicalize(path)
        .map_err(|error| format!("failed to resolve new file {}: {}", path.display(), error))?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(format!(
            "refusing to stage {}: resolved path {} is outside flake root {}",
            path.display(),
            canonical_path.display(),
            canonical_root.display()
        ));
    }
    let relative = canonical_path
        .strip_prefix(&canonical_root)
        .map_err(|error| {
            format!(
                "failed to determine Git path for {}: {}",
                canonical_path.display(),
                error
            )
        })?
        .to_path_buf();

    let index_state = Command::new("git")
        .args([
            "-C",
            flake_root.to_string_lossy().as_ref(),
            "ls-files",
            "--stage",
            "--",
        ])
        .arg(&relative)
        .output()
        .map_err(|e| format!("failed to inspect Git index for {}: {}", path.display(), e))?;

    if !index_state.status.success() {
        return Err(format!(
            "failed to inspect Git index for {}",
            path.display()
        ));
    }

    let previous_index = String::from_utf8_lossy(&index_state.stdout)
        .trim()
        .to_string();
    let previous_index = (!previous_index.is_empty()).then_some(previous_index);

    let staged = StagedFile {
        path: canonical_path,
        previous_index,
    };

    match Command::new("git")
        .args(["-C", flake_root.to_string_lossy().as_ref(), "add", "--"])
        .arg(&relative)
        .status()
    {
        Ok(status) if status.success() => Ok(Some(staged)),
        // git add updates the index atomically: a failed command leaves the old
        // index in place, so do not try to restore it while index.lock may exist.
        Ok(_) => Err(format!(
            "failed to stage newly created NXC file: {}",
            path.display()
        )),
        Err(error) => Err(format!("failed to stage {}: {}", path.display(), error)),
    }
}

pub fn restore_index_state(staged: &StagedFile) -> Result<(), String> {
    let parent = staged
        .path
        .parent()
        .ok_or_else(|| format!("invalid file path: {}", staged.path.display()))?;

    if let Some(index_entry) = &staged.previous_index {
        let mut child = Command::new("git")
            .args([
                "-C",
                parent.to_string_lossy().as_ref(),
                "update-index",
                "--index-info",
            ])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "failed to start Git index restore for {}: {}",
                    staged.path.display(),
                    e
                )
            })?;

        use std::io::Write;
        let write_result = match child.stdin.as_mut() {
            Some(stdin) => stdin
                .write_all(format!("{index_entry}\n").as_bytes())
                .map_err(|e| {
                    format!(
                        "failed to restore Git index for {}: {}",
                        staged.path.display(),
                        e
                    )
                }),
            None => Err("failed to open git stdin".to_string()),
        };
        drop(child.stdin.take());

        let status = child.wait().map_err(|e| {
            format!(
                "failed to restore Git index for {}: {}",
                staged.path.display(),
                e
            )
        })?;
        write_result?;

        if !status.success() {
            return Err(format!(
                "failed to restore Git index for {}",
                staged.path.display()
            ));
        }
    } else {
        let file_name = staged
            .path
            .file_name()
            .ok_or_else(|| format!("invalid file path: {}", staged.path.display()))?;

        let status = Command::new("git")
            .args([
                "-C",
                parent.to_string_lossy().as_ref(),
                "rm",
                "--cached",
                "--ignore-unmatch",
                "--",
            ])
            .arg(file_name)
            .status()
            .map_err(|e| {
                format!(
                    "failed to remove {} from Git index: {}",
                    staged.path.display(),
                    e
                )
            })?;

        if !status.success() {
            return Err(format!(
                "failed to restore Git index for {}",
                staged.path.display()
            ));
        }
    }

    Ok(())
}

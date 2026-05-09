use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::hash::md5::md5_hex;
use crate::replay::ReplayMetadata;

#[derive(Debug, Clone)]
pub struct ResolvedInputs {
    pub beatmap_path: PathBuf,
    pub beatmap_dir: PathBuf,
    pub replay_path: PathBuf,
    pub skin_dir: Option<PathBuf>,
}

pub fn resolve_inputs(
    beatmap: &Path,
    replay: &Path,
    skin: Option<&Path>,
    replay_metadata: &ReplayMetadata,
) -> Result<ResolvedInputs, String> {
    let resolved_beatmap = resolve_beatmap_input(beatmap, &replay_metadata.beatmap_md5)?;
    let skin_dir = match skin {
        Some(path) => Some(resolve_skin_input(path)?),
        None => None,
    };

    Ok(ResolvedInputs {
        beatmap_dir: resolved_beatmap
            .parent()
            .ok_or_else(|| "resolved beatmap has no parent directory".to_string())?
            .to_path_buf(),
        beatmap_path: resolved_beatmap,
        replay_path: replay.to_path_buf(),
        skin_dir,
    })
}

pub fn resolve_beatmap_only(beatmap: &Path, skin: Option<&Path>) -> Result<ResolvedInputs, String> {
    let resolved_beatmap = resolve_beatmap_input_without_md5(beatmap)?;
    let skin_dir = match skin {
        Some(path) => Some(resolve_skin_input(path)?),
        None => None,
    };

    Ok(ResolvedInputs {
        beatmap_dir: resolved_beatmap
            .parent()
            .ok_or_else(|| "resolved beatmap has no parent directory".to_string())?
            .to_path_buf(),
        beatmap_path: resolved_beatmap,
        replay_path: PathBuf::new(),
        skin_dir,
    })
}

fn resolve_beatmap_input(path: &Path, beatmap_md5: &str) -> Result<PathBuf, String> {
    match lowercase_extension(path).as_deref() {
        Some("osu") => {
            validate_beatmap_md5(path, beatmap_md5)?;
            Ok(path.to_path_buf())
        }
        Some("osz") => {
            let output_dir = extraction_dir("beatmaps", path)?;
            extract_zip_like(path, &output_dir)?;
            choose_osu_file_by_md5(&output_dir, beatmap_md5)
        }
        _ => Err(format!(
            "unsupported beatmap input: {}. expected .osu or .osz",
            path.display()
        )),
    }
}

fn resolve_beatmap_input_without_md5(path: &Path) -> Result<PathBuf, String> {
    match lowercase_extension(path).as_deref() {
        Some("osu") => Ok(path.to_path_buf()),
        Some("osz") => {
            let output_dir = extraction_dir("beatmaps", path)?;
            extract_zip_like(path, &output_dir)?;
            choose_first_osu_file(&output_dir)
        }
        _ => Err(format!(
            "unsupported beatmap input: {}. expected .osu or .osz",
            path.display()
        )),
    }
}

fn resolve_skin_input(path: &Path) -> Result<PathBuf, String> {
    if path.is_dir() {
        return Ok(path.to_path_buf());
    }

    match lowercase_extension(path).as_deref() {
        Some("osk") | Some("zip") => {
            let output_dir = extraction_dir("skins", path)?;
            extract_zip_like(path, &output_dir)?;
            Ok(output_dir)
        }
        _ => Err(format!(
            "unsupported skin input: {}. expected skin directory, .osk or .zip",
            path.display()
        )),
    }
}

fn choose_osu_file_by_md5(dir: &Path, beatmap_md5: &str) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    collect_files_with_extension(dir, "osu", &mut candidates)?;
    candidates.sort();

    for path in &candidates {
        if file_md5_hex(path)? == beatmap_md5 {
            return Ok(path.to_path_buf());
        }
    }

    if candidates.is_empty() {
        return Err(format!("no .osu file found in {}", dir.display()));
    }

    Err(format!(
        "no .osu file in {} matches replay beatmap md5 {}",
        dir.display(),
        beatmap_md5
    ))
}

fn choose_first_osu_file(dir: &Path) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    collect_files_with_extension(dir, "osu", &mut candidates)?;
    candidates.sort();
    candidates
        .into_iter()
        .next()
        .ok_or_else(|| format!("no .osu file found in {}", dir.display()))
}

fn validate_beatmap_md5(path: &Path, beatmap_md5: &str) -> Result<(), String> {
    let actual = file_md5_hex(path)?;
    if actual != beatmap_md5 {
        return Err(format!(
            "beatmap md5 mismatch for {}: replay={}, file={}",
            path.display(),
            beatmap_md5,
            actual
        ));
    }

    Ok(())
}

fn file_md5_hex(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    Ok(md5_hex(&bytes))
}

fn collect_files_with_extension(
    dir: &Path,
    extension: &str,
    output: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for entry in
        fs::read_dir(dir).map_err(|error| format!("read_dir {}: {error}", dir.display()))?
    {
        let entry = entry.map_err(|error| format!("read_dir entry {}: {error}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_with_extension(&path, extension, output)?;
        } else if lowercase_extension(&path).as_deref() == Some(extension) {
            output.push(path);
        }
    }
    Ok(())
}

fn extract_zip_like(input: &Path, output_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(output_dir)
        .map_err(|error| format!("create extraction dir {}: {error}", output_dir.display()))?;

    let marker = output_dir.join(".extract-complete");
    if marker.exists() {
        return Ok(());
    }

    validate_archive_entries(input)?;

    let status = Command::new("unzip")
        .arg("-qq")
        .arg("-o")
        .arg(input)
        .arg("-d")
        .arg(output_dir)
        .status()
        .map_err(|error| format!("failed to run unzip: {error}"))?;

    if !status.success() {
        return Err(format!("unzip failed for {}", input.display()));
    }

    fs::write(&marker, b"ok").map_err(|error| format!("write {}: {error}", marker.display()))?;
    Ok(())
}

fn validate_archive_entries(input: &Path) -> Result<(), String> {
    let output = Command::new("unzip")
        .arg("-Z1")
        .arg(input)
        .output()
        .map_err(|error| format!("failed to list archive {}: {error}", input.display()))?;

    if !output.status.success() {
        return Err(format!("failed to list archive {}", input.display()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    for raw_name in stdout.lines() {
        let name = Path::new(raw_name);
        if name.is_absolute() || has_parent_component(name) {
            return Err(format!("unsafe archive path rejected: {raw_name}"));
        }
    }

    Ok(())
}

fn has_parent_component(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

fn extraction_dir(kind: &str, input: &Path) -> Result<PathBuf, String> {
    let file_name = input
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or_else(|| format!("invalid archive filename: {}", input.display()))?;
    let mut hasher = DefaultHasher::new();
    input.display().to_string().hash(&mut hasher);
    let hash = hasher.finish();
    Ok(PathBuf::from(".cache")
        .join("extracted")
        .join(kind)
        .join(format!("{}-{hash:016x}", sanitize_name(file_name))))
}

fn sanitize_name(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

fn lowercase_extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(OsStr::to_str)
        .map(|value| value.to_ascii_lowercase())
}

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use super::{base_ref_of, git};

const TEMPLATE_DIRS: &[&str] = &[
    "",
    ".github",
    "docs",
    "PULL_REQUEST_TEMPLATE",
    ".github/PULL_REQUEST_TEMPLATE",
    "docs/PULL_REQUEST_TEMPLATE",
    ".gitlab/merge_request_templates",
];
const MAX_TEMPLATE_BYTES: u64 = 32 * 1024;

fn github_default(path: &str) -> Option<usize> {
    [
        ".github/pull_request_template.md",
        "docs/pull_request_template.md",
        "pull_request_template.md",
    ]
    .iter()
    .position(|default| path.eq_ignore_ascii_case(default))
}

fn gitlab_template(path: &str) -> bool {
    path.rsplit_once('/')
        .is_some_and(|(dir, _)| dir == ".gitlab/merge_request_templates")
}

fn supported(path: &str, provider: &str) -> bool {
    if !Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    {
        return false;
    }
    if github_default(path).is_some() {
        return true;
    }
    path.rsplit_once('/').is_some_and(|(dir, _)| {
        matches!(
            dir,
            "PULL_REQUEST_TEMPLATE"
                | ".github/PULL_REQUEST_TEMPLATE"
                | "docs/PULL_REQUEST_TEMPLATE"
        ) || (provider == "gitlab" && gitlab_template(path))
    })
}

fn default_rank(path: &str) -> Option<usize> {
    if path.eq_ignore_ascii_case(".gitlab/merge_request_templates/Default.md") {
        Some(0)
    } else {
        github_default(path).map(|rank| rank + 1)
    }
}

/// Read a bounded text file inside the checkout. Symlinks are excluded from templates
/// and untracked content because Git would publish the link rather than its target.
pub(super) fn local_text(root: &Path, path: &str, limit: u64) -> Option<String> {
    let root = root.canonicalize().ok()?;
    let file = root.join(path);
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let file = file.canonicalize().ok()?;
    if !file.starts_with(root) {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit && !bytes.contains(&0))
        .then(|| String::from_utf8(bytes).ok())
        .flatten()
}

pub(super) struct Templates {
    pub paths: Vec<String>,
    pub selected: Option<String>,
    pub body: Option<String>,
}

pub(super) async fn discover(
    cwd: &str,
    provider: &str,
    default: Option<&str>,
    requested: Option<&str>,
) -> Templates {
    let root = Path::new(cwd);
    let mut templates = BTreeMap::new();
    // Use actual directory entries so case variants work on every platform.
    for dir in TEMPLATE_DIRS {
        if let Ok(entries) = root.join(dir).read_dir() {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                let path = if dir.is_empty() {
                    name.to_owned()
                } else {
                    format!("{dir}/{name}")
                };
                if supported(&path, provider)
                    && let Some(body) = local_text(root, &path, MAX_TEMPLATE_BYTES)
                        .filter(|body| !body.trim().is_empty())
                {
                    templates.insert(path, body);
                }
            }
        }
    }

    if let Some(default) = default {
        let reference = base_ref_of(cwd, default).await;
        let directories: Vec<_> = TEMPLATE_DIRS
            .iter()
            .filter(|dir| !dir.is_empty())
            .map(|dir| format!("{dir}/"))
            .collect();
        let root_args = ["ls-tree", "-l", "-z", &reference, "--"];
        let mut directory_args = root_args.to_vec();
        directory_args.extend(directories.iter().map(String::as_str));
        let (root_entries, directory_entries) =
            tokio::join!(git(cwd, &root_args), git(cwd, &directory_args));
        for entry in root_entries
            .stdout
            .split('\0')
            .chain(directory_entries.stdout.split('\0'))
        {
            let Some((metadata, path)) = entry.split_once('\t') else {
                continue;
            };
            if !supported(path, provider) || !metadata.starts_with("100") {
                continue;
            }
            let size = metadata
                .split_whitespace()
                .last()
                .and_then(|s| s.parse::<u64>().ok());
            if size.is_none_or(|size| size == 0 || size > MAX_TEMPLATE_BYTES) {
                continue;
            }
            let blob = git(cwd, &["show", &format!("{reference}:{path}")]).await;
            if blob.ok && !blob.stdout.trim().is_empty() && !blob.stdout.contains('\0') {
                templates.insert(path.to_owned(), blob.stdout);
            }
        }
    }
    if provider == "gitlab" && templates.keys().any(|path| gitlab_template(path)) {
        templates.retain(|path, _| gitlab_template(path));
    }

    let paths: Vec<_> = templates.keys().cloned().collect();
    let selected = requested
        .filter(|path| templates.contains_key(*path))
        .map(str::to_owned)
        .or_else(|| {
            paths
                .iter()
                .filter_map(|path| Some((default_rank(path)?, path)))
                .min()
                .map(|(_, path)| path.clone())
        })
        .or_else(|| (paths.len() == 1).then(|| paths[0].clone()));
    let body = selected.as_ref().and_then(|path| templates.remove(path));
    Templates {
        paths,
        selected,
        body,
    }
}

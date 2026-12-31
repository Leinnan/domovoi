//! Antigravity's skills: folders
//! with a `SKILL.md` in the user's `~/.gemini/config/skills` and
//! `~/.gemini/antigravity-cli/skills`, and a project's `.gemini/skills`,
//! `.agents/skills` and legacy `.agent/skills`. The first skill of a name
//! wins, in the agent's own order of those folders.

use domovoi_model::typed::ServerProviderSkill;
use std::path::{Path, PathBuf};

const MAX_SKILL_BYTES: u64 = 1_000_000;
const MAX_SCAN_BYTES: u64 = 8_000_000;
const MAX_SCAN_ENTRIES: usize = 10_000;

struct Budget {
    bytes: u64,
    entries: usize,
}

/// The order the agent reads a folder's children in: Go's `URL.EscapedPath`.
fn sort_key(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        let keep = b.is_ascii_alphanumeric() || b"-_.~/:@&=+$,;".contains(&b);
        if keep {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}

/// A `SKILL.md`'s name (its own, untrimmed, or the file's) and description.
fn parse(text: &str, file_name: &str) -> Option<(String, Option<String>)> {
    let fields = crate::skills::front_matter(text);
    if !text.trim_start().starts_with("---") {
        return None;
    }
    let name = fields.get("name").cloned().unwrap_or_else(|| {
        file_name
            .trim_end_matches(".md")
            .trim_end_matches(".MD")
            .to_owned()
    });
    // Native names are not trimmed: one that would need it is not renamed to fit.
    if name.is_empty() || name != name.trim() {
        return None;
    }
    Some((
        name,
        fields
            .get("description")
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty()),
    ))
}

fn scan(
    dir: &Path,
    scope: &str,
    children: bool,
    allow_root_skill: bool,
    budget: &mut Budget,
    found: &mut Vec<ServerProviderSkill>,
) -> bool {
    if !dir.is_dir() {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    if names.len() > budget.entries {
        return false;
    }
    budget.entries -= names.len();
    names.sort();
    // Only exact `SKILL.md` (not uppercase `SKILL.MD`) in a skill folder, and
    // collection roots (`.agent(s)/skills`, `config/skills`) still descend into children.
    if allow_root_skill && let Some(file) = names.iter().find(|n| n.as_str() == "SKILL.md") {
        let path = dir.join(file);
        let Ok(meta) = std::fs::metadata(&path) else {
            return true;
        };
        if !meta.is_file() {
            return true;
        }
        if meta.len() > MAX_SKILL_BYTES.min(budget.bytes) {
            return false;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return true;
        };
        budget.bytes -= text.len() as u64;
        if let Some((name, description)) = parse(&text, file)
            && !found.iter().any(|s| s.name == name)
        {
            found.push(ServerProviderSkill {
                name,
                description,
                path: path.to_string_lossy().into_owned(),
                scope: Some(scope.to_owned()),
                enabled: true,
                display_name: None,
                short_description: None,
                user_invocation_only: None,
                user_invocable: None,
            });
        }
        if !children {
            return true;
        }
    }
    if children {
        names.sort_by_key(|n| sort_key(n));
        for name in names {
            let child = dir.join(&name);
            if !child.is_dir() {
                continue;
            }
            if !scan(&child, scope, false, true, budget, found) {
                return false;
            }
        }
    }
    true
}

/// Reads a `skills.json` manifest's `entries` (honoring `inherits`, `include_only`,
/// and `exclude`, capped at depth 10). Does not expand `~` (matches native `agy`).
fn discover_manifest(
    manifest_path: &Path,
    scope: &str,
    depth: usize,
    seen_manifests: &mut std::collections::HashSet<PathBuf>,
    budget: &mut Budget,
    found: &mut Vec<ServerProviderSkill>,
) {
    if depth > 10 || !manifest_path.is_file() {
        return;
    }
    let Ok(canonical) = std::fs::canonicalize(manifest_path) else {
        return;
    };
    if !seen_manifests.insert(canonical.clone()) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&canonical) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let base = canonical.parent().unwrap_or_else(|| Path::new("."));
    if let Some(inherits) = value["inherits"].as_array() {
        for item in inherits.iter().filter_map(serde_json::Value::as_str) {
            if item.is_empty() || item.starts_with('~') {
                continue;
            }
            let p = Path::new(item);
            let target = if p.is_absolute() {
                p.to_path_buf()
            } else {
                base.join(p)
            };
            discover_manifest(&target, scope, depth + 1, seen_manifests, budget, found);
        }
    }
    let Some(entries) = value["entries"].as_array() else {
        return;
    };
    for entry in entries {
        let Some(raw_path) = entry["path"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.starts_with('~'))
        else {
            continue;
        };
        let p = Path::new(raw_path);
        let dir = if p.is_absolute() {
            p.to_path_buf()
        } else {
            base.join(p)
        };
        let include: Option<Vec<&str>> = entry["include_only"]
            .as_array()
            .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect());
        let exclude: Vec<&str> = entry["exclude"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect();
        let before = found.len();
        let _ = scan(&dir, scope, true, true, budget, found);
        if before < found.len() && (include.is_some() || !exclude.is_empty()) {
            let mut kept = found.split_off(before);
            kept.retain(|s| {
                let inc = include
                    .as_ref()
                    .is_none_or(|list| list.contains(&s.name.as_str()));
                let exc = exclude.contains(&s.name.as_str());
                inc && !exc
            });
            found.extend(kept);
        }
    }
}

/// Discovers skills from installed plugins in `<gemini_home>/config/plugins`,
/// skipping plugins disabled via `<gemini_home>/config/config.json`.
fn discover_plugins(gemini_home: &Path, budget: &mut Budget, found: &mut Vec<ServerProviderSkill>) {
    let config_dir = gemini_home.join("config");
    let plugins_dir = config_dir.join("plugins");
    if !plugins_dir.is_dir() {
        return;
    }
    let disabled: std::collections::HashSet<String> =
        std::fs::read_to_string(config_dir.join("config.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| {
                v["plugins"].as_object().map(|map| {
                    map.iter()
                        .filter(|(_, val)| val["enabled"] == false)
                        .map(|(k, _)| k.clone())
                        .collect()
                })
            })
            .unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(&plugins_dir) else {
        return;
    };
    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(std::fs::DirEntry::file_name);
    for entry in dirs {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if disabled.contains(&name) {
            continue;
        }
        let manifest = [
            dir.join(".antigravity-plugin").join("plugin.json"),
            dir.join(".gemini-plugin").join("plugin.json"),
            dir.join("plugin.json"),
        ]
        .into_iter()
        .find(|p| p.is_file());
        if let Some(m) = manifest
            && let Ok(text) = std::fs::read_to_string(&m)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        {
            if v.get("$schema").is_some() {
                continue;
            }
            if let Some(plugin_name) = v["name"].as_str()
                && disabled.contains(plugin_name)
            {
                continue;
            }
            let skills_dir = dir.join("skills");
            let _ = scan(&skills_dir, "plugin", true, false, budget, found);
        }
    }
}

/// The skills a session in `cwd` has (the user's only, without one), by name.
pub fn discover(cwd: Option<&Path>, user_home: &Path) -> Vec<ServerProviderSkill> {
    let gemini_home = user_home.join(".gemini");
    let [config, cli] = super::user_skill_dirs(&gemini_home);
    let project =
        |parts: &[&str]| cwd.map(|c| parts.iter().fold(c.to_path_buf(), |p, part| p.join(part)));
    let roots: Vec<(Option<PathBuf>, &str, bool)> = vec![
        (Some(config), "user", true),
        (project(&[".gemini", "skills"]), "project", true),
        (Some(cli), "user", true),
        (project(&[".agents", "skills"]), "project", false),
        (project(&[".agent", "skills"]), "project", false),
    ];
    let mut budget = Budget {
        bytes: MAX_SCAN_BYTES,
        entries: MAX_SCAN_ENTRIES,
    };
    let mut found = vec![];
    for (dir, scope, allow_root_skill) in roots {
        if let Some(dir) = dir
            && !scan(&dir, scope, true, allow_root_skill, &mut budget, &mut found)
        {
            tracing::warn!(dir = %dir.display(), "Antigravity skill discovery exceeded its scan limit");
            break;
        }
    }
    let mut seen_manifests = std::collections::HashSet::new();
    for (manifest, scope) in [
        (Some(gemini_home.join("config").join("skills.json")), "user"),
        (project(&[".agents", "skills.json"]), "project"),
        (project(&[".agent", "skills.json"]), "project"),
    ] {
        if let Some(m) = manifest {
            discover_manifest(&m, scope, 0, &mut seen_manifests, &mut budget, &mut found);
        }
    }
    discover_plugins(&gemini_home, &mut budget, &mut found);
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_skill_of_a_name_wins_in_the_agents_order() {
        let dir = std::env::temp_dir().join(format!(
            "domovoi-ag-skills-scan-{}",
            crate::util::new_uuid()
        ));
        let (home, project) = (dir.join("home"), dir.join("p"));
        let skill = |at: PathBuf, name: &str, description: &str| {
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(
                at.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: {description}\n---\nBody"),
            )
            .unwrap();
        };
        skill(
            home.join(".gemini/config/skills/review"),
            "review",
            "user review",
        );
        skill(
            project.join(".gemini/skills/review"),
            "review",
            "project review",
        );
        skill(project.join(".agents/skills/deploy"), "deploy", "ship it");
        skill(project.join(".agent/skills/deploy"), "deploy", "legacy");
        let found = discover(Some(&project), &home);
        let shown: Vec<(&str, Option<&str>, Option<&str>)> = found
            .iter()
            .map(|s| {
                (
                    s.name.as_str(),
                    s.description.as_deref(),
                    s.scope.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("deploy", Some("ship it"), Some("project")),
                ("review", Some("user review"), Some("user"))
            ]
        );
        assert_eq!(
            discover(None, &home).len(),
            1,
            "without a project, the user's only"
        );
        assert_eq!(sort_key("a b?"), "a%20b%3F");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_skill_md_does_not_hide_children_and_manifests_and_plugins_load() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-ag-skills-ext-{}", crate::util::new_uuid()));
        let (home, project, extra) = (dir.join("home"), dir.join("p"), dir.join("extra"));
        let write_skill = |at: PathBuf, name: &str| {
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(
                at.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: {name} desc\n---\nBody"),
            )
            .unwrap();
        };
        // Child skills remain visible even when `.agents/skills` contains a root SKILL.md (or SKILL.MD).
        std::fs::create_dir_all(project.join(".agents/skills")).unwrap();
        std::fs::write(
            project.join(".agents/skills/SKILL.MD"),
            "---\nname: hidden-root\ndescription: uppercase\n---\nBody",
        )
        .unwrap();
        write_skill(project.join(".agents/skills/child"), "child");

        // Manifest entry with include_only filter.
        write_skill(extra.join("keep"), "keep");
        write_skill(extra.join("drop"), "drop");
        std::fs::write(
            project.join(".agents/skills.json"),
            serde_json::json!({
                "entries": [{ "path": extra.to_string_lossy(), "include_only": ["keep"] }]
            })
            .to_string(),
        )
        .unwrap();

        // Plugin skills: enabled loads, disabled is skipped.
        let enabled_plugin = home.join(".gemini/config/plugins/ok");
        std::fs::create_dir_all(&enabled_plugin).unwrap();
        std::fs::write(enabled_plugin.join("plugin.json"), r#"{"name":"ok"}"#).unwrap();
        write_skill(enabled_plugin.join("skills/plug"), "plug");

        let off_plugin = home.join(".gemini/config/plugins/off");
        std::fs::create_dir_all(&off_plugin).unwrap();
        std::fs::write(off_plugin.join("plugin.json"), r#"{"name":"off"}"#).unwrap();
        write_skill(off_plugin.join("skills/blocked"), "blocked");
        std::fs::write(
            home.join(".gemini/config/config.json"),
            r#"{"plugins":{"off":{"enabled":false}}}"#,
        )
        .unwrap();

        let names: Vec<String> = discover(Some(&project), &home)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["child", "keep", "plug"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

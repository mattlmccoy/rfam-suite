//! Builds: one JSON file per part under <suite>/builds, following it from simulation to the CT
//! scan. The suite stores paths and short facts, never copies of tool data.

use crate::paths;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const STEPS: [&str; 5] = ["simulate", "slice", "print", "sinter", "measure"];
const STEP_TOOLS: [&str; 5] = ["heatr", "rfam-slicer", "vpi", "tc", "voxelbench"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub label: String,
    pub value: String,
    /// "file" | "folder" | "value"
    pub kind: String,
    /// Who linked it: a tool and version ("rfam-slicer 0.1.11") or None for a hand link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub step: String,
    pub tool: String,
    /// "done" | "running" | "failed" | "next" | "empty"
    pub state: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Build {
    pub id: String,
    pub part: String,
    pub created: String,
    #[serde(default)]
    pub note: Option<String>,
    /// Free-text project or campaign, e.g. "Cube DOE". Empty = uncategorized.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub archived: bool,
    /// Set on records in the Deleted builds list (when it was deleted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<String>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

pub fn dir() -> PathBuf {
    paths::base().join("builds")
}

/// Deleted builds wait here until restored; nothing removes them for good.
fn trash(root: &Path) -> PathBuf {
    root.join("deleted")
}

fn file(root: &Path, id: &str) -> Result<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("not a build id: {id}");
    }
    Ok(root.join(format!("{id}.json")))
}

fn now_label() -> String {
    chrono::Local::now().format("%b %-d, %-I:%M %p").to_string()
}

pub fn list_in(root: &Path) -> Vec<Build> {
    let mut v: Vec<(std::time::SystemTime, Build)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .filter_map(|e| {
            let b: Build = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            Some((
                e.metadata()
                    .and_then(|m| m.created().or_else(|_| m.modified()))
                    .ok()?,
                b,
            ))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, b)| b).collect()
}

pub fn load_in(root: &Path, id: &str) -> Result<Build> {
    let p = file(root, id)?;
    serde_json::from_slice(&std::fs::read(&p).map_err(|e| anyhow!("build {id}: {e}"))?)
        .map_err(|e| anyhow!("build {id}: {e}"))
}

pub fn save_in(root: &Path, b: &Build) -> Result<()> {
    std::fs::create_dir_all(root)?;
    paths::write_atomic(&file(root, &b.id)?, &serde_json::to_vec_pretty(b)?)?;
    Ok(())
}

/// A new build: id B-MMDD-NN, the first free number of the day.
pub fn create_in(root: &Path, part: &str, note: Option<String>, category: &str) -> Result<Build> {
    let part = part.trim();
    if part.is_empty() {
        bail!("Name the part, for example \"Cube 25.4 mm, graded\".");
    }
    let day = chrono::Local::now().format("%m%d").to_string();
    let id = (1..100)
        .map(|n| format!("B-{day}-{n:02}"))
        .find(|id| !root.join(format!("{id}.json")).exists())
        .ok_or_else(|| anyhow!("too many builds today"))?;
    let b = Build {
        id,
        part: part.to_string(),
        created: now_label(),
        note: note.filter(|n| !n.trim().is_empty()),
        category: category.trim().to_string(),
        archived: false,
        deleted: None,
        steps: Vec::new(),
    };
    save_in(root, &b)?;
    Ok(b)
}

fn step_mut<'a>(b: &'a mut Build, step: &str) -> Result<&'a mut Step> {
    let i = STEPS
        .iter()
        .position(|s| *s == step)
        .ok_or_else(|| anyhow!("unknown step {step}"))?;
    if !b.steps.iter().any(|s| s.step == step) {
        b.steps.push(Step {
            step: step.into(),
            tool: STEP_TOOLS[i].into(),
            state: "empty".into(),
            title: String::new(),
            when: None,
            items: vec![],
        });
        b.steps
            .sort_by_key(|s| STEPS.iter().position(|x| *x == s.step));
    }
    Ok(b.steps.iter_mut().find(|s| s.step == step).unwrap())
}

/// Link a file or folder to a step. A hand link (`source` None) to a step that had nothing makes
/// it done; a tool's link changes the step's state only when the tool says which (`state`).
pub fn link_in(
    root: &Path,
    id: &str,
    step: &str,
    label: &str,
    path: &str,
    source: Option<&str>,
    state: Option<&str>,
) -> Result<Build> {
    if let Some(st) = state {
        if !["done", "running", "failed"].contains(&st) {
            bail!("unknown state {st}");
        }
    }
    let mut b = load_in(root, id)?;
    let p = Path::new(path);
    let kind = if p.is_dir() {
        "folder"
    } else if p.is_file() {
        "file"
    } else {
        bail!("{path} doesn't exist")
    };
    let s = step_mut(&mut b, step)?;
    let label = if label.trim().is_empty() {
        if kind == "folder" {
            "Folder"
        } else {
            "File"
        }
    } else {
        label.trim()
    };
    let source = source.map(str::trim).filter(|x| !x.is_empty());
    s.items.push(Item {
        label: label.into(),
        value: path.into(),
        kind: kind.into(),
        source: source.map(Into::into),
        when: Some(now_label()),
    });
    match (source, state) {
        (_, Some(st)) => {
            s.state = st.into();
            s.when = Some(now_label());
        }
        (None, None) if s.state == "empty" || s.state == "next" => {
            s.state = "done".into();
            s.when = Some(now_label());
        }
        _ => {}
    }
    if s.title.is_empty() || source.is_some() {
        s.title = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    save_in(root, &b)?;
    Ok(b)
}

/// Remove one linked item (the file itself is untouched). A step left with nothing goes back to empty.
pub fn unlink_in(root: &Path, id: &str, step: &str, index: usize) -> Result<Build> {
    let mut b = load_in(root, id)?;
    let s = step_mut(&mut b, step)?;
    if index >= s.items.len() {
        bail!("no linked item {index} in {step}");
    }
    s.items.remove(index);
    if s.items.is_empty() {
        s.state = "empty".into();
        s.title.clear();
        s.when = None;
    }
    save_in(root, &b)?;
    Ok(b)
}

/// Rename the part, edit the note, set the category.
pub fn edit_in(root: &Path, id: &str, part: &str, note: &str, category: &str) -> Result<Build> {
    if part.trim().is_empty() {
        bail!("The part needs a name.");
    }
    let mut b = load_in(root, id)?;
    b.part = part.trim().into();
    b.note = Some(note.trim().to_string()).filter(|n| !n.is_empty());
    b.category = category.trim().into();
    save_in(root, &b)?;
    Ok(b)
}

/// A new build with the same part, note and category, and nothing linked.
pub fn duplicate_in(root: &Path, id: &str) -> Result<Build> {
    let b = load_in(root, id)?;
    create_in(root, &b.part, b.note.clone(), &b.category)
}

pub fn set_archived_in(root: &Path, id: &str, archived: bool) -> Result<Build> {
    let mut b = load_in(root, id)?;
    b.archived = archived;
    save_in(root, &b)?;
    Ok(b)
}

/// Move the record to Deleted builds. Linked runs, jobs and recordings are never touched.
pub fn delete_in(root: &Path, id: &str) -> Result<()> {
    let mut b = load_in(root, id)?;
    b.deleted = Some(now_label());
    let t = trash(root);
    std::fs::create_dir_all(&t)?;
    paths::write_atomic(&file(&t, id)?, &serde_json::to_vec_pretty(&b)?)?;
    std::fs::remove_file(file(root, id)?)?;
    Ok(())
}

pub fn list_deleted_in(root: &Path) -> Vec<Build> {
    list_in(&trash(root))
}

/// Bring a deleted build back. Refuses if a build with that ID exists again.
pub fn restore_in(root: &Path, id: &str) -> Result<Build> {
    let from = file(&trash(root), id)?;
    let mut b: Build = serde_json::from_slice(
        &std::fs::read(&from).map_err(|e| anyhow!("deleted build {id}: {e}"))?,
    )?;
    if file(root, id)?.exists() {
        bail!("{id} already exists");
    }
    b.deleted = None;
    save_in(root, &b)?;
    std::fs::remove_file(from)?;
    Ok(b)
}

pub fn set_step_in(root: &Path, id: &str, step: &str, state: &str, title: &str) -> Result<Build> {
    if !["done", "running", "failed", "next", "empty"].contains(&state) {
        bail!("unknown state {state}");
    }
    let mut b = load_in(root, id)?;
    let s = step_mut(&mut b, step)?;
    s.state = state.into();
    s.title = title.trim().into();
    s.when = Some(now_label());
    if state == "empty" {
        // Reset step: forget its links (the files stay where they are).
        s.items.clear();
        s.when = None;
    }
    save_in(root, &b)?;
    Ok(b)
}

/// The record for the lab notebook: the build's JSON and a plain-text summary, side by side.
pub fn export_in(root: &Path, id: &str, dest: &Path) -> Result<PathBuf> {
    let b = load_in(root, id)?;
    let json = dest.join(format!("{id} record.json"));
    paths::write_atomic(&json, &serde_json::to_vec_pretty(&b)?)?;
    let mut md = format!("# {} {}\n\nCreated {}\n", b.id, b.part, b.created);
    if !b.category.is_empty() {
        md += &format!("Category: {}\n", b.category);
    }
    if let Some(n) = &b.note {
        md += &format!("\n{n}\n");
    }
    for name in STEPS {
        let s = b.steps.iter().find(|s| s.step == name);
        md += &format!("\n## {name}\n\n");
        match s {
            None => md += "Not done.\n",
            Some(s) => {
                md += &format!(
                    "{} {} {}\n\n",
                    s.state,
                    s.title,
                    s.when.clone().unwrap_or_default()
                );
                for it in &s.items {
                    let by = it
                        .source
                        .as_deref()
                        .map(|x| format!(" (linked by {x})"))
                        .unwrap_or_default();
                    md += &format!("- {}: {}{by}\n", it.label, it.value);
                }
            }
        }
    }
    paths::write_atomic(&dest.join(format!("{id} record.md")), md.as_bytes())?;
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_link_mark_and_export() {
        let root = std::env::temp_dir().join(format!("rfam-builds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let b = create_in(&root, "Cube 25.4 mm", None, "").unwrap();
        assert!(b.id.starts_with("B-"));
        let b2 = create_in(&root, "Sphere", Some("DOE row 3".into()), "Cube DOE").unwrap();
        assert_ne!(b.id, b2.id);
        assert!(create_in(&root, "  ", None, "").is_err());
        let run = root.join("run1");
        std::fs::create_dir_all(&run).unwrap();
        let got = link_in(
            &root,
            &b.id,
            "simulate",
            "",
            run.to_str().unwrap(),
            None,
            None,
        )
        .unwrap();
        let s = &got.steps[0];
        assert_eq!(
            (s.state.as_str(), s.title.as_str(), s.items[0].kind.as_str()),
            ("done", "run1", "folder")
        );
        assert!(link_in(&root, &b.id, "simulate", "", "/no/such/path", None, None).is_err());
        assert!(link_in(&root, &b.id, "bake", "", run.to_str().unwrap(), None, None).is_err());
        let got = set_step_in(&root, &b.id, "print", "running", "Layer 3 of 10").unwrap();
        assert_eq!(
            got.steps
                .iter()
                .map(|s| s.step.as_str())
                .collect::<Vec<_>>(),
            vec!["simulate", "print"]
        );
        assert_eq!(list_in(&root).len(), 2);
        let out = root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let rec = export_in(&root, &b.id, &out).unwrap();
        assert!(rec.is_file() && out.join(format!("{} record.md", b.id)).is_file());
        assert!(load_in(&root, "../etc").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_links_manage_and_recoverable_delete() {
        let root = std::env::temp_dir().join(format!("rfam-builds-m-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let b = create_in(&root, "Cube", None, "Cube DOE").unwrap();
        let run = root.join("solve1");
        std::fs::create_dir_all(&run).unwrap();
        // A tool's link without a state leaves the step as it was.
        let got = link_in(
            &root,
            &b.id,
            "slice",
            "Solve",
            run.to_str().unwrap(),
            Some("rfam-slicer 0.1.11"),
            None,
        )
        .unwrap();
        let s = got.steps.iter().find(|s| s.step == "slice").unwrap();
        assert_eq!(s.state, "empty");
        assert_eq!(s.items[0].source.as_deref(), Some("rfam-slicer 0.1.11"));
        let got = link_in(
            &root,
            &b.id,
            "slice",
            "Export",
            run.to_str().unwrap(),
            Some("rfam-slicer"),
            Some("done"),
        )
        .unwrap();
        assert_eq!(got.steps[0].state, "done");
        assert!(link_in(
            &root,
            &b.id,
            "slice",
            "",
            run.to_str().unwrap(),
            Some("x"),
            Some("great")
        )
        .is_err());
        let got = unlink_in(&root, &b.id, "slice", 0).unwrap();
        assert_eq!(got.steps[0].items.len(), 1);
        let got = unlink_in(&root, &b.id, "slice", 0).unwrap();
        assert_eq!(got.steps[0].state, "empty");
        let e = edit_in(&root, &b.id, "Cube 2", "row 7", "Grid study").unwrap();
        assert_eq!(
            (e.part.as_str(), e.note.as_deref(), e.category.as_str()),
            ("Cube 2", Some("row 7"), "Grid study")
        );
        assert!(edit_in(&root, &b.id, " ", "", "").is_err());
        let d = duplicate_in(&root, &b.id).unwrap();
        assert_ne!(d.id, b.id);
        assert_eq!(d.category, "Grid study");
        assert!(set_archived_in(&root, &b.id, true).unwrap().archived);
        delete_in(&root, &b.id).unwrap();
        assert!(load_in(&root, &b.id).is_err());
        assert_eq!(list_in(&root).len(), 1);
        assert_eq!(list_deleted_in(&root)[0].id, b.id);
        let r = restore_in(&root, &b.id).unwrap();
        assert!(r.deleted.is_none() && load_in(&root, &b.id).is_ok());
        assert!(list_deleted_in(&root).is_empty());
        // Old records without the new fields still load.
        std::fs::write(
            root.join("B-0101-01.json"),
            br#"{"id":"B-0101-01","part":"Old","created":"x","steps":[]}"#,
        )
        .unwrap();
        assert_eq!(load_in(&root, "B-0101-01").unwrap().category, "");
        let _ = std::fs::remove_dir_all(&root);
    }
}

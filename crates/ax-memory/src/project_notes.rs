//! Project memory: a short index and one note per topic, kept as Markdown in
//! `.ax/memory/` of the project. That folder is outside git (`.ax/.gitignore`),
//! so the notes belong to the one person who works in this checkout, like their
//! history. Notes an older ax kept in `.agents/memory/` are copied over once;
//! the old folder is left alone, removing it from git is the owner's choice.
//! Every preflight reads the index; the notes whose topic the prompt names
//! follow, within a budget. What does not fit is named, never cut silently.
//!
//! A note is `.ax/memory/<topic>.md`:
//!
//! ```text
//! ---
//! description: One line on what the note holds
//! updated: 2026-12-11
//! ---
//! The note itself.
//! ```
//!
//! `MEMORY.md` in the same folder is the index, written by ax from the notes.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// The folder of the notes, relative to the project.
pub const NOTES_DIR: &str = ".ax/memory";
/// Where ax 2026.11.0 kept the notes, inside git.
pub const OLD_NOTES_DIR: &str = ".agents/memory";
/// The index file in that folder.
pub const INDEX_FILE: &str = "MEMORY.md";
/// Characters a preflight gives the index and the notes together.
pub const PREFLIGHT_BUDGET_CHARS: usize = 6_000;
/// Characters of one note.
pub const NOTE_MAX_CHARS: usize = 20_000;

/// One topic note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectNote {
    pub topic: String,
    pub description: String,
    pub updated: String,
    pub body: String,
    /// Characters of the body.
    pub chars: usize,
}

/// The folder of a project's notes.
pub fn notes_dir(root: &Path) -> PathBuf {
    let dir = root.join(NOTES_DIR);
    migrate_old_notes(root, &dir);
    dir
}

/// A `.gitignore` of its own, so the notes stay out of git also in a project
/// whose `.ax/.gitignore` is missing or was changed.
fn keep_out_of_git(dir: &Path) {
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(ignore, "*\n");
    }
}

/// Copies the notes of `.agents/memory/` into `.ax/memory/` once, when the new
/// folder does not exist yet. Nothing is deleted. A failed copy leaves the new
/// folder absent, so the next call tries again.
fn migrate_old_notes(root: &Path, dir: &Path) {
    if dir.exists() {
        return;
    }
    let old = root.join(OLD_NOTES_DIR);
    let Ok(entries) = std::fs::read_dir(&old) else {
        return;
    };
    let files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "md"))
        .collect();
    if files.is_empty() {
        return;
    }
    let staging = root.join(".ax").join(".memory-migrating");
    let _ = std::fs::remove_dir_all(&staging);
    if std::fs::create_dir_all(&staging).is_err() {
        return;
    }
    for file in &files {
        let Some(name) = file.file_name() else {
            continue;
        };
        if std::fs::copy(file, staging.join(name)).is_err() {
            let _ = std::fs::remove_dir_all(&staging);
            return;
        }
    }
    if std::fs::rename(&staging, dir).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return;
    }
    keep_out_of_git(dir);
}

/// A topic as a file name: lower case, `-` between words, no path parts.
pub fn topic_slug(topic: &str) -> Result<String, String> {
    let mut slug = String::new();
    for c in topic.trim().chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() || slug == "memory" {
        return Err(format!("\"{topic}\" is not a topic name"));
    }
    Ok(slug.chars().take(64).collect())
}

fn parse_note(topic: &str, text: &str) -> ProjectNote {
    let mut description = String::new();
    let mut updated = String::new();
    let mut body = text;
    if let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    {
        if let Some(end) = rest.find("\n---") {
            for line in rest[..end].lines() {
                if let Some((key, value)) = line.split_once(':') {
                    let value = value.trim().trim_matches('"').to_string();
                    match key.trim() {
                        "description" => description = value,
                        "updated" => updated = value,
                        _ => {}
                    }
                }
            }
            body = rest[end + 4..].trim_start_matches(['\r', '\n']);
        }
    }
    let body = body.trim_end().to_string();
    ProjectNote {
        topic: topic.to_string(),
        description,
        updated,
        chars: body.chars().count(),
        body,
    }
}

fn render_note(note: &ProjectNote) -> String {
    let description = note.description.replace('\n', " ");
    format!(
        "---\ndescription: {description}\nupdated: {}\n---\n\n{}\n",
        note.updated, note.body
    )
}

/// Every note, sorted by topic.
pub fn list(root: &Path) -> Vec<ProjectNote> {
    let Ok(entries) = std::fs::read_dir(notes_dir(root)) else {
        return Vec::new();
    };
    let mut notes: Vec<ProjectNote> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            let topic = name.strip_suffix(".md")?;
            if name == INDEX_FILE || topic.starts_with('.') {
                return None;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            Some(parse_note(topic, &text))
        })
        .collect();
    notes.sort_by(|a, b| a.topic.cmp(&b.topic));
    notes
}

/// One note by topic.
pub fn get(root: &Path, topic: &str) -> Result<Option<ProjectNote>, String> {
    let slug = topic_slug(topic)?;
    let path = notes_dir(root).join(format!("{slug}.md"));
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(parse_note(&slug, &text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn write_all(root: &Path, note: &ProjectNote) -> Result<(), String> {
    let dir = notes_dir(root);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    keep_out_of_git(&dir);
    let path = dir.join(format!("{}.md", note.topic));
    let tmp = dir.join(format!(".{}.md.tmp", note.topic));
    std::fs::write(&tmp, render_note(note)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    write_index(root)
}

/// Write (or replace) a note. `description` left empty keeps the old one.
pub fn set(root: &Path, topic: &str, body: &str, description: &str) -> Result<ProjectNote, String> {
    let slug = topic_slug(topic)?;
    let body = body.trim();
    if body.chars().count() > NOTE_MAX_CHARS {
        return Err(format!(
            "a note holds at most {NOTE_MAX_CHARS} characters; split \"{slug}\" into topics"
        ));
    }
    let old = get(root, &slug)?;
    let description = match description.trim() {
        "" => old.map(|n| n.description).unwrap_or_default(),
        d => d.to_string(),
    };
    let note = ProjectNote {
        topic: slug,
        description,
        updated: today(),
        chars: body.chars().count(),
        body: body.to_string(),
    };
    write_all(root, &note)?;
    Ok(note)
}

/// Add a dated line to a note, creating it when it is new: how decisions reach it.
pub fn append(
    root: &Path,
    topic: &str,
    line: &str,
    description: &str,
) -> Result<ProjectNote, String> {
    let slug = topic_slug(topic)?;
    let old = get(root, &slug)?;
    let line = line.trim().replace('\n', " ");
    let entry = format!("- {}: {line}", today());
    let body = match &old {
        Some(note) if note.body.contains(&line) => return Ok(note.clone()),
        Some(note) if note.body.is_empty() => entry,
        Some(note) => format!("{}\n{entry}", note.body),
        None => entry,
    };
    let description = if description.trim().is_empty() && old.is_none() {
        format!("Decisions about {}", slug.replace('-', " "))
    } else {
        description.to_string()
    };
    set(root, &slug, &body, &description)
}

/// Remove a note. True when there was one.
pub fn delete(root: &Path, topic: &str) -> Result<bool, String> {
    let slug = topic_slug(topic)?;
    let path = notes_dir(root).join(format!("{slug}.md"));
    match std::fs::remove_file(&path) {
        Ok(()) => {
            write_index(root)?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// The index: one line per note.
pub fn index_text(notes: &[ProjectNote]) -> String {
    let mut out = String::from(
        "# Project memory\n\nOne line per topic note in this folder. ax writes this file; edit the notes.\n\n",
    );
    for note in notes {
        let description = if note.description.is_empty() {
            "(no description)"
        } else {
            &note.description
        };
        out.push_str(&format!(
            "- [{}]({}.md) — {description} (updated {})\n",
            note.topic, note.topic, note.updated
        ));
    }
    out
}

fn write_index(root: &Path) -> Result<(), String> {
    let notes = list(root);
    let path = notes_dir(root).join(INDEX_FILE);
    if notes.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    std::fs::write(&path, index_text(&notes)).map_err(|e| e.to_string())
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// How much of the prompt a note is about: topic words count double.
fn relevance(note: &ProjectNote, prompt_words: &[String]) -> usize {
    let topic = words(&note.topic.replace('-', " "));
    let description = words(&note.description);
    prompt_words
        .iter()
        .map(|w| {
            let in_topic = topic
                .iter()
                .any(|t| t.starts_with(w.as_str()) || w.starts_with(t.as_str()));
            let in_description = description.iter().any(|d| d == w);
            usize::from(in_topic) * 2 + usize::from(in_description)
        })
        .sum()
}

/// The preflight block: the index, then the notes the prompt is about, most
/// relevant first, within `budget` characters. Notes that do not fit are named
/// with the call that reads them. Empty when the project has no notes.
pub fn preflight_block(root: &Path, prompt: &str, budget: usize) -> String {
    let notes = list(root);
    if notes.is_empty() {
        return String::new();
    }
    let prompt_words = words(prompt);
    let mut out = String::new();
    for note in &notes {
        out.push_str(&format!("- {}: {}\n", note.topic, note.description));
    }
    let mut ranked: Vec<(usize, &ProjectNote)> = notes
        .iter()
        .map(|n| (relevance(n, &prompt_words), n))
        .filter(|(score, _)| *score > 0)
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.topic.cmp(&b.1.topic)));
    let mut left_out = Vec::new();
    for (_, note) in ranked {
        let block = format!("\n## {}\n{}\n", note.topic, note.body);
        if out.chars().count() + block.chars().count() <= budget {
            out.push_str(&block);
        } else {
            left_out.push(note.topic.as_str());
        }
    }
    if out.chars().count() > budget {
        // The index alone is over the budget: keep whole lines, name the rest.
        let mut kept = String::new();
        let mut rest = 0;
        for line in out.lines() {
            if kept.chars().count() + line.chars().count() < budget.saturating_sub(120) {
                kept.push_str(line);
                kept.push('\n');
            } else {
                rest += 1;
            }
        }
        out = kept;
        out.push_str(&format!(
            "({rest} more index line(s) not shown: ax_project_memory action=list)\n"
        ));
    }
    if !left_out.is_empty() {
        out.push_str(&format!(
            "\nAlso about this prompt, not shown for size: {}. Read one with ax_project_memory action=get topic=<name>.\n",
            left_out.join(", ")
        ));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_list_and_index() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(list(root).is_empty());
        set(
            root,
            "Release flow",
            "Run the Release workflow by hand.",
            "How ax is released",
        )
        .unwrap();
        append(
            root,
            "Database locks",
            "usage.db: no lock errors in 3 days",
            "",
        )
        .unwrap();
        let notes = list(root);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[1].topic, "release-flow");
        assert_eq!(notes[1].description, "How ax is released");
        let index = std::fs::read_to_string(notes_dir(root).join(INDEX_FILE)).unwrap();
        assert!(
            index.contains("[release-flow](release-flow.md) — How ax is released"),
            "{index}"
        );
        let db = get(root, "database locks").unwrap().unwrap();
        assert!(db.body.contains("no lock errors"), "{}", db.body);
        // The same line twice is kept once.
        append(
            root,
            "database-locks",
            "usage.db: no lock errors in 3 days",
            "",
        )
        .unwrap();
        assert_eq!(
            get(root, "database-locks")
                .unwrap()
                .unwrap()
                .body
                .lines()
                .count(),
            1
        );
        assert!(delete(root, "release flow").unwrap());
        assert!(!delete(root, "release flow").unwrap());
        assert_eq!(list(root).len(), 1);
    }

    #[test]
    fn old_notes_in_agents_memory_are_copied_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = root.join(OLD_NOTES_DIR);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(
            old.join("release.md"),
            "---\ndescription: How we ship\nupdated: 2026-12-11\n---\nTag, then publish.\n",
        )
        .unwrap();
        std::fs::write(old.join("MEMORY.md"), "index").unwrap();
        let notes = list(root);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].topic, "release");
        assert!(root.join(NOTES_DIR).join("release.md").is_file());
        assert!(old.join("release.md").is_file(), "the old note stays");
        assert!(!root.join(".ax/.memory-migrating").exists());
        assert_eq!(
            std::fs::read_to_string(root.join(NOTES_DIR).join(".gitignore")).unwrap(),
            "*\n"
        );
        // A later edit of the old folder no longer reaches the notes.
        std::fs::write(
            old.join("other.md"),
            "---\ndescription: x\nupdated: 2026-12-11\n---\ny\n",
        )
        .unwrap();
        assert_eq!(list(root).len(), 1);
    }

    #[test]
    fn topic_names_cannot_leave_the_folder() {
        assert_eq!(topic_slug("../../etc/passwd").unwrap(), "etc-passwd");
        assert!(topic_slug("  ..  ").is_err());
        assert!(topic_slug("MEMORY").is_err());
    }

    #[test]
    fn preflight_shows_index_and_matching_notes_and_names_what_does_not_fit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        set(
            root,
            "release",
            "Run Release by hand.",
            "How ax is released",
        )
        .unwrap();
        set(
            root,
            "windows laptop",
            &"Managed laptop notes. ".repeat(40),
            "Gary's managed Windows laptop",
        )
        .unwrap();
        let block = preflight_block(root, "how do we release ax?", 2_000);
        assert!(block.contains("- release: How ax is released"), "{block}");
        assert!(
            block.contains("## release\nRun Release by hand."),
            "{block}"
        );
        assert!(!block.contains("## windows-laptop"), "{block}");
        let small = preflight_block(root, "release on the windows laptop", 300);
        assert!(
            small.contains("not shown for size: windows-laptop"),
            "{small}"
        );
        assert!(preflight_block(tempfile::tempdir().unwrap().path(), "x", 100).is_empty());
    }
}

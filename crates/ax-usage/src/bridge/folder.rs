//! The v1 folder as import and export format.
//!
//! [`export`] writes a bridge root exactly as protocol v1 lays it out
//! (`mailbox/agents.json`, `mailbox/messages`, `mailbox/receipts`,
//! `mailbox/attachments`, plus `protocol/schemas` and `findings/findings.json`
//! so the v1 validator runs on it), as a folder or a zip. [`import`] reads a
//! v1 bridge root, a bare mailbox folder, or a zip of either: it validates every
//! message, skips the ones the store already has, and never writes to the
//! source.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sqlx::SqlitePool;

use super::store::{self, Origin, Stored, Writer};
use super::validate::{self, Sequence};

const MESSAGE_SCHEMA: &str = include_str!("schemas/message-v1.schema.json");
const RECEIPT_SCHEMA: &str = include_str!("schemas/receipt-v1.schema.json");

/// Most entries and bytes an import zip may unpack to.
const ZIP_MAX_ENTRIES: usize = 50_000;
const ZIP_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The v1 field order, so an exported file reads like a v1 one.
const FIELD_ORDER: &[&str] = &[
    "protocol",
    "schema_version",
    "message_id",
    "thread_id",
    "in_reply_to",
    "sequence",
    "created_at",
    "from",
    "to",
    "type",
    "priority",
    "requires_approval",
    "expires_at",
    "project",
    "references",
    "attachments",
    "payload",
];

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

fn pretty(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).unwrap_or_default();
    s.push('\n');
    s
}

/// Writes `text` through a `.tmp` file and a rename, as v1 publishes.
fn publish(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    std::fs::write(&tmp, text).map_err(|e| io(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| io(path, e))
}

/// The message as a v1 file: v1 field order with `sequence` set.
fn v1_file(envelope: &Value, sequence: u64) -> Value {
    let mut out = Map::new();
    for key in FIELD_ORDER {
        if *key == "sequence" {
            out.insert("sequence".into(), json!(sequence));
        } else if let Some(v) = envelope.get(*key) {
            out.insert((*key).into(), v.clone());
        }
    }
    Value::Object(out)
}

/// The v1 message schema; with `finding.status` added when the export holds
/// that v2 type, so the folder still validates. Without it the file is the v1
/// schema byte for byte.
fn message_schema(with_v2: bool) -> String {
    if !with_v2 {
        return MESSAGE_SCHEMA.to_string();
    }
    let mut schema: Value = serde_json::from_str(MESSAGE_SCHEMA).expect("embedded schema");
    if let Some(types) = schema
        .pointer_mut("/properties/type/enum")
        .and_then(Value::as_array_mut)
    {
        for t in validate::V2_TYPES {
            types.push(json!(t));
        }
    }
    schema["$defs"]["payloads"]["finding.status"] = json!(["finding_id", "state"]);
    pretty(&schema)
}

/// Adds the messages `in_reply_to` and approvals point at, so a partial
/// export (`--since`, `--thread`) still validates on its own.
async fn with_ancestors(pool: &SqlitePool, mut set: Vec<Stored>) -> Result<Vec<Stored>, String> {
    let mut have: HashSet<String> = set.iter().map(|m| m.id().to_string()).collect();
    loop {
        let mut wanted = BTreeSet::new();
        for m in &set {
            let mut links = vec![m.text("in_reply_to")];
            if m.kind().starts_with("approval.") {
                links.push(m.payload("message_id"));
            }
            for id in links.into_iter().flatten() {
                if !have.contains(id) {
                    wanted.insert(id.to_string());
                }
            }
        }
        if wanted.is_empty() {
            break;
        }
        for id in wanted {
            have.insert(id.clone());
            if let Some(m) = store::get(pool, &id).await? {
                set.push(m);
            }
        }
    }
    set.sort_by_key(|m| m.seq);
    Ok(set)
}

/// What to export.
#[derive(Clone, Debug, Default)]
pub struct ExportFilter {
    /// Messages with a `seq` above this.
    pub since: Option<i64>,
    pub thread: Option<String>,
}

/// Writes the store (or part of it) as a v1 bridge root: a folder, or a zip
/// when `target` ends in `.zip`. A folder target must be new or empty.
pub async fn export(
    pool: &SqlitePool,
    target: &Path,
    filter: &ExportFilter,
) -> Result<Value, String> {
    let zip = target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if zip && target.exists() {
        return Err(format!("{} already exists", target.display()));
    }
    if !zip
        && target.exists()
        && std::fs::read_dir(target)
            .map_err(|e| io(target, e))?
            .next()
            .is_some()
    {
        return Err(format!(
            "{} is not empty; export to a new folder or a .zip",
            target.display()
        ));
    }
    let staging = if zip {
        Some(tempfile::tempdir().map_err(|e| format!("temporary folder: {e}"))?)
    } else {
        None
    };
    let root = staging.as_ref().map_or(target, |d| d.path());

    let selected = store::list(
        pool,
        &store::Query {
            since: filter.since,
            thread: filter.thread.clone(),
            limit: None,
        },
    )
    .await?;
    let messages = with_ancestors(pool, selected).await?;
    let ids: HashSet<&str> = messages.iter().map(Stored::id).collect();

    // v1 numbers each sender's messages 0, 1, 2, ... without gaps.
    let mut next: HashMap<String, u64> = HashMap::new();
    let mut agents_used = BTreeSet::new();
    let mut attachments = 0usize;
    let mut v2 = 0usize;
    for m in &messages {
        let counter = next.entry(m.from().to_string()).or_insert(0);
        let file = v1_file(&m.envelope, *counter);
        *counter += 1;
        agents_used.insert(m.from().to_string());
        if m.to() != "any" {
            agents_used.insert(m.to().to_string());
        }
        if validate::V2_TYPES.contains(&m.kind()) {
            v2 += 1;
        }
        for att in m
            .envelope
            .get("attachments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let path = att["path"].as_str().unwrap_or("");
            let from = super::attachment_file(m.id(), path)?;
            let to = root.join(path);
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
            }
            std::fs::copy(&from, &to).map_err(|e| io(&from, e))?;
            attachments += 1;
        }
        publish(
            &root
                .join("mailbox/messages")
                .join(format!("{}.json", m.id())),
            &pretty(&file),
        )?;
    }

    let receipts: Vec<store::Receipt> = store::receipts(pool, None)
        .await?
        .into_iter()
        .filter(|r| ids.contains(r.message_id.as_str()))
        .collect();
    for r in &receipts {
        agents_used.insert(r.agent.clone());
        let mut file = json!({
            "protocol": "ax.bridge.receipt",
            "schema_version": 1,
            "message_id": r.message_id,
            "agent": r.agent,
            "read_at": r.read_at,
        });
        if let Some(note) = &r.note {
            file["note"] = json!(note);
        }
        publish(
            &root
                .join("mailbox/receipts")
                .join(format!("{}.{}.json", r.message_id, r.agent)),
            &pretty(&file),
        )?;
    }
    std::fs::create_dir_all(root.join("mailbox/receipts")).map_err(|e| io(root, e))?;
    std::fs::create_dir_all(root.join("mailbox/messages")).map_err(|e| io(root, e))?;

    // agents.json: every registered agent, plus one plain entry for each agent
    // the messages name that was never registered (the validator needs them).
    let registry = store::agents(pool).await?;
    let mut agents: Vec<Value> = registry.iter().map(|a| a.record.clone()).collect();
    for id in &agents_used {
        if !registry.iter().any(|a| &a.id == id) {
            agents.push(json!({ "id": id, "name": id }));
        }
    }
    publish(
        &root.join("mailbox/agents.json"),
        &pretty(&json!({
            "protocol": "ax.bridge.agents",
            "schema_version": 1,
            "agents": agents,
        })),
    )?;
    publish(
        &root.join("protocol/schemas/message-v1.schema.json"),
        &message_schema(v2 > 0),
    )?;
    publish(
        &root.join("protocol/schemas/receipt-v1.schema.json"),
        RECEIPT_SCHEMA,
    )?;
    publish(
        &root.join("findings/findings.json"),
        &pretty(&json!({
            "protocol": "ax.bridge.findings",
            "schema_version": 1,
            "findings": [],
        })),
    )?;

    if let Some(staging) = &staging {
        write_zip(staging.path(), target)?;
    }
    let mut text = format!(
        "Exported {} message(s), {} receipt(s), {} attachment(s) and {} agent(s) to {}",
        messages.len(),
        receipts.len(),
        attachments,
        agents.len(),
        target.display()
    );
    if v2 > 0 {
        text.push_str(&format!(
            "\n{v2} finding.status message(s) are v2: the exported message schema lists that type"
        ));
    }
    Ok(json!({
        "target": target.display().to_string(),
        "format": if zip { "zip" } else { "folder" },
        "messages": messages.len(),
        "receipts": receipts.len(),
        "attachments": attachments,
        "agents": agents.len(),
        "v2Messages": v2,
        "lastSeq": messages.iter().map(|m| m.seq).max().unwrap_or(0),
        "text": text,
    }))
}

fn write_zip(dir: &Path, target: &Path) -> Result<(), String> {
    use zip::write::SimpleFileOptions;
    let file = std::fs::File::create(target).map_err(|e| io(target, e))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // Folders too: an empty `mailbox/receipts` must survive the zip, or the v1
    // validator stops on the missing folder.
    let mut entries: Vec<(PathBuf, bool)> = walkdir::WalkDir::new(dir)
        .min_depth(1)
        .into_iter()
        .filter_map(Result::ok)
        .map(|e| (e.path().to_path_buf(), e.file_type().is_dir()))
        .collect();
    entries.sort();
    for (path, is_dir) in entries {
        let rel = path
            .strip_prefix(dir)
            .map_err(|e| e.to_string())?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if is_dir {
            zip.add_directory(rel, options).map_err(|e| e.to_string())?;
            continue;
        }
        zip.start_file(rel, options).map_err(|e| e.to_string())?;
        let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
        zip.write_all(&bytes).map_err(|e| io(target, e))?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn unzip(source: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(source).map_err(|e| io(source, e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", source.display()))?;
    if archive.len() > ZIP_MAX_ENTRIES {
        return Err(format!("{} has too many entries", source.display()));
    }
    let mut used = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let raw = entry.name().map_err(|e| e.to_string())?.to_string();
        if raw.starts_with('/') || raw.contains('\\') || raw.contains(':') {
            return Err(format!("zip entry {raw} escapes the archive"));
        }
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!("zip entry {raw} escapes the archive"));
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| io(&out, e))?;
            continue;
        }
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
        }
        let mut bytes = Vec::new();
        let left = ZIP_MAX_BYTES.saturating_sub(used);
        (&mut entry)
            .take(left + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| io(&out, e))?;
        used += bytes.len() as u64;
        if used > ZIP_MAX_BYTES {
            return Err(format!("{} unpacks to more than 2 GB", source.display()));
        }
        std::fs::write(&out, bytes).map_err(|e| io(&out, e))?;
    }
    Ok(())
}

/// A v1 folder: where its mailbox is, and the root attachment paths are
/// relative to.
struct Layout {
    mailbox: PathBuf,
    root: PathBuf,
    kind: &'static str,
}

fn locate(dir: &Path) -> Option<Layout> {
    if dir.join("mailbox/messages").is_dir() {
        return Some(Layout {
            mailbox: dir.join("mailbox"),
            root: dir.to_path_buf(),
            kind: "v1 bridge root",
        });
    }
    if dir.join("messages").is_dir() {
        return Some(Layout {
            mailbox: dir.to_path_buf(),
            root: dir.parent().unwrap_or(dir).to_path_buf(),
            kind: "v1 mailbox",
        });
    }
    // A zip of a folder: one folder at the top.
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .collect();
    match entries.as_slice() {
        [only] if only.is_dir() => locate(only),
        _ => None,
    }
}

impl Layout {
    /// The file a v1 attachment path names: relative to the bridge root, or
    /// inside the mailbox folder when only the mailbox was given.
    fn attachment(&self, path: &str) -> PathBuf {
        let in_root = self.root.join(path);
        if in_root.exists() {
            return in_root;
        }
        match path.strip_prefix("mailbox/") {
            Some(rest) => self.mailbox.join(rest),
            None => in_root,
        }
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| io(path, e))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Copies the attachments of one message into the store after checking each
/// file (present, at most 20 MB, checksum as stated).
fn take_attachments(layout: &Layout, m: &Value) -> Result<usize, String> {
    let id = m["message_id"].as_str().unwrap_or("");
    let mut n = 0;
    for att in m
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let path = att["path"].as_str().unwrap_or("");
        let name = super::attachment_name(id, path)?;
        let src = layout.attachment(path);
        if !src.exists() {
            return Err(format!("attachment missing: {path}"));
        }
        if super::sha256_file(&src)? != att["sha256"].as_str().unwrap_or("") {
            return Err(format!("attachment checksum differs: {path}"));
        }
        super::store_attachment(id, &src, Some(name), None, None)?;
        n += 1;
    }
    Ok(n)
}

fn rejected(file: &str, errors: Vec<String>) -> Value {
    json!({ "file": file, "errors": errors })
}

/// Reads a v1 bridge root, mailbox folder or zip into the store. Known
/// message ids are skipped; invalid messages and receipts are reported in
/// `rejected` and not stored. The source is only read.
pub async fn import(pool: &SqlitePool, source: &Path) -> Result<Value, String> {
    if !source.exists() {
        return Err(format!("{} does not exist", source.display()));
    }
    let unpacked = if source.is_file() {
        let dir = tempfile::tempdir().map_err(|e| format!("temporary folder: {e}"))?;
        unzip(source, dir.path())?;
        Some(dir)
    } else {
        None
    };
    let dir = unpacked.as_ref().map_or(source, |d| d.path());
    let layout = locate(dir).ok_or_else(|| {
        format!(
            "{} is not a v1 bridge: no mailbox/messages or messages folder",
            source.display()
        )
    })?;

    let mut rejects = Vec::new();
    let mut agents_imported = 0;
    let agents_file = layout.mailbox.join("agents.json");
    if agents_file.exists() {
        match read_json(&agents_file) {
            Ok(doc) => {
                for record in doc["agents"].as_array().into_iter().flatten() {
                    match store::upsert_agent(pool, record).await {
                        Ok(_) => agents_imported += 1,
                        Err(e) => rejects.push(rejected("agents.json", vec![e])),
                    }
                }
            }
            Err(e) => rejects.push(rejected("agents.json", vec![e])),
        }
    }
    let known: HashSet<String> = store::agents(pool)
        .await?
        .into_iter()
        .map(|a| a.id)
        .collect();
    let registered = |a: &str| known.contains(a);

    // Read and check every message file.
    let mut found = 0;
    let mut skipped = 0;
    let mut pending: Vec<(String, Value)> = Vec::new();
    for path in json_files(&layout.mailbox.join("messages")) {
        found += 1;
        let file = format!("messages/{}", name_of(&path));
        let m = match read_json(&path) {
            Ok(m) => m,
            Err(e) => {
                rejects.push(rejected(&file, vec![e]));
                continue;
            }
        };
        let check: Option<&dyn Fn(&str) -> bool> = if known.is_empty() {
            None
        } else {
            Some(&registered)
        };
        let mut errors = validate::check_message(&m, Sequence::Required, check);
        if let Some(id) = m["message_id"].as_str() {
            if format!("{id}.json") != name_of(&path) {
                errors.push("message_id must equal the file name".into());
            }
        }
        if !errors.is_empty() {
            rejects.push(rejected(&file, errors));
            continue;
        }
        if store::exists(pool, m["message_id"].as_str().unwrap_or("")).await? {
            skipped += 1;
            continue;
        }
        pending.push((file, m));
    }
    // Oldest first; a sender's own order breaks ties.
    pending.sort_by(|(_, a), (_, b)| {
        let key = |m: &Value| {
            (
                chrono::DateTime::parse_from_rfc3339(m["created_at"].as_str().unwrap_or(""))
                    .map(|t| t.timestamp_millis())
                    .unwrap_or(0),
                m["from"]["agent"].as_str().unwrap_or("").to_string(),
                m["sequence"].as_u64().unwrap_or(0),
            )
        };
        key(a).cmp(&key(b))
    });

    // A reply can name a message that sorts later: retry until nothing moves.
    let mut imported = 0;
    let mut attachments = 0;
    let mut last_errors: BTreeMap<String, String> = BTreeMap::new();
    loop {
        let mut progress = false;
        let mut left = Vec::new();
        for (file, m) in pending {
            let result = match take_attachments(&layout, &m) {
                Ok(n) => store::insert_message(pool, m.clone(), Origin::Import, Writer::Transfer)
                    .await
                    .map(|_| n),
                Err(e) => Err(e),
            };
            match result {
                Ok(n) => {
                    imported += 1;
                    attachments += n;
                    progress = true;
                }
                Err(e) => {
                    last_errors.insert(file.clone(), e);
                    left.push((file, m));
                }
            }
        }
        pending = left;
        if pending.is_empty() || !progress {
            break;
        }
    }
    for (file, m) in &pending {
        // Files copied for a message that was not stored are not kept.
        super::drop_orphan_attachments(pool, m["message_id"].as_str().unwrap_or("")).await;
        let error = last_errors.remove(file).unwrap_or_default();
        rejects.push(rejected(file, vec![error]));
    }

    // Receipts.
    let mut receipts_found = 0;
    let mut receipts_imported = 0;
    let mut receipts_known = 0;
    for path in json_files(&layout.mailbox.join("receipts")) {
        receipts_found += 1;
        let file = format!("receipts/{}", name_of(&path));
        let r = match read_json(&path) {
            Ok(r) => r,
            Err(e) => {
                rejects.push(rejected(&file, vec![e]));
                continue;
            }
        };
        let mut errors = validate::check_receipt(&r);
        let (id, agent) = (
            r["message_id"].as_str().unwrap_or(""),
            r["agent"].as_str().unwrap_or(""),
        );
        if errors.is_empty() && name_of(&path) != format!("{id}.{agent}.json") {
            errors.push("file name must be <message_id>.<agent>.json".into());
        }
        if !errors.is_empty() {
            rejects.push(rejected(&file, errors));
            continue;
        }
        match store::insert_receipt(
            pool,
            id,
            agent,
            r["read_at"].as_str(),
            r["note"].as_str(),
            Origin::Import,
        )
        .await
        {
            Ok(true) => receipts_imported += 1,
            Ok(false) => receipts_known += 1,
            Err(e) => rejects.push(rejected(&file, vec![e])),
        }
    }

    let mut text = format!(
        "Imported {imported} of {found} message(s) ({skipped} already known), {receipts_imported} of {receipts_found} receipt(s) ({receipts_known} already known), {attachments} attachment(s), {agents_imported} agent(s) from {} ({}).",
        source.display(),
        layout.kind
    );
    if rejects.is_empty() {
        text.push_str("\nNothing rejected. The source was not changed.");
    } else {
        text.push_str(&format!("\nRejected {}:", rejects.len()));
        for r in &rejects {
            text.push_str(&format!(
                "\n  {}: {}",
                r["file"].as_str().unwrap_or(""),
                r["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
    }
    Ok(json!({
        "source": source.display().to_string(),
        "layout": layout.kind,
        "messages": {
            "found": found,
            "imported": imported,
            "skipped": skipped,
            "rejected": found - imported - skipped,
        },
        "receipts": {
            "found": receipts_found,
            "imported": receipts_imported,
            "skipped": receipts_known,
        },
        "attachments": attachments,
        "agents": agents_imported,
        "rejected": rejects,
        "text": text,
    }))
}

use super::*;
use tempfile::tempdir;

fn project() -> (tempfile::TempDir, Target) {
    let dir = tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let target = Target::project(dir.path());
    (dir, target)
}

fn keys(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn set(target: &Target, desired: &[&str], options: PlanOptions) -> ApplyReport {
    let plan = plan(target, &keys(desired), "custom", options).unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.blocked);
    apply(target, &plan).unwrap()
}

fn file_of(target: &Target, key: &str) -> PathBuf {
    let c = find(target.scope(), key).unwrap();
    target.policy_root().join(&c.primary().rel)
}

fn kept_of(target: &Target, key: &str) -> PathBuf {
    let c = find(target.scope(), key).unwrap();
    target.inactive_root().join(&c.primary().rel)
}

fn active_files(target: &Target) -> usize {
    let root = target.policy_root();
    ["rules", "skills"]
        .iter()
        .map(|sub| {
            walk(&root.join(sub))
                .into_iter()
                .filter(|p| p.is_file())
                .count()
        })
        .sum()
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

const RULE: &str = "rule:utf8-no-bom";
const SKILL: &str = "skill:startup";
const OTHER: &str = "rule:kubernetes-safety";

// ---------------------------------------------------------------------------
// Catalog and profiles

#[test]
fn the_catalog_lists_every_bundled_item_once() {
    let project = catalog(SeedScope::Project);
    let mut seen = BTreeSet::new();
    for c in project {
        assert!(seen.insert(&c.key), "{} twice", c.key);
        assert!(!c.description.is_empty(), "{} has no description", c.key);
        assert!(!c.files.is_empty());
    }
    for t in crate::seed::project_templates() {
        assert!(
            project.iter().any(|c| c.files.iter().any(|f| f == t.rel)),
            "{} is not in the catalog",
            t.rel
        );
    }
    let machine = catalog(SeedScope::Machine);
    assert!(machine.iter().any(|c| c.key == "rule:old-coder-mandatory"));
    assert!(machine.iter().any(|c| c.key == "skill:review-loop"));
}

#[test]
fn recommended_is_a_subset_and_full_is_everything() {
    let current = Selection::default();
    let rec = profile_keys(Profile::Recommended, SeedScope::Project, &current);
    let full = profile_keys(Profile::Full, SeedScope::Project, &current);
    assert!(!rec.is_empty());
    assert!(rec.is_subset(&full));
    assert!(rec.len() < full.len());
    assert_eq!(full.len(), catalog(SeedScope::Project).len());
    assert!(profile_keys(Profile::Clean, SeedScope::Project, &current).is_empty());
    for key in RECOMMENDED {
        assert!(
            find(SeedScope::Project, key).is_some() || find(SeedScope::Machine, key).is_some(),
            "recommended {key} is not bundled"
        );
    }
}

#[test]
fn profiles_parse_with_their_aliases() {
    assert_eq!(Profile::parse("Clean").unwrap(), Profile::Clean);
    assert_eq!(Profile::parse("all").unwrap(), Profile::Full);
    assert_eq!(Profile::parse("keep").unwrap(), Profile::Existing);
    assert!(Profile::parse("everything").is_err());
}

#[test]
fn ids_resolve_with_or_without_a_kind() {
    assert_eq!(
        resolve_key(SeedScope::Project, None, "utf8-no-bom").unwrap(),
        RULE
    );
    assert_eq!(
        resolve_key(SeedScope::Project, Some(ComponentKind::Skill), "startup").unwrap(),
        SKILL
    );
    // `subagents` is both a rule and a skill.
    let err = resolve_key(SeedScope::Project, None, "subagents").unwrap_err();
    assert!(
        err.contains("rule:subagents") && err.contains("skill:subagents"),
        "{err}"
    );
    assert!(resolve_key(SeedScope::Project, None, "no-such-thing").is_err());
}

// ---------------------------------------------------------------------------
// Clean install

#[test]
fn a_clean_project_has_no_optional_files_and_no_selection_entries() {
    let (_dir, target) = project();
    select_profile(&target, Profile::Clean).unwrap();
    let report = reconcile(&target).unwrap();
    assert!(!report.changed(), "{report:?}");
    assert_eq!(active_files(&target), 0);
    let selection = read_selection(&target).unwrap();
    assert_eq!(selection.profile, "clean");
    assert!(selection.enabled_keys().is_empty());
    let status = status(&target).unwrap();
    assert_eq!(
        status.counts.rules_enabled + status.counts.skills_enabled,
        0
    );
    assert!(status
        .components
        .iter()
        .all(|c| c.state == Activation::Available));
}

#[test]
fn a_project_without_ax_reads_clean_and_writes_nothing() {
    let dir = tempdir().unwrap();
    let target = Target::project(dir.path());
    assert_eq!(ensure_selection(&target).unwrap(), Selection::default());
    assert!(!reconcile(&target).unwrap().changed());
    assert!(!dir.path().join(".ax").exists());
}

#[test]
fn a_clean_machine_gets_no_global_rules_or_skills() {
    let dir = tempdir().unwrap();
    let target = Target::Machine {
        home: dir.path().to_path_buf(),
    };
    std::fs::create_dir_all(dir.path().join(".cursor")).unwrap();
    select_profile(&target, Profile::Clean).unwrap();
    assert!(!reconcile(&target).unwrap().changed());
    assert_eq!(active_files(&target), 0);
    assert!(walk(&dir.path().join(".cursor/skills")).is_empty());
}

#[cfg(unix)]
#[test]
fn switching_a_skill_off_removes_its_cursor_link_and_keeps_real_folders() {
    let (dir, target) = project();
    set(&target, &["skill:tdd"], PlanOptions::default());
    let skill_dir = file_of(&target, "skill:tdd")
        .parent()
        .unwrap()
        .to_path_buf();
    let cursor = dir.path().join(".cursor/skills");
    std::fs::create_dir_all(&cursor).unwrap();
    std::os::unix::fs::symlink(&skill_dir, cursor.join("tdd")).unwrap();
    std::fs::create_dir_all(cursor.join("mine")).unwrap();

    let report = set(&target, &[], PlanOptions::default());
    assert!(!cursor.join("tdd").symlink_metadata().is_ok(), "{report:?}");
    assert_eq!(report.unlinked.len(), 1, "{report:?}");
    assert!(
        cursor.join("mine").is_dir(),
        "a real folder is never removed"
    );
}

// ---------------------------------------------------------------------------
// Activate / deactivate

#[test]
fn recommended_writes_exactly_the_recommended_files() {
    let (_dir, target) = project();
    select_profile(&target, Profile::Recommended).unwrap();
    let report = reconcile(&target).unwrap();
    let rec = profile_keys(
        Profile::Recommended,
        SeedScope::Project,
        &Selection::default(),
    );
    assert_eq!(report.written.iter().cloned().collect::<BTreeSet<_>>(), rec);
    assert!(file_of(&target, RULE).is_file());
    assert!(!file_of(&target, OTHER).exists());
}

#[test]
fn disabling_an_unmodified_item_removes_it_and_enabling_writes_it_again() {
    let (_dir, target) = project();
    set(&target, &[RULE, SKILL], PlanOptions::default());
    assert!(file_of(&target, RULE).is_file());
    let off = set(&target, &[SKILL], PlanOptions::default());
    assert_eq!(off.removed, vec![RULE.to_string()]);
    assert!(!file_of(&target, RULE).exists());
    assert!(!kept_of(&target, RULE).exists());
    let on = set(&target, &[RULE, SKILL], PlanOptions::default());
    assert_eq!(on.written, vec![RULE.to_string()]);
    let template = &find(SeedScope::Project, RULE).unwrap().bodies[0].body;
    assert_eq!(
        &std::fs::read_to_string(file_of(&target, RULE)).unwrap(),
        template
    );
}

#[test]
fn disabling_a_modified_item_keeps_the_users_text_and_enabling_brings_it_back() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    let path = file_of(&target, RULE);
    let edited = format!(
        "{}\nOur team note.\n",
        std::fs::read_to_string(&path).unwrap()
    );
    std::fs::write(&path, &edited).unwrap();
    assert!(status(&target)
        .unwrap()
        .components
        .iter()
        .any(|c| c.component.key == RULE && c.modified));

    let off = set(&target, &[], PlanOptions::default());
    assert_eq!(off.kept_inactive, vec![RULE.to_string()]);
    assert!(!path.exists());
    let kept = std::fs::read_to_string(kept_of(&target, RULE)).unwrap();
    assert!(kept.contains("Our team note."));
    assert!(kept.contains("enabled: false"));
    let row = status(&target).unwrap();
    let row = row
        .components
        .iter()
        .find(|c| c.component.key == RULE)
        .unwrap();
    assert_eq!(row.state, Activation::Disabled);
    assert!(row.modified);

    let on = set(&target, &[RULE], PlanOptions::default());
    assert_eq!(on.restored, vec![RULE.to_string()]);
    let back = std::fs::read_to_string(&path).unwrap();
    assert_eq!(back, edited, "the user's text comes back unchanged");
    assert!(!kept_of(&target, RULE).exists());
}

#[test]
fn a_second_kept_copy_never_overwrites_the_first() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    let path = file_of(&target, RULE);
    std::fs::write(&path, "---\nid: utf8-no-bom\n---\nfirst edit\n").unwrap();
    set(&target, &[], PlanOptions::default());
    // The user recreates the rule by hand and it gets switched off again.
    std::fs::write(&path, "---\nid: utf8-no-bom\n---\nsecond edit\n").unwrap();
    reconcile(&target).unwrap();
    let kept_dir = kept_of(&target, RULE).parent().unwrap().to_path_buf();
    let texts: Vec<String> = walk(&kept_dir)
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    assert!(texts.iter().any(|t| t.contains("first edit")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("second edit")), "{texts:?}");
}

#[test]
fn never_selected_items_and_unmanaged_files_are_left_alone() {
    let (dir, target) = project();
    let own = dir.path().join(".agents/rules/our-own.mdc");
    let same_id = file_of(&target, OTHER);
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "---\nid: our-own\n---\nmine\n").unwrap();
    std::fs::write(&same_id, "---\nid: kubernetes-safety\n---\nour version\n").unwrap();
    // A migrated project picks the rule up as enabled; a fresh Clean
    // selection that never named it must not touch it either way.
    let selection = Selection::default();
    write_selection(&target, &selection).unwrap();
    set(&target, &[RULE], PlanOptions::default());
    set(&target, &[], PlanOptions::default());
    assert_eq!(
        std::fs::read_to_string(&own).unwrap(),
        "---\nid: our-own\n---\nmine\n"
    );
    assert_eq!(
        std::fs::read_to_string(&same_id).unwrap(),
        "---\nid: kubernetes-safety\n---\nour version\n"
    );
}

#[test]
fn applying_the_same_plan_twice_changes_nothing_the_second_time() {
    let (_dir, target) = project();
    set(&target, &[RULE, SKILL], PlanOptions::default());
    let again = plan(
        &target,
        &keys(&[RULE, SKILL]),
        "custom",
        PlanOptions::default(),
    )
    .unwrap();
    assert!(again.is_noop(), "{again:?}");
    assert!(!apply(&target, &again).unwrap().changed());
    assert!(!reconcile(&target).unwrap().changed());
}

#[test]
fn a_file_the_user_deleted_stays_deleted_until_they_enable_it_again() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    let path = file_of(&target, RULE);
    std::fs::remove_file(&path).unwrap();
    crate::history::note_removed(&target.history_path(), "rule", "rules/utf8-no-bom.mdc").unwrap();
    let passive = reconcile(&target).unwrap();
    assert_eq!(passive.missing, vec![RULE.to_string()]);
    assert!(!path.exists());
    let row = status(&target).unwrap();
    assert!(row
        .components
        .iter()
        .any(|c| c.component.key == RULE && c.missing));
    let explicit = plan(&target, &keys(&[RULE]), "custom", PlanOptions::default()).unwrap();
    assert_eq!(explicit.activate, vec![RULE.to_string()]);
    apply(&target, &explicit).unwrap();
    assert!(path.is_file());
}

#[test]
fn an_unknown_key_is_an_error_and_writes_nothing() {
    let (_dir, target) = project();
    let err = plan(
        &target,
        &keys(&["rule:nope"]),
        "custom",
        PlanOptions::default(),
    )
    .unwrap_err();
    assert!(err.contains("rule:nope"), "{err}");
    assert!(read_selection(&target).is_none());
}

// ---------------------------------------------------------------------------
// Recovery and concurrency

#[test]
fn an_interrupted_apply_is_finished_by_the_next_reconcile() {
    let (_dir, target) = project();
    set(&target, &[RULE, SKILL], PlanOptions::default());
    // The selection was saved, then the process died before the files moved.
    let mut selection = read_selection(&target).unwrap();
    selection.set(RULE, false, 1);
    selection.set(OTHER, true, 1);
    write_selection(&target, &selection).unwrap();
    let report = reconcile(&target).unwrap();
    assert_eq!(report.removed, vec![RULE.to_string()]);
    assert_eq!(report.written, vec![OTHER.to_string()]);
    assert!(!reconcile(&target).unwrap().changed());
}

#[test]
fn concurrent_applies_end_in_one_consistent_state() {
    let (_dir, target) = project();
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let target = target.clone();
            std::thread::spawn(move || {
                let desired = if i % 2 == 0 {
                    vec![RULE]
                } else {
                    vec![RULE, SKILL]
                };
                let p = plan(&target, &keys(&desired), "custom", PlanOptions::default()).unwrap();
                apply(&target, &p).unwrap();
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let selection = read_selection(&target).unwrap();
    assert_eq!(selection.get(RULE), Some(true));
    let skill_on = selection.get(SKILL) == Some(true);
    assert_eq!(file_of(&target, SKILL).is_file(), skill_on);
    assert!(!reconcile(&target).unwrap().changed());
}

// ---------------------------------------------------------------------------
// Upgrades

#[test]
fn an_unchanged_file_ax_wrote_is_upgraded_and_an_edited_one_is_not() {
    let (_dir, target) = project();
    set(&target, &[RULE, OTHER], PlanOptions::default());
    // Pretend an older ax wrote both files.
    let mut lock = read_lock(&target);
    for key in [RULE, OTHER] {
        let c = find(SeedScope::Project, key).unwrap();
        let old = format!("---\nid: {}\n---\nolder seed\n", c.id);
        std::fs::write(file_of(&target, key), &old).unwrap();
        lock.components
            .get_mut(key)
            .unwrap()
            .files
            .insert(c.primary().rel.clone(), content_hash(&old));
    }
    write_lock(&target, &lock).unwrap();
    // The user then edits one of them.
    std::fs::write(
        file_of(&target, OTHER),
        "---\nid: kubernetes-safety\n---\nours\n",
    )
    .unwrap();
    let report = reconcile(&target).unwrap();
    assert_eq!(report.upgraded, vec![RULE.to_string()]);
    let template = &find(SeedScope::Project, RULE).unwrap().bodies[0].body;
    assert_eq!(
        &std::fs::read_to_string(file_of(&target, RULE)).unwrap(),
        template
    );
    assert!(std::fs::read_to_string(file_of(&target, OTHER))
        .unwrap()
        .contains("ours"));
}

// ---------------------------------------------------------------------------
// Dependencies

fn machine() -> (tempfile::TempDir, Target) {
    let dir = tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax/global_policy")).unwrap();
    let target = Target::Machine {
        home: dir.path().to_path_buf(),
    };
    (dir, target)
}

const NEEDS: &str = "rule:old-coder-mandatory";
const NEEDED: &str = "skill:old-coder";

#[test]
fn the_machine_catalog_knows_the_old_coder_dependency() {
    let c = find(SeedScope::Machine, NEEDS).unwrap();
    assert!(c.requires.contains(&NEEDED.to_string()), "{:?}", c.requires);
    assert!(find(SeedScope::Machine, NEEDED).is_some());
}

#[test]
fn enabling_without_a_dependency_is_blocked_and_with_deps_adds_it() {
    let (_dir, target) = machine();
    let before = ensure_selection(&target).unwrap();
    let blocked = plan(&target, &keys(&[NEEDS]), "custom", PlanOptions::default()).unwrap();
    assert!(blocked.is_blocked());
    assert!(apply(&target, &blocked).is_err());
    assert_eq!(
        ensure_selection(&target).unwrap(),
        before,
        "a blocked plan saves nothing"
    );
    assert!(!target.config_path().exists());
    assert_eq!(active_files(&target), 0);

    let with = plan(
        &target,
        &keys(&[NEEDS]),
        "custom",
        PlanOptions {
            with_deps: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!with.is_blocked(), "{:?}", with.blocked);
    assert_eq!(with.added_dependencies, vec![NEEDED.to_string()]);
    apply(&target, &with).unwrap();
    assert!(file_of(&target, NEEDS).is_file());
    assert!(file_of(&target, NEEDED).is_file());
}

#[test]
fn disabling_a_dependency_is_blocked_and_cascade_disables_the_dependant() {
    let (_dir, target) = machine();
    set(&target, &[NEEDS, NEEDED], PlanOptions::default());
    let blocked = plan(&target, &keys(&[NEEDS]), "custom", PlanOptions::default()).unwrap();
    assert!(
        blocked.blocked.iter().any(|b| b.key == NEEDED),
        "{:?}",
        blocked.blocked
    );

    let cascade = plan(
        &target,
        &keys(&[NEEDS]),
        "custom",
        PlanOptions {
            cascade: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!cascade.is_blocked(), "{:?}", cascade.blocked);
    assert_eq!(cascade.cascaded, vec![NEEDS.to_string()]);
    apply(&target, &cascade).unwrap();
    assert!(!file_of(&target, NEEDS).exists());
    assert!(!file_of(&target, NEEDED).exists());
}

#[test]
fn a_users_own_skill_satisfies_a_dependency() {
    let (_dir, target) = machine();
    let own = target.policy_root().join("skills/old-coder/SKILL.md");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "---\nname: old-coder\n---\nours\n").unwrap();
    // The bundled skill is not in the catalog-free case here, but a user
    // file with the needed id still counts for an unbundled dependency.
    assert!(user_item_exists(&target, NEEDED));
}

#[test]
fn cycles_are_detected() {
    let graph: BTreeMap<&str, Vec<&str>> = [
        ("a", vec!["b"]),
        ("b", vec!["c"]),
        ("c", vec!["a"]),
        ("d", vec!["a"]),
        ("e", vec![]),
    ]
    .into_iter()
    .collect();
    let cycles = cycles_in(&graph);
    assert_eq!(cycles, keys(&["a", "b", "c"]));
    assert!(dependency_cycles(SeedScope::Project).is_empty());
    assert!(dependency_cycles(SeedScope::Machine).is_empty());
}

// ---------------------------------------------------------------------------
// Migration

#[test]
fn migration_keeps_what_an_existing_project_has_and_is_idempotent() {
    let (_dir, target) = project();
    // An install from before selections: two templates on disk, one switched
    // off into the inactive folder, one deleted (history says removed).
    for key in [RULE, SKILL] {
        let c = find(SeedScope::Project, key).unwrap();
        for f in &c.bodies {
            let p = target.policy_root().join(&f.rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, &f.body).unwrap();
        }
    }
    let kept = kept_of(&target, OTHER);
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(
        &kept,
        "---\nid: kubernetes-safety\nenabled: false\n---\nx\n",
    )
    .unwrap();
    crate::history::note_removed(&target.history_path(), "rule", "rules/docker-images.mdc")
        .unwrap();

    let first = ensure_selection(&target).unwrap();
    assert_eq!(first.profile, "existing");
    assert_eq!(first.get(RULE), Some(true));
    assert_eq!(first.get(SKILL), Some(true));
    assert_eq!(first.get(OTHER), Some(false));
    assert_eq!(first.get("rule:docker-images"), Some(false));
    assert_eq!(first.get("rule:design-tokens"), None);
    // Nothing on disk changes, and a second run reads the same selection.
    let report = reconcile(&target).unwrap();
    assert!(!report.changed(), "{report:?}");
    assert_eq!(ensure_selection(&target).unwrap(), first);
    assert!(kept.is_file());
}

#[test]
fn an_empty_existing_project_migrates_to_clean() {
    let (_dir, target) = project();
    let selection = ensure_selection(&target).unwrap();
    assert_eq!(selection.profile, "clean");
    assert!(selection.enabled_keys().is_empty());
}

#[test]
fn new_components_stay_off_unless_auto_enable_new_is_set() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    // Make OTHER look like a component a newer ax added.
    let mut lock = read_lock(&target);
    lock.seen.remove(OTHER);
    write_lock(&target, &lock).unwrap();
    assert_eq!(ensure_selection(&target).unwrap().get(OTHER), None);
    let mut selection = read_selection(&target).unwrap();
    selection.auto_enable_new = true;
    write_selection(&target, &selection).unwrap();
    assert_eq!(ensure_selection(&target).unwrap().get(OTHER), Some(true));
}

// ---------------------------------------------------------------------------
// Other writers, replication, export/import

#[test]
fn a_choice_made_elsewhere_lands_in_the_selection() {
    let (dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    note_user_choice(dir.path(), ComponentKind::Rule, "utf8-no-bom", false);
    let selection = read_selection(&target).unwrap();
    assert_eq!(selection.get(RULE), Some(false));
    assert_eq!(selection.profile, "custom");
    // Ids outside the catalog are not the selection's business.
    note_user_choice(dir.path(), ComponentKind::Rule, "our-own", false);
    assert!(!read_selection(&target)
        .unwrap()
        .rules
        .contains_key("our-own"));
}

#[test]
fn a_replica_cannot_bring_back_a_disabled_bundled_item() {
    let (dir, target) = project();
    set(&target, &[SKILL], PlanOptions::default());
    set(&target, &[], PlanOptions::default());
    assert!(blocks_replica_item(
        dir.path(),
        ComponentKind::Skill,
        "startup"
    ));
    assert!(!blocks_replica_item(
        dir.path(),
        ComponentKind::Rule,
        "utf8-no-bom"
    ));
    assert!(!blocks_replica_item(
        dir.path(),
        ComponentKind::Rule,
        "our-own"
    ));
}

#[test]
fn export_and_import_round_trip() {
    let (_dir, target) = project();
    set(&target, &[RULE, SKILL], PlanOptions::default());
    set(&target, &[SKILL], PlanOptions::default());
    let exported = export(&target).unwrap();
    assert_eq!(exported.rules, Vec::<String>::new());
    assert_eq!(exported.skills, vec!["startup".to_string()]);
    assert_eq!(exported.disabled_rules, vec!["utf8-no-bom".to_string()]);
    let text = serde_json::to_string(&exported).unwrap();

    let (_other_dir, other) = project();
    let parsed: SelectionExport = serde_json::from_str(&text).unwrap();
    let (desired, unknown) = desired_from_export(SeedScope::Project, &parsed).unwrap();
    assert!(unknown.is_empty());
    let p = plan(&other, &desired, &parsed.profile, PlanOptions::default()).unwrap();
    apply(&other, &p).unwrap();
    assert_eq!(
        read_selection(&other).unwrap().enabled_keys(),
        keys(&[SKILL])
    );
    assert!(file_of(&other, SKILL).is_file());
}

#[test]
fn an_export_from_a_newer_ax_imports_what_it_knows() {
    let export = SelectionExport {
        format: EXPORT_FORMAT.into(),
        schema_version: SCHEMA_VERSION,
        scope: SeedScope::Project,
        profile: "custom".into(),
        rules: vec!["utf8-no-bom".into(), "from-the-future".into()],
        skills: vec![],
        disabled_rules: vec![],
        disabled_skills: vec![],
    };
    let (desired, unknown) = desired_from_export(SeedScope::Project, &export).unwrap();
    assert_eq!(desired, keys(&[RULE]));
    assert_eq!(unknown, vec!["rule:from-the-future".to_string()]);
    let bad = SelectionExport {
        format: "other".into(),
        ..export
    };
    assert!(desired_from_export(SeedScope::Project, &bad).is_err());
}

#[test]
fn the_enabled_line_is_added_and_removed_without_touching_the_body() {
    let text = "---\nid: x\nlevel: INFO\n---\n\nbody\n";
    let off = set_enabled_line(text, false);
    assert!(off.starts_with("---\nenabled: false\n"), "{off}");
    assert!(off.ends_with("\n---\n\nbody\n"));
    assert_eq!(set_enabled_line(&off, true), text);
    assert_eq!(set_enabled_line(&set_enabled_line(&off, false), true), text);
}

// ---------------------------------------------------------------------------
// Requests (CLI, MCP tool and ax-admin share this entry point)

#[test]
fn a_request_enables_and_disables_on_top_of_the_current_selection() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    let request = Request {
        enable: vec!["startup".into()],
        disable: vec!["utf8-no-bom".into()],
        ..Default::default()
    };
    let p = plan_request(&target, &request, None).unwrap();
    assert_eq!(p.activate, vec![SKILL.to_string()]);
    assert_eq!(p.deactivate, vec![RULE.to_string()]);
    assert_eq!(p.profile, "custom");
}

#[test]
fn a_profile_request_keeps_its_name_and_extra_ids_make_it_custom() {
    let (_dir, target) = project();
    let rec = plan_request(
        &target,
        &Request {
            profile: Some("recommended".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(rec.profile, "recommended");
    let more = plan_request(
        &target,
        &Request {
            profile: Some("recommended".into()),
            enable: vec![OTHER.into()],
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(more.profile, "custom");
    assert!(more.enabled_after.contains(&OTHER.to_string()));
}

#[test]
fn all_of_one_kind_leaves_the_other_kind_alone() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    let p = plan_request(
        &target,
        &Request {
            enable_all: Some("skill".into()),
            ..Default::default()
        },
        Some(ComponentKind::Skill),
    )
    .unwrap();
    let skills = catalog(SeedScope::Project)
        .iter()
        .filter(|c| c.kind == ComponentKind::Skill)
        .count();
    assert_eq!(p.activate.len(), skills);
    assert!(p.keep.contains(&RULE.to_string()));
    let off = plan_request(
        &target,
        &Request {
            disable_all: Some("rules".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(off.deactivate, vec![RULE.to_string()]);
}

#[test]
fn a_kind_narrows_bare_ids_and_rejects_the_other_kind() {
    let (_dir, target) = project();
    let p = plan_request(
        &target,
        &Request {
            enable: vec!["subagents".into()],
            ..Default::default()
        },
        Some(ComponentKind::Skill),
    )
    .unwrap();
    assert_eq!(p.activate, vec!["skill:subagents".to_string()]);
    let err = plan_request(
        &target,
        &Request {
            enable: vec!["rule:subagents".into()],
            ..Default::default()
        },
        Some(ComponentKind::Skill),
    )
    .unwrap_err();
    assert!(err.contains("not a skill"), "{err}");
}

#[test]
fn only_startup_has_a_core_notice() {
    let notice = core_skill_notice("startup").unwrap();
    assert!(notice.contains("ax_preflight"));
    assert!(core_skill_notice("tdd").is_none());
}

/// T-011: install and init switch `policy-lives-in-ax` on for every machine,
/// a clean one too, but never against a choice the user made.
#[test]
fn policy_lives_in_ax_is_seeded_unless_the_user_switched_it_off() {
    let dir = tempdir().unwrap();
    let target = Target::Machine {
        home: dir.path().to_path_buf(),
    };
    let key = crate::seed::POLICY_LIVES_IN_AX_KEY;
    assert_eq!(enable_if_undecided(&target, &[key]).unwrap(), vec![key]);
    reconcile(&target).unwrap();
    let file = file_of(&target, key);
    assert!(file.is_file());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("level: CRITICAL") && text.contains("alwaysApply: true"));
    // Decided already: a second call changes nothing.
    assert!(enable_if_undecided(&target, &[key]).unwrap().is_empty());

    // Switched off by the user: it stays off.
    let other = tempdir().unwrap();
    let off = Target::Machine {
        home: other.path().to_path_buf(),
    };
    let mut selection = ensure_selection(&off).unwrap();
    selection.set(key, false, 1);
    std::fs::create_dir_all(off.policy_root()).unwrap();
    write_selection(&off, &selection).unwrap();
    assert!(enable_if_undecided(&off, &[key]).unwrap().is_empty());
    reconcile(&off).unwrap();
    assert!(!file_of(&off, key).exists());
    // An unknown key is ignored.
    assert!(enable_if_undecided(&off, &["rule:no-such-rule"])
        .unwrap()
        .is_empty());
}

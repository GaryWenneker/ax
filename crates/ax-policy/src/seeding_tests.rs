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
    let c = find_for(target.scope(), audiences(target), key).unwrap();
    target.policy_root().join(&c.primary().rel)
}

fn kept_of(target: &Target, key: &str) -> PathBuf {
    let c = find_for(target.scope(), audiences(target), key).unwrap();
    target.inactive_root().join(&c.primary().rel)
}

/// The opt-in to `internal` components (ADR-010) in a target's config.
const OPT_IN: &str = r#"{"instructions": {"audience": ["customer", "internal"]}}"#;

/// The seven ax-repository rules P01-D F308 lists, `audience: internal`.
const INTERNAL_KEYS: [&str; 7] = [
    "rule:codegraph-parity",
    "rule:docs-with-features",
    "rule:dutch-pr-comments",
    "rule:install-version-resolution",
    "rule:old-coder-mandatory",
    "rule:release-all-platforms",
    "rule:web-ui-rebuild",
];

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
    // Since P03-R03 the full list is the opted-in catalog: the customer
    // catalog leaves the `internal` templates out (ADR-010, P01-D F308).
    let project = catalog_for(SeedScope::Project, Audiences::WITH_INTERNAL);
    let mut seen = BTreeSet::new();
    for c in project {
        assert!(seen.insert(&c.key), "{} twice", c.key);
        assert!(!c.description.is_empty(), "{} has no description", c.key);
        assert!(!c.files.is_empty());
        assert!(c.warnings.is_empty(), "{}: {:?}", c.key, c.warnings);
    }
    for t in crate::seed::project_templates() {
        assert!(
            project.iter().any(|c| c.files.iter().any(|f| f == t.rel)),
            "{} is not in the catalog",
            t.rel
        );
    }
    let machine = catalog_for(SeedScope::Machine, Audiences::WITH_INTERNAL);
    assert!(machine.iter().any(|c| c.key == "rule:old-coder-mandatory"));
    assert!(machine.iter().any(|c| c.key == "skill:review-loop"));
    let customer_machine = catalog(SeedScope::Machine);
    assert!(!customer_machine
        .iter()
        .any(|c| c.key == "rule:old-coder-mandatory"));
    assert!(customer_machine
        .iter()
        .any(|c| c.key == "skill:review-loop"));
}

#[test]
fn exactly_the_seven_ax_repository_rules_are_internal() {
    let mut internal: Vec<String> = [SeedScope::Project, SeedScope::Machine]
        .into_iter()
        .flat_map(|scope| catalog_for(scope, Audiences::WITH_INTERNAL))
        .filter(|c| c.audience == Audience::Internal)
        .map(|c| c.key.clone())
        .collect();
    internal.sort();
    assert_eq!(internal, INTERNAL_KEYS);
    for scope in [SeedScope::Project, SeedScope::Machine] {
        let customer = catalog(scope);
        assert!(customer.iter().all(|c| c.audience == Audience::Customer));
        assert_eq!(
            catalog_for(scope, Audiences::WITH_INTERNAL).len() - customer.len(),
            INTERNAL_KEYS
                .iter()
                .filter(|k| find_for(scope, Audiences::WITH_INTERNAL, k).is_some())
                .count()
        );
    }
}

#[test]
fn internal_templates_are_left_out_of_every_profile_without_opt_in() {
    let current = Selection::default();
    for scope in [SeedScope::Project, SeedScope::Machine] {
        for profile in Profile::ALL {
            for keys in [
                profile_keys(profile, scope, &current),
                profile_keys_for(profile, scope, Audiences::CUSTOMER, &current),
            ] {
                for key in INTERNAL_KEYS {
                    assert!(!keys.contains(key), "{} {key}", profile.as_str());
                }
            }
        }
        let full = profile_keys_for(Profile::Full, scope, Audiences::WITH_INTERNAL, &current);
        for key in INTERNAL_KEYS {
            if find_for(scope, Audiences::WITH_INTERNAL, key).is_some() {
                assert!(full.contains(key), "{key}: opted-in full lacks it");
            }
        }
        // Recommended never holds them, opted in or not.
        let rec = profile_keys_for(
            Profile::Recommended,
            scope,
            Audiences::WITH_INTERNAL,
            &current,
        );
        assert!(INTERNAL_KEYS.iter().all(|k| !rec.contains(*k)));
    }
}

#[test]
fn a_customer_full_profile_writes_no_internal_rule_and_an_opted_in_one_does() {
    let (dir, target) = project();
    select_profile(&target, Profile::Full).unwrap();
    reconcile(&target).unwrap();
    let rules = target.policy_root().join("rules");
    for key in INTERNAL_KEYS {
        let id = key.trim_start_matches("rule:");
        assert!(!rules.join(format!("{id}.mdc")).exists(), "{id}");
    }
    assert!(rules.join("utf8-no-bom.mdc").is_file());
    // A customer cannot name an internal rule either.
    let err = plan_request(
        &target,
        &Request {
            enable: vec!["web-ui-rebuild".into()],
            ..Default::default()
        },
        None,
    )
    .unwrap_err();
    assert!(err.contains("no bundled project rule or skill"), "{err}");

    std::fs::write(dir.path().join("ax.json"), {
        let mut config: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("ax.json")).unwrap())
                .unwrap();
        config["instructions"] = serde_json::json!({"audience": ["customer", "internal"]});
        config.to_string()
    })
    .unwrap();
    assert!(audiences(&target).includes(Audience::Internal));
    select_profile(&target, Profile::Full).unwrap();
    reconcile(&target).unwrap();
    assert!(rules.join("web-ui-rebuild.mdc").is_file());
    assert!(rules.join("dutch-pr-comments.mdc").is_file());
}

#[test]
fn the_audience_frontmatter_is_read_with_customer_as_the_default() {
    let component = |frontmatter: &str| {
        component_from_files(
            "rules/demo.mdc",
            vec![ComponentFile {
                rel: "rules/demo.mdc".into(),
                body: format!("---\nid: demo\nlevel: INFO\n{frontmatter}---\n\n# Demo\n"),
            }],
            Origin::Template,
            SeedScope::Project,
            false,
        )
        .unwrap()
    };
    let absent = component("");
    assert_eq!(absent.audience, Audience::Customer);
    assert!(absent.warnings.is_empty());
    assert_eq!(
        component("audience: internal\n").audience,
        Audience::Internal
    );
    assert_eq!(
        component("audience: \"customer\"\n").audience,
        Audience::Customer
    );
    let unknown = component("audience: internals\n");
    assert_eq!(unknown.audience, Audience::Customer, "never internal");
    assert_eq!(unknown.warnings.len(), 1);
    assert!(unknown.warnings[0].contains("rules/demo.mdc"));
    assert!(unknown.warnings[0].contains("internals"));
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

/// A machine that opted in to `internal` components: the dependency example
/// below, `old-coder-mandatory`, is `audience: internal` since P03-R03.
fn machine() -> (tempfile::TempDir, Target) {
    let dir = tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax/global_policy")).unwrap();
    std::fs::write(dir.path().join(".ax/config.json"), OPT_IN).unwrap();
    let target = Target::Machine {
        home: dir.path().to_path_buf(),
    };
    (dir, target)
}

const NEEDS: &str = "rule:old-coder-mandatory";
const NEEDED: &str = "skill:old-coder";

#[test]
fn the_machine_catalog_knows_the_old_coder_dependency() {
    let c = find_for(SeedScope::Machine, Audiences::WITH_INTERNAL, NEEDS).unwrap();
    assert!(c.requires.contains(&NEEDED.to_string()), "{:?}", c.requires);
    assert!(find(SeedScope::Machine, NEEDED).is_some());
    // Without the opt-in the rule is not in the machine catalog at all.
    assert!(find(SeedScope::Machine, NEEDS).is_none());
}

#[test]
fn enabling_without_a_dependency_is_blocked_and_with_deps_adds_it() {
    let (_dir, target) = machine();
    let before = ensure_selection(&target).unwrap();
    let config = std::fs::read_to_string(target.config_path()).unwrap();
    let blocked = plan(&target, &keys(&[NEEDS]), "custom", PlanOptions::default()).unwrap();
    assert!(blocked.is_blocked());
    assert!(apply(&target, &blocked).is_err());
    assert_eq!(
        ensure_selection(&target).unwrap(),
        before,
        "a blocked plan saves nothing"
    );
    // The config holds only the opt-in (P03-R03); before, it did not exist.
    assert_eq!(
        std::fs::read_to_string(target.config_path()).unwrap(),
        config
    );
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
    for audiences in [Audiences::CUSTOMER, Audiences::WITH_INTERNAL] {
        assert!(dependency_cycles(SeedScope::Project, audiences).is_empty());
        assert!(dependency_cycles(SeedScope::Machine, audiences).is_empty());
    }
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
    let (desired, unknown) = desired_from_export(&other, &parsed).unwrap();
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
    let (_dir, target) = project();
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
    let (desired, unknown) = desired_from_export(&target, &export).unwrap();
    assert_eq!(desired, keys(&[RULE]));
    assert_eq!(unknown, vec!["rule:from-the-future".to_string()]);
    let bad = SelectionExport {
        format: "other".into(),
        ..export
    };
    assert!(desired_from_export(&target, &bad).is_err());
}

// ---------------------------------------------------------------------------
// Orphaned internal components (P03-R05-F06) and audience-aware import (F15)

/// Switch a project's opt-in to `internal` components on or off, keeping the
/// rest of its `ax.json`.
fn set_internal(dir: &Path, internal: bool) {
    let path = dir.join("ax.json");
    let mut config: serde_json::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if internal {
        config["instructions"] = serde_json::json!({"audience": ["customer", "internal"]});
    } else if let Some(map) = config.as_object_mut() {
        map.remove("instructions");
    }
    std::fs::write(&path, config.to_string()).unwrap();
}

const WEB_UI: &str = "rule:web-ui-rebuild";
const DUTCH: &str = "rule:dutch-pr-comments";

fn internal_file(target: &Target, key: &str) -> PathBuf {
    let c = find_for(target.scope(), Audiences::WITH_INTERNAL, key).unwrap();
    target.policy_root().join(&c.primary().rel)
}

/// A project that opted in, had two internal rules written by ax, changed
/// one of them by hand, then dropped the opt-in.
fn project_with_orphans() -> (tempfile::TempDir, Target, String) {
    let (dir, target) = project();
    set_internal(dir.path(), true);
    set(&target, &[WEB_UI, DUTCH], PlanOptions::default());
    let dutch = internal_file(&target, DUTCH);
    let edited = std::fs::read_to_string(&dutch).unwrap() + "\nOur own line.\n";
    std::fs::write(&dutch, &edited).unwrap();
    set_internal(dir.path(), false);
    assert!(!audiences(&target).includes(Audience::Internal));
    (dir, target, edited)
}

#[test]
fn status_names_orphaned_internal_rules_as_no_longer_managed() {
    let (_dir, target, _) = project_with_orphans();
    let status = status(&target).unwrap();
    assert!(status
        .components
        .iter()
        .all(|c| c.component.key != WEB_UI && c.component.key != DUTCH));
    let by_key = |key: &str| status.orphaned.iter().find(|o| o.key == key).unwrap();
    for key in [WEB_UI, DUTCH] {
        let o = by_key(key);
        assert_eq!(o.note, ORPHAN_NOTE);
        assert_eq!(o.note, "internal, no longer managed for this audience");
        assert!(o.active && o.managed, "{key}");
        assert_eq!(o.selected, Some(true));
    }
    assert!(!by_key(WEB_UI).modified);
    assert!(by_key(DUTCH).modified);
    // Never written here: not listed.
    assert!(status
        .orphaned
        .iter()
        .all(|o| o.key == WEB_UI || o.key == DUTCH));
    // A reconcile leaves both alone.
    reconcile(&target).unwrap();
    assert!(internal_file(&target, WEB_UI).is_file());
    assert!(internal_file(&target, DUTCH).is_file());
}

#[test]
fn a_disable_switches_an_orphaned_internal_rule_off_and_keeps_a_changed_one() {
    let (_dir, target, edited) = project_with_orphans();
    let plan = plan_request(
        &target,
        &Request {
            disable: vec!["web-ui-rebuild".into(), "dutch-pr-comments".into()],
            ..Default::default()
        },
        Some(ComponentKind::Rule),
    )
    .unwrap();
    assert_eq!(
        plan.retire_internal,
        vec![DUTCH.to_string(), WEB_UI.to_string()]
    );
    assert!(!plan.is_noop());
    assert!(plan.deactivate.is_empty());
    let report = apply(&target, &plan).unwrap();
    assert!(report.removed.contains(&WEB_UI.to_string()), "{report:?}");
    assert!(
        report.kept_inactive.contains(&DUTCH.to_string()),
        "{report:?}"
    );
    assert!(!internal_file(&target, WEB_UI).exists());
    assert!(!internal_file(&target, DUTCH).exists());
    let c = find_for(SeedScope::Project, Audiences::WITH_INTERNAL, DUTCH).unwrap();
    let kept = std::fs::read_to_string(target.inactive_root().join(&c.primary().rel)).unwrap();
    assert!(kept.contains("Our own line."));
    assert!(edited.contains("Our own line."));
    let selection = read_selection(&target).unwrap();
    assert_eq!(selection.get(WEB_UI), Some(false));
    assert_eq!(selection.get(DUTCH), Some(false));

    // An id that is neither in the catalog nor an orphan is still refused.
    assert!(plan_request(
        &target,
        &Request {
            disable: vec!["not-bundled".into()],
            ..Default::default()
        },
        Some(ComponentKind::Rule),
    )
    .is_err());
}

#[test]
fn remove_internal_removes_only_unchanged_copies_ax_wrote() {
    let (_dir, target, edited) = project_with_orphans();
    // An internal rule ax has no lock record for: the user's, kept.
    let parity = internal_file(&target, "rule:codegraph-parity");
    let body = &find_for(
        SeedScope::Project,
        Audiences::WITH_INTERNAL,
        "rule:codegraph-parity",
    )
    .unwrap()
    .primary()
    .body;
    std::fs::write(&parity, body).unwrap();
    let web_ui = internal_file(&target, WEB_UI);
    let dutch = internal_file(&target, DUTCH);

    let dry = remove_internal(&target, true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.removed, vec![web_ui.display().to_string()]);
    assert!(dry.kept.contains(&dutch.display().to_string()));
    assert!(dry.kept.contains(&parity.display().to_string()));
    assert!(web_ui.is_file(), "a dry run changes nothing");

    let done = remove_internal(&target, false).unwrap();
    assert_eq!(done.removed, vec![web_ui.display().to_string()]);
    assert_eq!(done.released, vec![WEB_UI.to_string()]);
    assert!(!web_ui.exists());
    assert_eq!(std::fs::read_to_string(&dutch).unwrap(), edited);
    assert_eq!(std::fs::read_to_string(&parity).unwrap(), *body);
    let status = status(&target).unwrap();
    assert!(status.orphaned.iter().all(|o| o.key != WEB_UI));
    assert!(status.orphaned.iter().any(|o| o.key == DUTCH && o.modified));
    assert!(read_selection(&target).unwrap().get(WEB_UI).is_none());

    // Idempotent: nothing more to remove.
    let again = remove_internal(&target, false).unwrap();
    assert!(again.removed.is_empty() && again.released.is_empty());
}

#[test]
fn an_import_resolves_ids_in_the_catalog_the_target_sees() {
    let export = SelectionExport {
        format: EXPORT_FORMAT.into(),
        schema_version: SCHEMA_VERSION,
        scope: SeedScope::Project,
        profile: "custom".into(),
        rules: vec!["utf8-no-bom".into(), "web-ui-rebuild".into()],
        skills: vec![],
        disabled_rules: vec![],
        disabled_skills: vec![],
    };
    let (_c, customer) = project();
    let (desired, unknown) = desired_from_export(&customer, &export).unwrap();
    assert_eq!(desired, keys(&[RULE]));
    assert_eq!(unknown, vec![WEB_UI.to_string()]);

    let (dir, opted) = project();
    set_internal(dir.path(), true);
    let (desired, unknown) = desired_from_export(&opted, &export).unwrap();
    assert_eq!(desired, keys(&[RULE, WEB_UI]));
    assert!(unknown.is_empty());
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

// ---------------------------------------------------------------------------
// Groups and essential instructions (P05 decision 2)

#[test]
fn every_bundled_component_names_a_reviewed_group() {
    for scope in [SeedScope::Project, SeedScope::Machine] {
        for c in catalog_for(scope, Audiences::WITH_INTERNAL) {
            assert!(
                GROUPS.contains(&c.category.as_str()),
                "{} is in group {:?}, not in GROUPS",
                c.key,
                c.category
            );
            if c.origin != Origin::ArchitectureSeed {
                let fm = frontmatter_lines(&c.primary().body);
                assert!(
                    fm_value(&fm, "group").is_some(),
                    "{}: the template has no group: line",
                    c.key
                );
            }
        }
    }
    // The groups are the Command Center skill groups, so an item shows in
    // the same group there; supply-chain predates P05.
    for group in GROUPS.iter().filter(|g| **g != "supply-chain") {
        assert!(
            crate::skill_groups::catalog()
                .iter()
                .any(|g| g.id == *group),
            "{group} is not a Command Center skill group"
        );
    }
    // `internal` templates keep their audience.
    for key in INTERNAL_KEYS {
        let scope = if key == "rule:old-coder-mandatory" {
            SeedScope::Machine
        } else {
            SeedScope::Project
        };
        let c = find_for(scope, Audiences::WITH_INTERNAL, key).unwrap();
        assert_eq!(c.audience, Audience::Internal, "{key}");
    }
}

#[test]
fn the_essential_bootstrap_is_never_a_catalog_item() {
    for scope in [SeedScope::Project, SeedScope::Machine] {
        for c in catalog_for(scope, Audiences::WITH_INTERNAL) {
            assert!(!ESSENTIAL_IDS.contains(&c.id.as_str()), "{}", c.key);
        }
    }
    let essential = finish_catalog(vec![component_from_files(
        "skills/ax-cli/SKILL.md",
        vec![ComponentFile {
            rel: "skills/ax-cli/SKILL.md".into(),
            body: "---\nname: ax-cli\n---\n# ax CLI\n".into(),
        }],
        Origin::Template,
        SeedScope::Project,
        false,
    )
    .unwrap()]);
    assert!(essential.is_empty(), "an ax-cli component is dropped");
}

#[test]
fn clean_after_full_leaves_only_the_essential_bootstrap() {
    let (_dir, target) = project();
    let root = target.policy_root();
    // An essential file the IDE bootstrap (CLI-only mode) owns.
    let cli_skill = root.join("skills/ax-cli/SKILL.md");
    std::fs::create_dir_all(cli_skill.parent().unwrap()).unwrap();
    std::fs::write(&cli_skill, "---\nname: ax-cli\n---\n# ax CLI\n").unwrap();
    select_profile(&target, Profile::Full).unwrap();
    reconcile(&target).unwrap();
    assert!(active_files(&target) > 1);
    let plan = plan_request(
        &target,
        &Request {
            profile: Some("clean".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.blocked);
    apply(&target, &plan).unwrap();
    assert_eq!(active_files(&target), 1, "{:?}", walk(&root));
    assert!(cli_skill.is_file());
    assert!(read_selection(&target).unwrap().enabled_keys().is_empty());
}

#[test]
fn a_group_is_switched_on_and_off_as_a_whole() {
    let (_dir, target) = project();
    let testing: BTreeSet<String> = catalog(SeedScope::Project)
        .iter()
        .filter(|c| c.category == "testing")
        .map(|c| c.key.clone())
        .collect();
    assert!(testing.contains("skill:tdd"), "{testing:?}");
    let on = plan_request(
        &target,
        &Request {
            enable_groups: vec!["Testing".into()],
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(
        on.activate.iter().cloned().collect::<BTreeSet<_>>(),
        testing
    );
    apply(&target, &on).unwrap();
    for key in &testing {
        assert!(file_of(&target, key).is_file(), "{key}");
    }
    let state = status(&target).unwrap();
    let group = state.groups.iter().find(|g| g.name == "testing").unwrap();
    assert_eq!((group.enabled, group.total), (testing.len(), testing.len()));

    // Later: another group on, this one off, in one request.
    let swap = plan_request(
        &target,
        &Request {
            enable_groups: vec!["debugging".into()],
            disable_groups: vec!["testing".into()],
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(swap
        .activate
        .contains(&"skill:systematic-debugging".to_string()));
    assert_eq!(
        swap.deactivate.iter().cloned().collect::<BTreeSet<_>>(),
        testing
    );
    apply(&target, &swap).unwrap();
    for key in &testing {
        assert!(!file_of(&target, key).exists(), "{key}");
    }
    assert!(file_of(&target, "skill:systematic-debugging").is_file());

    // A kind narrows a group; an unknown group names the valid ones.
    let rules_only = plan_request(
        &target,
        &Request {
            enable_groups: vec!["conventions".into()],
            ..Default::default()
        },
        Some(ComponentKind::Rule),
    )
    .unwrap();
    assert!(rules_only.activate.iter().all(|k| k.starts_with("rule:")));
    assert!(rules_only.activate.contains(&RULE.to_string()));
    let err = plan_request(
        &target,
        &Request {
            enable_groups: vec!["frontend-magic".into()],
            ..Default::default()
        },
        None,
    )
    .unwrap_err();
    assert!(
        err.contains("unknown group") && err.contains("testing"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Bundles and the lock (C01-F04)

const BUNDLE: &str = "skill:old-coder";

#[test]
fn a_skill_bundle_is_removed_whole_or_kept_whole() {
    let (_dir, target) = project();
    set(&target, &[BUNDLE], PlanOptions::default());
    let c = find(SeedScope::Project, BUNDLE).unwrap();
    assert!(c.bodies.len() > 1, "old-coder is a multi-file bundle");
    let root = target.policy_root();
    let lock = read_lock(&target);
    let (ours, kept) = whole_removal(&root, c, lock.components.get(BUNDLE));
    assert_eq!(ours.len(), c.bodies.len());
    assert!(kept.is_empty());
    // Without a lock record nothing is provably ax's.
    let (ours, kept) = whole_removal(&root, c, None);
    assert!(ours.is_empty());
    assert_eq!(kept.len(), c.bodies.len());
    // One changed reference keeps the whole bundle.
    std::fs::write(root.join(&c.bodies[1].rel), "our notes\n").unwrap();
    let (ours, kept) = whole_removal(&root, c, lock.components.get(BUNDLE));
    assert!(ours.is_empty(), "{ours:?}");
    assert_eq!(kept.len(), c.bodies.len());
}

/// P03-C01-F04: a bundle whose primary file the user deleted still goes
/// whole when it is switched off; its other files are not left active.
#[test]
fn a_bundle_without_its_primary_file_is_still_switched_off_whole() {
    let (_dir, target) = project();
    set(&target, &[BUNDLE], PlanOptions::default());
    let c = find(SeedScope::Project, BUNDLE).unwrap();
    let root = target.policy_root();
    std::fs::remove_file(root.join(&c.primary().rel)).unwrap();
    assert!(root.join(&c.bodies[1].rel).is_file());

    set(&target, &[], PlanOptions::default());
    for file in &c.bodies {
        assert!(!root.join(&file.rel).exists(), "{} left active", file.rel);
    }
    assert!(!read_lock(&target).components.contains_key(BUNDLE));
}

#[test]
fn an_upgrade_never_records_a_sibling_the_user_changed() {
    let (_dir, target) = project();
    set(&target, &[BUNDLE], PlanOptions::default());
    let c = find(SeedScope::Project, BUNDLE).unwrap();
    let root = target.policy_root();
    let primary = &c.bodies[0];
    let sibling = &c.bodies[1];
    // An older ax wrote the primary file; the user then changed a sibling.
    let old = "---\nname: old-coder\n---\nolder seed\n";
    std::fs::write(root.join(&primary.rel), old).unwrap();
    let mut lock = read_lock(&target);
    lock.components
        .get_mut(BUNDLE)
        .unwrap()
        .files
        .insert(primary.rel.clone(), content_hash(old));
    write_lock(&target, &lock).unwrap();
    let edited = format!("{}\nOur own line.\n", sibling.body);
    std::fs::write(root.join(&sibling.rel), &edited).unwrap();

    let report = reconcile(&target).unwrap();
    assert_eq!(report.upgraded, vec![BUNDLE.to_string()]);
    let entry = read_lock(&target).components.get(BUNDLE).cloned().unwrap();
    assert_eq!(
        entry.files.get(&sibling.rel),
        Some(&content_hash(&sibling.body)),
        "the lock keeps what ax wrote, not the user's change"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(&sibling.rel)).unwrap(),
        edited
    );

    // Switching it off keeps the whole bundle, with the user's change.
    let report = set(&target, &[], PlanOptions::default());
    assert_eq!(report.kept_inactive, vec![BUNDLE.to_string()]);
    let inactive = target.inactive_root();
    for file in &c.bodies {
        assert!(!root.join(&file.rel).exists(), "{}", file.rel);
        assert!(inactive.join(&file.rel).is_file(), "{}", file.rel);
    }
    assert_eq!(
        std::fs::read_to_string(inactive.join(&sibling.rel)).unwrap(),
        edited
    );
}

#[test]
fn a_copy_of_the_template_before_its_group_line_is_still_ax_s_own() {
    let (_dir, target) = project();
    set(&target, &[RULE], PlanOptions::default());
    let c = find(SeedScope::Project, RULE).unwrap();
    let previous = pre_group_body(&c.primary().body).expect("the template has a group line");
    assert!(!previous.contains("\ngroup:"));
    assert_eq!(
        previous.len() + "group: conventions\n".len(),
        c.primary().body.len()
    );
    // A copy from before P05, written before the lock existed.
    std::fs::write(file_of(&target, RULE), &previous).unwrap();
    let mut lock = read_lock(&target);
    lock.components.remove(RULE);
    write_lock(&target, &lock).unwrap();
    let state = status(&target).unwrap();
    let row = state
        .components
        .iter()
        .find(|r| r.component.key == RULE)
        .unwrap();
    assert!(
        !row.modified,
        "unchanged bundled content is not a user edit"
    );
    let report = reconcile(&target).unwrap();
    assert_eq!(report.upgraded, vec![RULE.to_string()]);
    assert_eq!(
        std::fs::read_to_string(file_of(&target, RULE)).unwrap(),
        c.primary().body
    );
    assert!(pre_group_body("---\nid: x\n---\nbody\ngroup: not frontmatter\n").is_none());
}

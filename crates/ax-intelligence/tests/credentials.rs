//! Plan 04 of docs/specs/ax-intelligence: credential references and the store.
//! No test here touches the real OS credential store or the process environment.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use ax_intelligence::credentials::{
    CredentialRef, CredentialScope, Credentials, MemoryStore, NoStore, Secret, SecretStore, MASK,
    SERVICE,
};
use ax_intelligence::IntelligenceError;

const CANARY: &str = "sk-CANARY-7f3a9c0b1d2e4f56";

fn no_env(_: &str) -> Option<String> {
    None
}

fn creds<'a>(
    store: &'a dyn SecretStore,
    env: &'a (dyn Fn(&str) -> Option<String> + Send + Sync),
) -> Credentials<'a> {
    Credentials {
        store,
        env,
        project_root: None,
        project_id: None,
    }
}

#[cfg(unix)]
fn write_mode(path: &Path, text: &str, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

// ---- D1 ----------------------------------------------------------------------

#[test]
fn d1_the_three_reference_forms_parse() {
    assert_eq!(
        CredentialRef::parse("env:OPENAI_API_KEY").unwrap(),
        CredentialRef::Env("OPENAI_API_KEY".into())
    );
    assert_eq!(
        CredentialRef::parse("keychain:work.main-1").unwrap(),
        CredentialRef::Keychain("work.main-1".into())
    );
    assert_eq!(
        CredentialRef::parse("file:/run/secrets/key").unwrap(),
        CredentialRef::File("/run/secrets/key".into())
    );
    assert_eq!(CredentialRef::parse("env:X").unwrap().kind(), "env");
    assert_eq!(
        CredentialRef::parse("keychain:x").unwrap().kind(),
        "keychain"
    );
    assert_eq!(CredentialRef::parse("file:/x").unwrap().kind(), "file");
}

#[test]
fn d1_anything_else_is_refused_without_echoing_it() {
    for bad in [
        CANARY,
        "",
        "env:",
        "env:HAS SPACE",
        "env:A-B",
        "keychain:",
        "keychain:a/b",
        "keychain:a b",
        "file:",
        "file:relative/key",
        "file:/",
        "file:/run/../etc/key",
        "vault:x",
        "ENV:X",
        " env:X",
    ] {
        let error = CredentialRef::parse(bad).unwrap_err();
        assert_eq!(error.code(), "config_invalid", "{bad:?}");
        // The fixed words of the message ("keychain:NAME", "file:/absolute/path")
        // are not an echo; the part the user typed after the prefix is.
        let typed = bad.split_once(':').map_or(bad, |(_, rest)| rest);
        if typed.len() > 3 {
            let text = format!("{error} {error:?}");
            assert!(!text.contains(typed), "echoed {typed:?} of {bad:?}");
        }
    }
    let long = format!("keychain:{}", "a".repeat(129));
    assert_eq!(
        CredentialRef::parse(&long).unwrap_err().code(),
        "config_invalid"
    );
}

#[test]
fn d1_an_env_reference_is_read_at_call_time_and_trimmed() {
    let env = Mutex::new(HashMap::from([(
        "AX_KEY".to_string(),
        format!("  {CANARY}\n"),
    )]));
    let read = |name: &str| env.lock().unwrap().get(name).cloned();
    let store = MemoryStore::default();
    let credentials = creds(&store, &read);
    let reference = CredentialRef::parse("env:AX_KEY").unwrap();
    assert_eq!(credentials.resolve(&reference).unwrap().expose(), CANARY);
    // Rotation: the next call sees the new value, with no restart.
    env.lock()
        .unwrap()
        .insert("AX_KEY".into(), "second-value".into());
    assert_eq!(
        credentials.resolve(&reference).unwrap().expose(),
        "second-value"
    );
    env.lock().unwrap().insert("AX_KEY".into(), "   ".into());
    assert_eq!(
        credentials.resolve(&reference).unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    env.lock().unwrap().clear();
    assert_eq!(
        credentials.resolve(&reference).unwrap_err().code(),
        "credential_missing"
    );
    assert!(!credentials.present(&reference).unwrap());
}

#[cfg(unix)]
#[test]
fn d1_a_file_reference_needs_a_private_regular_file_outside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = dir.path().join("secrets");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&secrets).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let store = MemoryStore::default();
    let credentials = Credentials {
        store: &store,
        env: &no_env,
        project_root: Some(&project),
        project_id: Some("p"),
    };
    let reference = |path: &Path| CredentialRef::File(path.to_path_buf());

    let good = secrets.join("key");
    write_mode(&good, &format!("{CANARY}\n"), 0o600);
    assert_eq!(
        credentials.resolve(&reference(&good)).unwrap().expose(),
        CANARY
    );
    assert!(credentials.present(&reference(&good)).unwrap());

    for mode in [0o640, 0o604, 0o644, 0o660] {
        let open = secrets.join(format!("open-{mode:o}"));
        write_mode(&open, CANARY, mode);
        let error = credentials.resolve(&reference(&open)).unwrap_err();
        assert_eq!(error.code(), "credential_unsafe", "mode {mode:o}");
        assert!(!format!("{error} {error:?}").contains("CANARY"));
    }

    let inside = project.join("key");
    write_mode(&inside, CANARY, 0o600);
    assert_eq!(
        credentials.resolve(&reference(&inside)).unwrap_err().code(),
        "credential_unsafe"
    );

    let link = secrets.join("link");
    std::os::unix::fs::symlink(&inside, &link).unwrap();
    assert_eq!(
        credentials.resolve(&reference(&link)).unwrap_err().code(),
        "credential_unsafe",
        "a symlink into the project"
    );

    let good_link = secrets.join("good-link");
    std::os::unix::fs::symlink(&good, &good_link).unwrap();
    assert_eq!(
        credentials
            .resolve(&reference(&good_link))
            .unwrap()
            .expose(),
        CANARY,
        "a symlink that stays outside is fine"
    );

    assert_eq!(
        credentials
            .resolve(&reference(&secrets.join("absent")))
            .unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    assert_eq!(
        credentials
            .resolve(&reference(&secrets))
            .unwrap_err()
            .code(),
        "credential_unsafe",
        "a directory"
    );
    let empty = secrets.join("empty");
    write_mode(&empty, " \n", 0o600);
    assert_eq!(
        credentials.resolve(&reference(&empty)).unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    let big = secrets.join("big");
    write_mode(&big, &"k".repeat(16 * 1024 + 1), 0o600);
    assert_eq!(
        credentials.resolve(&reference(&big)).unwrap_err().code(),
        "credential_unsafe"
    );
    assert_eq!(
        credentials
            .resolve(&CredentialRef::File("relative/key".into()))
            .unwrap_err()
            .code(),
        "credential_unsafe"
    );
}

// ---- D2, D3, D8 ----------------------------------------------------------------

#[test]
fn d2_set_stores_the_value_and_gives_back_only_a_mask() {
    let store = MemoryStore::default();
    let credentials = creds(&store, &no_env);
    let shown = credentials
        .set("work", CredentialScope::User, &Secret::new(CANARY))
        .unwrap();
    assert_eq!(shown, MASK);
    assert_eq!(MASK.chars().count(), 4);
    assert!(!MASK.chars().any(|c| CANARY.contains(c)));
    assert_eq!(SERVICE, "io.wenneker.ax.intelligence");
    assert_eq!(store.ids(), ["user/work"]);
    let reference = CredentialRef::parse("keychain:work").unwrap();
    assert_eq!(credentials.resolve(&reference).unwrap().expose(), CANARY);
    // Replace: the next call sees the new value.
    credentials
        .set("work", CredentialScope::User, &Secret::new("rotated"))
        .unwrap();
    assert_eq!(credentials.resolve(&reference).unwrap().expose(), "rotated");
    assert_eq!(store.ids().len(), 1);
}

#[test]
fn d2_a_bad_name_or_an_empty_value_is_refused() {
    let store = MemoryStore::default();
    let credentials = creds(&store, &no_env);
    for name in ["", "a b", "a/b", "../x"] {
        let error = credentials
            .set(name, CredentialScope::User, &Secret::new(CANARY))
            .unwrap_err();
        assert_eq!(error.code(), "config_invalid", "{name:?}");
        assert_eq!(
            credentials
                .remove(name, CredentialScope::User)
                .unwrap_err()
                .code(),
            "config_invalid"
        );
    }
    assert_eq!(
        credentials
            .set("ok", CredentialScope::User, &Secret::new("  "))
            .unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    assert!(store.ids().is_empty());
}

#[test]
fn d3_without_a_credential_store_every_call_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let credentials = Credentials {
        store: &NoStore,
        env: &no_env,
        project_root: Some(dir.path()),
        project_id: Some("p"),
    };
    let unavailable = IntelligenceError::CredentialStoreUnavailable;
    assert_eq!(
        credentials
            .set("work", CredentialScope::User, &Secret::new(CANARY))
            .unwrap_err(),
        unavailable
    );
    assert_eq!(
        credentials
            .remove("work", CredentialScope::User)
            .unwrap_err(),
        unavailable
    );
    let reference = CredentialRef::parse("keychain:work").unwrap();
    assert_eq!(credentials.resolve(&reference).unwrap_err(), unavailable);
    assert_eq!(credentials.present(&reference).unwrap_err(), unavailable);
    assert_eq!(unavailable.code(), "credential_store_unavailable");
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "nothing was written to disk"
    );
}

#[test]
fn d8_remove_says_whether_the_store_confirmed_a_deletion() {
    let store = MemoryStore::default();
    let credentials = creds(&store, &no_env);
    credentials
        .set("work", CredentialScope::User, &Secret::new(CANARY))
        .unwrap();
    assert!(credentials.remove("work", CredentialScope::User).unwrap());
    assert!(!credentials.remove("work", CredentialScope::User).unwrap());
    let reference = CredentialRef::parse("keychain:work").unwrap();
    assert_eq!(
        credentials.resolve(&reference).unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    assert!(store.ids().is_empty());
}

// ---- D7 ----------------------------------------------------------------------

#[test]
fn d7_a_project_credential_is_used_inside_that_project_only() {
    let store = MemoryStore::default();
    let user = creds(&store, &no_env);
    user.set("work", CredentialScope::User, &Secret::new("user-value"))
        .unwrap();
    user.set(
        "work",
        CredentialScope::Project("proj-a"),
        &Secret::new("project-a-value"),
    )
    .unwrap();
    assert_eq!(store.ids().len(), 2);
    assert!(
        store.ids().iter().all(|id| !id.contains("proj-a")),
        "the project id is not stored in clear"
    );
    let reference = CredentialRef::parse("keychain:work").unwrap();

    let in_a = Credentials {
        store: &store,
        env: &no_env,
        project_root: None,
        project_id: Some("proj-a"),
    };
    let in_b = Credentials {
        store: &store,
        env: &no_env,
        project_root: None,
        project_id: Some("proj-b"),
    };
    assert_eq!(
        in_a.resolve(&reference).unwrap().expose(),
        "project-a-value"
    );
    assert_eq!(in_b.resolve(&reference).unwrap().expose(), "user-value");
    assert_eq!(user.resolve(&reference).unwrap().expose(), "user-value");

    // Removing the project entry falls back to the user's; the user's entry is untouched.
    assert!(in_a
        .remove("work", CredentialScope::Project("proj-a"))
        .unwrap());
    assert_eq!(in_a.resolve(&reference).unwrap().expose(), "user-value");

    // A project-only credential does not exist for another project or for the user.
    user.set(
        "only-a",
        CredentialScope::Project("proj-a"),
        &Secret::new("a-only"),
    )
    .unwrap();
    let only = CredentialRef::parse("keychain:only-a").unwrap();
    assert_eq!(in_a.resolve(&only).unwrap().expose(), "a-only");
    assert_eq!(
        in_b.resolve(&only).unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    assert_eq!(
        user.resolve(&only).unwrap_err(),
        IntelligenceError::CredentialMissing
    );
}

// ---- D5 (in-crate part) ----------------------------------------------------------

#[derive(Debug)]
struct Holder {
    #[allow(dead_code)]
    name: &'static str,
    #[allow(dead_code)]
    secret: Secret,
}

#[test]
fn d5_a_secret_prints_as_a_mask_everywhere() {
    let secret = Secret::new(CANARY);
    assert_eq!(format!("{secret}"), MASK);
    assert_eq!(format!("{secret:?}"), MASK);
    assert_eq!(format!("{secret:#?}"), MASK);
    let holder = Holder {
        name: "work",
        secret: Secret::new(CANARY),
    };
    assert!(!format!("{holder:?} {holder:#?}").contains("CANARY"));
    let wrapped: Result<Secret, IntelligenceError> = Ok(Secret::new(CANARY));
    assert!(!format!("{wrapped:?}").contains("CANARY"));
    assert_eq!(secret.expose(), CANARY);
}

#[test]
fn new_error_codes_are_stable() {
    assert_eq!(
        IntelligenceError::CredentialMissing.code(),
        "credential_missing"
    );
    assert_eq!(
        IntelligenceError::CredentialUnsafe("x").code(),
        "credential_unsafe"
    );
}

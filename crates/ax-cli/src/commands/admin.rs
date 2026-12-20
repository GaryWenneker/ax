//! `ax admin`: the ax-admin interface for a remote Ax, served by ax itself.
//!
//! ax holds the small server and none of the browser files. On the first
//! start it downloads one archive with the interface, published with the
//! release of the same version, and keeps it under ax-admin's home
//! (`~/.ax-admin/ui/<version>`, or under `AX_ADMIN_HOME`).
//!
//! ax serves nothing it cannot verify: the SHA-256 of the archive is fixed in
//! this program when it is built (`AX_ADMIN_UI_SHA256`). A download with
//! another hash is refused and nothing is unpacked. A build without that hash
//! (a local build) downloads nothing and asks for `AX_ADMIN_UI_DIR`.
use ax_admin::{
    cli::{Command, Options},
    server::Ui,
    store::home_dir,
};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// The release asset that holds the interface.
pub const UI_ARCHIVE: &str = "ax-admin-ui.tar.gz";
/// An unpacked interface to serve instead of the downloaded one.
pub const UI_DIR_ENV: &str = "AX_ADMIN_UI_DIR";
/// Another address for the archive (a mirror); the pinned hash still applies.
pub const UI_URL_ENV: &str = "AX_ADMIN_UI_URL";
/// The SHA-256 of the archive this build serves, set when ax is built.
const PINNED_SHA256: Option<&str> = option_env!("AX_ADMIN_UI_SHA256");

const REPO: &str = "GaryWenneker/ax";
/// The real archive is under one megabyte.
const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 5_000;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// The pinned hash of this build, when it is a usable one.
fn pinned_sha256() -> Option<String> {
    PINNED_SHA256
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| is_sha256(value))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where this version's archive is published.
fn release_url(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/v{version}/{UI_ARCHIVE}")
}

/// What decides where the interface comes from.
#[derive(Debug, Clone)]
struct UiSource {
    /// ax-admin's home (`AX_ADMIN_HOME`, or `~/.ax-admin`).
    home: PathBuf,
    version: String,
    /// The archive hash fixed in this build; `None` in a local build.
    pinned: Option<String>,
    /// `AX_ADMIN_UI_DIR`.
    override_dir: Option<PathBuf>,
    /// The address of the archive.
    url: String,
}

impl UiSource {
    fn from_environment() -> Result<Self, String> {
        let version = ax_admin::cli::VERSION.to_owned();
        let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        Ok(Self {
            home: home_dir()?,
            pinned: pinned_sha256(),
            override_dir: set(UI_DIR_ENV).map(PathBuf::from),
            url: set(UI_URL_ENV)
                .and_then(|value| value.into_string().ok())
                .unwrap_or_else(|| release_url(&version)),
            version,
        })
    }

    fn cache_dir(&self) -> PathBuf {
        self.home.join("ui").join(&self.version)
    }

    /// Written after a verified unpack: the hash of the archive the folder
    /// came from. It sits beside the folder, so it is never served.
    fn marker(&self) -> PathBuf {
        self.home
            .join("ui")
            .join(format!("{}.sha256", self.version))
    }

    fn cache_is_verified(&self, pinned: &str) -> bool {
        self.cache_dir().join("index.html").is_file()
            && std::fs::read_to_string(self.marker()).is_ok_and(|seen| seen.trim() == pinned)
    }
}

/// The folder with the interface to serve: `AX_ADMIN_UI_DIR`, else the
/// verified copy of this version, downloaded first when it is not there.
async fn interface_dir(source: &UiSource) -> Result<PathBuf, String> {
    if let Some(dir) = &source.override_dir {
        if !dir.join("index.html").is_file() {
            return Err(format!(
                "{UI_DIR_ENV}={} holds no index.html. Point it at the unpacked {UI_ARCHIVE} of ax {}.",
                dir.display(),
                source.version
            ));
        }
        eprintln!(
            "ax admin: serving the interface from {UI_DIR_ENV}={}",
            dir.display()
        );
        return Ok(dir.clone());
    }
    let Some(pinned) = source.pinned.as_deref() else {
        return Err(format!(
            "this ax was built without a pinned interface (a local build), so it downloads none. Build the interface (`npm ci && npm run build` in crates/ax-admin/web-ui) and set {UI_DIR_ENV} to its dist folder, or to an unpacked {UI_ARCHIVE}."
        ));
    };
    if source.cache_is_verified(pinned) {
        return Ok(source.cache_dir());
    }
    eprintln!(
        "ax admin: downloading the interface of ax {} from {}",
        source.version, source.url
    );
    let archive = download(&source.url).await.map_err(|error| {
        format!(
            "could not download the interface from {}: {error}. On a computer that can reach it, download that file, check it against SHA256SUMS of the release (sha256 {pinned}), unpack it and set {UI_DIR_ENV} to the folder. {UI_URL_ENV} names another address for the same file.",
            source.url
        )
    })?;
    let seen = hex(&Sha256::digest(&archive));
    if seen != pinned {
        return Err(format!(
            "the interface downloaded from {} is not the one this ax was built for: sha256 {seen}, expected {pinned}. Nothing was unpacked.",
            source.url
        ));
    }
    let source = source.clone();
    let pinned = pinned.to_owned();
    tokio::task::spawn_blocking(move || install(&source, &pinned, &archive))
        .await
        .map_err(|e| e.to_string())?
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_loopback(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.host_str().is_some_and(|host| {
            let host = host.trim_start_matches('[').trim_end_matches(']');
            host.eq_ignore_ascii_case("localhost")
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
    })
}

/// Downloads the archive. Proxies come from the environment and the system,
/// as for ax's other downloads; an address on this computer needs none.
async fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .timeout(DOWNLOAD_TIMEOUT)
        .user_agent(concat!("ax-admin-ui/", env!("CARGO_PKG_VERSION")));
    if is_loopback(url) {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|e| e.to_string())?;
    let mut response = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("the server answered {}", response.status()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if body.len() + chunk.len() > MAX_ARCHIVE_BYTES {
            return Err("the file is larger than an interface archive".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Unpacks a verified archive beside the cache folder, then puts it in place.
fn install(source: &UiSource, pinned: &str, archive: &[u8]) -> Result<PathBuf, String> {
    let parent = source.home.join("ui");
    std::fs::create_dir_all(&parent)
        .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    let staging = parent.join(format!(".{}.{}.tmp", source.version, std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let unpacked = unpack(archive, &staging).and_then(|()| {
        if staging.join("index.html").is_file() {
            Ok(())
        } else {
            Err("the archive holds no index.html".to_owned())
        }
    });
    if let Err(error) = unpacked {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("the interface archive was refused: {error}"));
    }
    let target = source.cache_dir();
    let marker = source.marker();
    // The marker goes first and comes back last: a folder without its marker
    // is never served.
    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&staging, &target).map_err(|e| {
        let _ = std::fs::remove_dir_all(&staging);
        format!("cannot put the interface in {}: {e}", target.display())
    })?;
    std::fs::write(&marker, format!("{pinned}\n"))
        .map_err(|e| format!("cannot write {}: {e}", marker.display()))?;
    Ok(target)
}

/// The path of an archive entry inside the target folder. Only plain names
/// are accepted: no absolute path, no `..`, no drive prefix.
fn safe_relative(path: &Path) -> Result<PathBuf, String> {
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::CurDir => {}
            _ => return Err(format!("entry {path:?} leaves the folder")),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(format!("entry {path:?} has no name"));
    }
    Ok(relative)
}

/// Unpacks a gzip-compressed tar archive into the new folder `target`. Only
/// folders and regular files are accepted; anything else (a link, a device),
/// or a path that leaves the folder, refuses the whole archive.
fn unpack(archive: &[u8], target: &Path) -> Result<(), String> {
    std::fs::create_dir_all(target).map_err(|e| e.to_string())?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let mut total = 0u64;
    let entries = tar.entries().map_err(|e| e.to_string())?;
    for (count, entry) in entries.enumerate() {
        if count >= MAX_ENTRIES {
            return Err("it holds more entries than an interface does".into());
        }
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            // A bare "./" names the folder itself.
            if path.components().all(|c| c == Component::CurDir) {
                continue;
            }
            std::fs::create_dir_all(target.join(safe_relative(&path)?))
                .map_err(|e| e.to_string())?;
            continue;
        }
        if !kind.is_file() {
            return Err(format!("entry {path:?} is not a regular file"));
        }
        let destination = target.join(safe_relative(&path)?);
        total += entry.size();
        if total > MAX_UNPACKED_BYTES {
            return Err("it unpacks to more than an interface does".into());
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(MAX_UNPACKED_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != entry.size() {
            return Err(format!("entry {path:?} is not as long as it says"));
        }
        std::fs::write(&destination, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The line `ax admin version` adds: which interface this build serves.
fn interface_line() -> String {
    match pinned_sha256() {
        Some(pinned) => format!("interface: {UI_ARCHIVE} sha256 {pinned}"),
        None => format!("interface: not pinned in this build (set {UI_DIR_ENV})"),
    }
}

pub async fn run(options: Options) -> Result<(), String> {
    const PROGRAM: &str = "ax admin";
    match options.command {
        Some(Command::Version) => {
            ax_admin::cli::run(options, PROGRAM, Ui::None).await?;
            println!("{}", interface_line());
            Ok(())
        }
        Some(Command::Connections | Command::Public(_)) => {
            ax_admin::cli::run(options, PROGRAM, Ui::None).await
        }
        Some(Command::Prepare) => {
            // The update runs this on the new ax before it restarts AX Admin.
            let dir = interface_dir(&UiSource::from_environment()?).await?;
            let ui = tokio::task::spawn_blocking(move || Ui::from_dir(&dir).map(|_| dir))
                .await
                .map_err(|e| e.to_string())??;
            println!(
                "{PROGRAM}: the interface of ax {} is ready in {}",
                ax_admin::cli::VERSION,
                ui.display()
            );
            Ok(())
        }
        None => {
            let dir = interface_dir(&UiSource::from_environment()?).await?;
            let ui = tokio::task::spawn_blocking(move || Ui::from_dir(&dir))
                .await
                .map_err(|e| e.to_string())??;
            let host = ax_admin::update::Host::Ax {
                full: cfg!(feature = "self-update"),
            };
            ax_admin::cli::run_with(options, PROGRAM, ui, host).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A gzip-compressed tar archive of `files` (path, contents).
    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::default(),
        ));
        for (path, contents) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(contents.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, path, contents.as_bytes())
                .unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    /// An archive with one entry whose header is written as given: a name the
    /// `tar` crate would not write itself, or another kind of entry.
    fn raw_archive(name: &[u8], kind: tar::EntryType, link: Option<&str>) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::default(),
        ));
        let good = "<div id=\"root\"></div>";
        let mut header = tar::Header::new_gnu();
        header.set_size(good.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "index.html", good.as_bytes())
            .unwrap();
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_entry_type(kind);
        if let Some(link) = link {
            header.set_link_name(link).unwrap();
        }
        let body: &[u8] = if kind.is_file() { b"evil" } else { b"" };
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, body).unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    /// Serves `body` at `/ax-admin-ui.tar.gz` on a free loopback port and
    /// counts the requests.
    async fn serve(body: Vec<u8>) -> (String, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let app = axum::Router::new().route(
            "/ax-admin-ui.tar.gz",
            axum::routing::get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                let body = body.clone();
                async move { body }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{address}/ax-admin-ui.tar.gz"), hits)
    }

    fn source(home: &Path, pinned: Option<&str>, url: &str) -> UiSource {
        UiSource {
            home: home.to_path_buf(),
            version: "1.2.3".into(),
            pinned: pinned.map(str::to_owned),
            override_dir: None,
            url: url.into(),
        }
    }

    const INDEX: &str = "<!doctype html><div id=\"root\"></div>";

    #[tokio::test]
    async fn a_download_is_verified_unpacked_and_then_used_from_the_cache() {
        let home = tempfile::tempdir().unwrap();
        let bytes = archive(&[("index.html", INDEX), ("assets/app.js", "console.log(1)")]);
        let (url, hits) = serve(bytes.clone()).await;
        let source = source(home.path(), Some(&sha(&bytes)), &url);

        let dir = interface_dir(&source).await.unwrap();
        assert_eq!(dir, home.path().join("ui").join("1.2.3"));
        assert_eq!(
            std::fs::read_to_string(dir.join("index.html")).unwrap(),
            INDEX
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("assets/app.js")).unwrap(),
            "console.log(1)"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // No staging folder is left beside it.
        let left: Vec<_> = std::fs::read_dir(home.path().join("ui"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left.len(), 2, "{left:?}");

        // The second start reads the cache and asks the network nothing.
        assert_eq!(interface_dir(&source).await.unwrap(), dir);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // The folder is what ax-admin's server reads.
        assert!(Ui::from_dir(&dir).is_ok());
    }

    #[tokio::test]
    async fn a_download_with_another_hash_is_refused_and_nothing_is_unpacked() {
        let home = tempfile::tempdir().unwrap();
        let bytes = archive(&[("index.html", INDEX)]);
        let (url, _) = serve(bytes).await;
        let expected = sha(b"the archive this ax was built for");
        let source = source(home.path(), Some(&expected), &url);

        let error = interface_dir(&source).await.unwrap_err();
        assert!(error.contains("Nothing was unpacked"), "{error}");
        assert!(error.contains(&expected), "{error}");
        assert!(!home.path().join("ui").exists());
    }

    #[tokio::test]
    async fn a_cache_from_another_archive_is_not_served() {
        let home = tempfile::tempdir().unwrap();
        let old = archive(&[("index.html", "old")]);
        let (old_url, _) = serve(old.clone()).await;
        interface_dir(&source(home.path(), Some(&sha(&old)), &old_url))
            .await
            .unwrap();

        // The same version, built for another archive: the copy on disk does
        // not carry that hash, so it is fetched again and replaced.
        let new = archive(&[("index.html", INDEX)]);
        let (new_url, hits) = serve(new.clone()).await;
        let dir = interface_dir(&source(home.path(), Some(&sha(&new)), &new_url))
            .await
            .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("index.html")).unwrap(),
            INDEX
        );

        // A folder without its marker is not trusted either.
        std::fs::remove_file(home.path().join("ui").join("1.2.3.sha256")).unwrap();
        interface_dir(&source(home.path(), Some(&sha(&new)), &new_url))
            .await
            .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn the_override_folder_is_served_without_a_download() {
        let home = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("index.html"), INDEX).unwrap();
        // Port 9 is closed: a download would fail.
        let mut source = source(home.path(), None, "http://127.0.0.1:9/ax-admin-ui.tar.gz");
        source.override_dir = Some(folder.path().to_path_buf());
        assert_eq!(interface_dir(&source).await.unwrap(), folder.path());
        assert!(!home.path().join("ui").exists());

        // A folder that is not an interface is refused by name.
        let empty = tempfile::tempdir().unwrap();
        source.override_dir = Some(empty.path().to_path_buf());
        let error = interface_dir(&source).await.unwrap_err();
        assert!(error.contains(UI_DIR_ENV), "{error}");
    }

    #[tokio::test]
    async fn a_build_without_a_pinned_hash_downloads_nothing() {
        let home = tempfile::tempdir().unwrap();
        let bytes = archive(&[("index.html", INDEX)]);
        let (url, hits) = serve(bytes).await;
        let error = interface_dir(&source(home.path(), None, &url))
            .await
            .unwrap_err();
        assert!(error.contains(UI_DIR_ENV), "{error}");
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert!(!home.path().join("ui").exists());
    }

    #[tokio::test]
    async fn a_failed_download_names_the_address_and_the_override() {
        let home = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:9/ax-admin-ui.tar.gz";
        let pinned = sha(b"anything");
        let error = interface_dir(&source(home.path(), Some(&pinned), url))
            .await
            .unwrap_err();
        for expected in [url, UI_DIR_ENV, UI_URL_ENV, pinned.as_str()] {
            assert!(error.contains(expected), "no {expected} in: {error}");
        }
    }

    /// Entries that would write outside the folder, or that are not regular
    /// files, refuse the whole archive, also when its hash is the pinned one.
    #[tokio::test]
    async fn traversal_and_link_entries_are_refused() {
        let cases = [
            (
                raw_archive(b"../evil.txt", tar::EntryType::Regular, None),
                "leaves the folder",
            ),
            (
                raw_archive(b"assets/../../evil.txt", tar::EntryType::Regular, None),
                "leaves the folder",
            ),
            (
                raw_archive(b"/tmp/ax-admin-evil.txt", tar::EntryType::Regular, None),
                "leaves the folder",
            ),
            (
                raw_archive(b"link", tar::EntryType::Symlink, Some("/etc/passwd")),
                "not a regular file",
            ),
            (
                raw_archive(b"hard", tar::EntryType::Link, Some("index.html")),
                "not a regular file",
            ),
        ];
        for (bytes, reason) in cases {
            let outer = tempfile::tempdir().unwrap();
            let home = outer.path().join("home");
            let (url, _) = serve(bytes.clone()).await;
            let error = interface_dir(&source(&home, Some(&sha(&bytes)), &url))
                .await
                .unwrap_err();
            assert!(error.contains(reason), "{error}");
            // Nothing is left: no cache folder, no marker, no staging folder,
            // and nothing beside ax-admin's home.
            let left: Vec<_> = std::fs::read_dir(home.join("ui"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert!(left.is_empty(), "{left:?}");
            let beside: Vec<_> = std::fs::read_dir(outer.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(beside.len(), 1, "{beside:?}");
        }
    }

    #[test]
    fn an_archive_without_an_index_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let bytes = archive(&[("assets/app.js", "1")]);
        let source = source(home.path(), Some(&sha(&bytes)), "unused");
        let error = install(&source, &sha(&bytes), &bytes).unwrap_err();
        assert!(error.contains("no index.html"), "{error}");
        assert!(!source.cache_dir().exists());
    }

    #[test]
    fn only_a_full_sha256_counts_as_pinned() {
        assert!(is_sha256(&sha(b"x")));
        assert!(!is_sha256(""));
        assert!(!is_sha256("abc"));
        assert!(!is_sha256(&"g".repeat(64)));
        assert_eq!(
            release_url("2026.5.0"),
            "https://github.com/GaryWenneker/ax/releases/download/v2026.5.0/ax-admin-ui.tar.gz"
        );
        assert!(is_loopback("http://127.0.0.1:8000/x"));
        assert!(is_loopback("http://localhost/x"));
        assert!(!is_loopback("https://github.com/x"));
    }
}

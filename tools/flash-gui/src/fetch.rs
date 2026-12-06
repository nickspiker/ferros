//! The signed release, fetched once at the start: checked against the ferros key before anything in it is trusted, and the mark (logo.vsf, role `logo`) taken from it, checked against its BLAKE3.
//! `base` is https://get.ferros.org, or a directory a staged release sits in (tools/flash/publish.sh's output), so the window can be tried against a release before it is published.

use ferros_flash::release::{FERROS_PUB, Release, Role};

/// What the fetch found.
pub struct Fetched {
    pub release: Release,
    /// The signed document itself, as fetched: an update hands this one to the device (update.rs `send`), so the device is offered the release the window showed.
    pub doc: Vec<u8>,
    /// The mark's VSF document, when the release carries one.
    pub logo: Option<Vec<u8>>,
    /// What became of the command line tool beside the window (`sibling`): the words for the log, or why not.
    pub tool: Result<String, String>,
    /// The releases this computer's earlier runs read, by commit and number (runlog `releases_known`): a device's commit named by its number when the door says only the commit.
    pub known: Vec<([u8; 20], u64)>,
}

/// The release's name for this platform (tools/flash/publish.sh: windows-x86_64, linux-x86_64, macos-arm64).
fn platform() -> String {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        a => a,
    };
    format!("{}-{}", std::env::consts::OS, arch)
}

/// The command line tool beside this window (owner, 2026-12-03: the installer script downloads the window alone, and the window, which checks the release by the ferros key, fetches its own sibling): the release's tool for this platform that is not the window itself, written beside the running executable when it is not there or is not this build, runnable, whole before it takes the name.
pub fn sibling(base: &str, release: &Release) -> Result<String, String> {
    let platform = platform();
    let art = release
        .artefacts
        .iter()
        .find(|a| a.role == Role::Tool && a.platform == platform && !a.name.contains("gui"))
        .ok_or_else(|| format!("no command line tool for {platform} in the release"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("the window's executable has no directory")?;
    let path = dir.join(&art.name);
    if let Ok(have) = std::fs::read(&path) {
        if art.check(&have).is_ok() {
            return Ok(format!("{} beside the window is this build", art.name));
        }
    }
    let bytes = get(base, &art.file_name())?;
    art.check(&bytes)?;
    let tmp = dir.join(format!("{}.new", art.name));
    std::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(format!("{} fetched and put beside the window, A#{} bytes", art.name, bytes.len()))
}

/// One file of the release's host, by name.
fn get(base: &str, name: &str) -> Result<Vec<u8>, String> {
    if base.starts_with("http://") || base.starts_with("https://") {
        let r = ureq::get(&format!("{base}/{name}")).call().map_err(|e| e.to_string())?;
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut r.into_reader(), &mut b).map_err(|e| e.to_string())?;
        Ok(b)
    } else {
        std::fs::read(std::path::Path::new(base).join(name)).map_err(|e| format!("{base}/{name}: {e}"))
    }
}

/// The release and its mark.
pub fn release(base: &str) -> Result<Fetched, String> {
    let doc = get(base, "release.vsf")?;
    let release = Release::verify(&doc, &FERROS_PUB)?;
    let logo = match release.find(Role::Logo, "", "") {
        Some(art) => {
            let bytes = get(base, &art.file_name())?;
            art.check(&bytes)?;
            Some(bytes)
        }
        None => None,
    };
    let tool = sibling(base, &release);
    let known = ferros_flash::runlog::releases_known(&ferros_flash::runlog::default_dir());
    Ok(Fetched { release, doc, logo, tool, known })
}

/// The fetch on its own thread; `deliver` gets the result once.
pub fn start(base: String, deliver: impl FnOnce(Result<Fetched, String>) + Send + 'static) {
    std::thread::Builder::new()
        .name("release fetch".into())
        .spawn(move || deliver(release(&base)))
        .expect("the release fetch thread");
}

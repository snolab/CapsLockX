//! Where otoji is, and the speech model that it reads.
//!
//! otoji recognizes the speech, as a program of its own. clx loads no speech model itself: up
//! to 2.1.0 it did when otoji was missing, at every start, and took 2.4 GB of memory also from
//! people who never spoke to it.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The oldest otoji that does all that clx asks for.
const OLDEST: [u32; 3] = [0, 2, 6];

/// The otoji that clx installs, see `voice_setup`.
pub const VERSION: &str = "0.2.7";

/// The model that otoji reads unless it is told otherwise.
pub const MODEL: &str = "sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17";

/// An otoji that is new enough. One that the user has installed comes first, because they
/// keep it up to date. This starts programs, so it is not for the thread that handles keys.
pub fn find() -> Option<PathBuf> {
    find_since(OLDEST)
}

/// The same, but a copy that an older clx has installed counts as missing.
pub fn find_up_to_date() -> Option<PathBuf> {
    find_since(version_in(VERSION)?)
}

fn find_since(oldest_own_copy: [u32; 3]) -> Option<PathBuf> {
    let name = format!("otoji{}", std::env::consts::EXE_SUFFIX);
    let of_the_user = folders_of_the_user()
        .into_iter()
        .map(|folder| folder.join(&name));
    of_the_user
        .filter(|program| program.is_file())
        .find(|program| {
            let version = version_of(program);
            version.is_some_and(|version| version >= OLDEST) && !is_node_script(program)
        })
        .or_else(|| {
            // One that does not start counts as missing, and is replaced.
            let copy = own_copy(&own_folder()?, oldest_own_copy);
            copy.filter(|program| version_of(program).is_some())
        })
}

fn folders_of_the_user() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    let exe = std::env::current_exe().ok();
    if let Some(beside_clx) = exe.as_deref().and_then(Path::parent) {
        folders.push(beside_clx.to_path_buf());
        folders.push(beside_clx.join("lib/otoji/target/release"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path));
    }
    // An app that was not started from a terminal has none of these on its PATH.
    if let Some(home) = dirs::home_dir() {
        let of_package_managers = [
            ".bun/bin",
            ".local/bin",
            ".npm-global/bin",
            ".volta/bin",
            "Library/pnpm",
            ".cargo/bin",
        ];
        folders.extend(of_package_managers.map(|folder| home.join(folder)));
    }
    folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    folders
}

/// clx's own folder for otoji. Each copy in it is in a folder named by its version.
pub fn own_folder() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("CapsLockX").join("otoji"))
}

/// The newest copy in clx's own folder, if that is not older than `oldest`.
pub fn own_copy(folder: &Path, oldest: [u32; 3]) -> Option<PathBuf> {
    let mut copies = own_copies(folder);
    copies.retain(|(version, copy)| *version >= oldest && copy.join("bin/otoji").is_file());
    Some(copies.into_iter().max()?.1.join("bin/otoji"))
}

/// Delete the copies that are older than the one that clx installs. Their folders are named by
/// nothing but the version, so one that somebody else has put there stays.
pub fn remove_older_copies(folder: &Path) {
    for (version, copy) in own_copies(folder) {
        let is_ours = copy.ends_with(version.map(|number| number.to_string()).join("."));
        if is_ours && Some(version) < version_in(VERSION) {
            let _ = std::fs::remove_dir_all(copy);
        }
    }
}

/// The folders in clx's own folder that are named by a version.
fn own_copies(folder: &Path) -> Vec<([u32; 3], PathBuf)> {
    let copies = std::fs::read_dir(folder).into_iter().flatten().flatten();
    copies
        .filter_map(|copy| Some((version_in(copy.file_name().to_str()?)?, copy.path())))
        .collect()
}

/// npm and bun install a script. Its first run puts the program in its place, if it may. If it
/// may not, clx cannot use it: ending the script does not have to end otoji, and then the
/// microphone would stay open.
fn is_node_script(program: &Path) -> bool {
    let mut begin = [0; 64];
    let length = File::open(program).and_then(|mut file| file.read(&mut begin));
    let begin = String::from_utf8_lossy(&begin[..length.unwrap_or(0)]).into_owned();
    let line = begin.lines().next().unwrap_or_default();
    line.starts_with("#!") && (line.contains("node") || line.contains("bun"))
}

/// What `otoji --version` answers. None if it is broken, or so old that it does not know that.
pub fn version_of(program: &Path) -> Option<[u32; 3]> {
    let mut otoji = Command::new(program);
    // The script of npm needs node or bun.
    let mut folders = folders_of_the_user();
    folders.extend(program.parent().map(Path::to_path_buf));
    if let Ok(path) = std::env::join_paths(folders) {
        otoji.env("PATH", path);
    }
    let mut otoji = otoji
        .arg("--version")
        .envs(NO_REBUILD)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let asked = Instant::now();
    while otoji.try_wait().ok()?.is_none() {
        if asked.elapsed() > Duration::from_secs(10) {
            let _ = otoji.kill();
            let _ = otoji.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut answer = String::new();
    otoji.stdout.take()?.read_to_string(&mut answer).ok()?;
    version_in(answer.strip_prefix("otoji ")?)
}

/// An otoji from a checkout builds itself anew when its source has changed, and starts again.
pub const NO_REBUILD: [(&str, &str); 2] = [("OTOJI_RELAUNCHED", "1"), ("OTOJI_REBUILDING", "1")];

/// The version that a text begins with, such as `0.2.6 (built 2026-12-17 21:41)`.
fn version_in(text: &str) -> Option<[u32; 3]> {
    let mut numbers = text.split(|c: char| !c.is_ascii_digit());
    let mut next = || numbers.next()?.parse().ok();
    Some([next()?, next()?, next()?])
}

/// Whether otoji will have a model to read.
pub fn has_model() -> bool {
    is_model(&chosen_model()) || is_model(&models().join(MODEL))
}

/// The model to name to otoji when the one that it is set to is not there.
pub fn other_model() -> Option<PathBuf> {
    let usual = models().join(MODEL);
    (!is_model(&chosen_model()) && is_model(&usual)).then_some(usual)
}

/// Where otoji keeps its models.
pub fn models() -> PathBuf {
    let set = std::env::var_os("OTOJI_CACHE_DIR").map(PathBuf::from);
    set.unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".cache/otoji"))
}

/// The model that otoji is set to. It goes by the same rules, in `SenseVoiceConfig::from_env`.
fn chosen_model() -> PathBuf {
    if let Some(folder) = std::env::var_os("OTOJI_SENSEVOICE_DIR") {
        return folder.into();
    }
    let in_settings = || {
        let file = super::voice_otoji::otoji_data_dir().join("config.json");
        let settings = std::fs::read_to_string(file).ok()?;
        let settings: serde_json::Value = serde_json::from_str(&settings).ok()?;
        Some(settings["sherpa_model_variant"].as_str()?.to_string())
    };
    let variant = std::env::var("OTOJI_SENSEVOICE_VARIANT").ok();
    let variant = variant.filter(|name| !name.is_empty()).or_else(in_settings);
    let variant = variant.filter(|name| !name.is_empty());
    models().join(variant.as_deref().unwrap_or(MODEL))
}

fn is_model(folder: &Path) -> bool {
    let has = |file: &str| folder.join(file).is_file();
    has("tokens.txt") && (has("model.int8.onnx") || has("model.onnx"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, deleted at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            let name = format!("clx-otoji-files-{test}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self, path: &str) -> PathBuf {
            let file = self.0.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "").unwrap();
            file
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(
            version_in("0.2.6 (built 2026-12-17 21:41)\n"),
            Some([0, 2, 6])
        );
        assert_eq!(version_in("0.10.0-beta.2"), Some([0, 10, 0]));
        assert!(version_in("0.10.0") > version_in("0.2.6"));
        assert!(version_in("0.1.62").is_some_and(|version| version < OLDEST));
        assert!(version_in(VERSION) >= Some(OLDEST));
        // An old otoji answers with its usage line.
        assert_eq!(version_in("node <room>"), None);
        assert_eq!(version_in(""), None);
    }

    #[test]
    fn the_newest_own_copy_counts_and_not_one_that_is_too_old_or_not_finished() {
        let folder = Folder::new("own-copy");
        let own_copy = |oldest| own_copy(&folder.0, oldest);
        assert_eq!(own_copy(OLDEST), None);
        folder.file("0.2.5/bin/otoji");
        folder.file("new/bin/otoji");
        assert_eq!(own_copy(OLDEST), None);
        // From an older clx.
        let older = folder.file("0.2.6/bin/otoji");
        assert_eq!(own_copy(OLDEST), Some(older));
        assert_eq!(own_copy([0, 2, 7]), None);
        let newest = folder.file("0.2.10/bin/otoji");
        folder.file("0.2.11/README.md");
        assert_eq!(own_copy(OLDEST), Some(newest.clone()));
        assert_eq!(own_copy([0, 2, 7]), Some(newest));
    }

    #[test]
    fn only_older_copies_are_deleted() {
        let folder = Folder::new("older-copies");
        let old = [folder.file("0.2.6/bin/otoji"), folder.file("0.1.90/a")];
        let ours = folder.file(&format!("{VERSION}/bin/otoji"));
        let others = ["90.0.1/a", "0.2.6 mine/a", "notes/0.2.6"].map(|path| folder.file(path));
        remove_older_copies(&folder.0);
        assert!(!old.iter().any(|file| file.parent().unwrap().exists()));
        assert!(ours.is_file() && others.iter().all(|file| file.is_file()));
        remove_older_copies(&folder.0.join("nowhere"));
    }

    #[test]
    fn a_model_is_complete_with_its_tokens() {
        let folder = Folder::new("model");
        assert!(!is_model(&folder.0));
        folder.file("model.int8.onnx");
        assert!(!is_model(&folder.0));
        folder.file("tokens.txt");
        assert!(is_model(&folder.0));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_asked_for_its_version() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("version");
        let answers = |script: &str| {
            let program = folder.file("otoji");
            std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            let rights = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&program, rights).unwrap();
            version_of(&program)
        };
        assert_eq!(answers("echo \"otoji 0.2.6 (built)\""), Some([0, 2, 6]));
        assert_eq!(answers("echo 'Usage: otoji node <room>'"), None);
        assert_eq!(answers("exit 3"), None);
        assert_eq!(version_of(&folder.0.join("nowhere")), None);

        // As npm does it: a script whose interpreter only the user has on the PATH.
        std::os::unix::fs::symlink("/bin/sh", folder.0.join("clx-test-node")).unwrap();
        let program = folder.0.join("otoji");
        assert!(!is_node_script(&program));
        std::fs::write(&program, "#!/usr/bin/env clx-test-node\necho otoji 0.2.6\n").unwrap();
        assert_eq!(version_of(&program), Some([0, 2, 6]));
        assert!(is_node_script(&program));
        assert!(!is_node_script(Path::new("/bin/sh")));
    }
}

//! Brings otoji and its speech model onto this computer when somebody wants to speak.
//!
//! Without otoji, V says what is missing, and V again installs it. That is not a dialog: V can
//! also be pressed by accident while typing, and a dialog would take the keys that follow.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use sha2::{Digest, Sha256};

use super::otoji_files::{self, VERSION};
use super::voice_otoji::spawn_disabled;
use crate::platform::Platform;

/// A file on a server, and the only content of it that clx accepts.
struct Download {
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
}

/// The otoji that clx installs, `VERSION` of it. It is a package of npm, but needs no Node.js.
/// For another version, compare the files with the `dist.integrity` in the registry before you
/// take their hashes.
const PROGRAM: Option<Download> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some(ARM64)
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some(X64)
} else {
    None
};
const ARM64: Download = Download {
    url: "https://registry.npmjs.org/otoji/-/otoji-0.2.7-darwin-arm64.tgz",
    bytes: 13_791_009,
    sha256: "44605b6fe182126848e67318cbf04fbd42f1943e7f5422006ddf0f68b55f0332",
};
const X64: Download = Download {
    url: "https://registry.npmjs.org/otoji/-/otoji-0.2.7-darwin-x64.tgz",
    bytes: 14_885_655,
    sha256: "d9241895f54076b131aa8e0a33f71d3fea510d1659c1dbe0909dfb018df13c36",
};

/// The speech model `otoji_files::MODEL`.
const MODEL: Download = Download {
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17.tar.bz2",
    bytes: 163_002_883,
    sha256: "7d1efa2138a65b0b488df37f8b89e3d91a60676e416f515b952358d83dfd347e",
};

/// The files of the model with their hashes. The one that otoji looks for comes last.
const MODEL_FILES: [(&str, &str); 3] = [
    (
        "LICENSE",
        "221c6df10b0931a5629adad671ea48fb7747e034c414b6d2bfa275bc3dd4ea17",
    ),
    (
        "tokens.txt",
        "f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc",
    ),
    (
        "model.int8.onnx",
        "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51",
    ),
];

/// The model that clx up to 2.1.0 has downloaded for itself. The same files are in it.
fn old_model() -> PathBuf {
    let cache = dirs::cache_dir().unwrap_or_default().join("capslockx");
    cache.join("sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17")
}

/// How long the offer is shown. For that time, V again means yes.
pub const OFFER: Duration = Duration::from_secs(12);
/// Only not at once: nobody has read the offer before the second press of a double tap.
const READING: Duration = Duration::from_secs(1);
/// How long news is shown.
const NEWS: Duration = Duration::from_secs(6);

const READY: &str =
    "Voice is ready. Hold Space+V and speak.\nA short tap starts and stops live subtitles.";

const TRY_AGAIN: &str = "Press Space+V to try again.";
const OLDER_GOES_ON: &str = "The older one that you have goes on working.";

fn failure(why: &str, what_now: &str) -> String {
    format!("otoji could not be installed: {why}.\n{what_now}")
}

fn offer(megabytes: u64, has_older: bool) -> String {
    let size = match megabytes {
        0 => String::new(),
        _ => format!(" ({megabytes} MB)"),
    };
    if has_older {
        return format!(
            "There is a newer otoji for voice input, version {VERSION}.\n\
             Press Space+V again to install it{size}. Otherwise the older one stays in use."
        );
    }
    format!(
        "Voice input needs otoji, a free program that runs on this Mac.\n\
         Press Space+V again to install it{size}."
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Missing,
    Installing,
    /// The otoji to start. Its model is there too.
    Ready(PathBuf),
}

/// The otoji to start, or how many megabytes have to be downloaded for one. It is told whether
/// one that an older clx has installed will do.
type Look = dyn Fn(bool) -> Result<PathBuf, u64> + Send + Sync;
/// Tells its progress to the function that it is given.
type Install = dyn Fn(&dyn Fn(&str)) -> Result<(), String> + Send + Sync;

pub struct VoiceSetup {
    state: Mutex<State>,
    /// Since when V has something to answer in the overlay.
    asked: Mutex<Option<Instant>>,
    /// For how long: `OFFER`, but less in a test.
    offer: Duration,
    /// An otoji that an older clx has installed will do. The new one is not wanted, or could not
    /// be installed. That is asked again when clx has started again.
    takes_older: AtomicBool,
    /// While it installs: the user has put the overlay away.
    is_hidden: AtomicBool,
    /// Counts the messages in the overlay.
    messages: AtomicU64,
    /// The one that is shown, or 0.
    shown: AtomicU64,
    /// Both can take long and start programs.
    look: Box<Look>,
    install: Box<Install>,
}

impl VoiceSetup {
    pub fn new(
        look: impl Fn(bool) -> Result<PathBuf, u64> + Send + Sync + 'static,
        install: impl Fn(&dyn Fn(&str)) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            state: Mutex::new(State::Missing),
            asked: Mutex::new(None),
            offer: OFFER,
            takes_older: AtomicBool::new(false),
            is_hidden: AtomicBool::new(false),
            messages: AtomicU64::new(0),
            shown: AtomicU64::new(0),
            look: Box::new(look),
            install: Box::new(install),
        }
    }

    /// The one for this computer.
    pub fn shared() -> Arc<Self> {
        static SHARED: Lazy<Arc<VoiceSetup>> =
            Lazy::new(|| Arc::new(VoiceSetup::new(look, install)));
        Arc::clone(&SHARED)
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Look for otoji. Not on the thread that handles the keys.
    pub fn look(&self) -> Result<PathBuf, u64> {
        let found = (self.look)(self.takes_older.load(Ordering::SeqCst));
        let mut state = self.state.lock().unwrap();
        if *state != State::Installing {
            *state = match &found {
                Ok(program) => State::Ready(program.clone()),
                Err(_) => State::Missing,
            };
        }
        found
    }

    fn take_older(&self) -> Result<PathBuf, u64> {
        self.takes_older.store(true, Ordering::SeqCst);
        self.look()
    }

    /// V was pressed, and otoji is not ready. Returns at once.
    pub fn on_press(self: &Arc<Self>, platform: &Arc<dyn Platform>) {
        let asked = self.asked.lock().unwrap().map(|at| at.elapsed());
        if asked.is_some_and(|time| time < READING) {
            return;
        }
        if self.state() == State::Installing {
            // That can take long, so the overlay can be put away.
            match self.is_hidden.fetch_xor(true, Ordering::SeqCst) {
                true => platform.show_voice_overlay(),
                false => platform.hide_voice_overlay(),
            }
            return;
        }
        if asked.is_some_and(|time| time < self.offer) {
            self.install(platform);
            return;
        }
        let (this, platform) = (Arc::clone(self), Arc::clone(platform));
        spawn("voice-look", move || match this.look() {
            Ok(_) => _ = this.say(&platform, READY, NEWS),
            Err(megabytes) => {
                let has_older = (this.look)(true).is_ok();
                let is_ignored = this.ask(&platform, &offer(megabytes, has_older));
                if is_ignored && has_older {
                    let _ = this.take_older();
                }
            }
        });
    }

    /// Install what is missing, and show the progress in the overlay. Returns at once.
    pub fn install(self: &Arc<Self>, platform: &Arc<dyn Platform>) {
        {
            let mut state = self.state.lock().unwrap();
            if *state == State::Installing {
                return;
            }
            *state = State::Installing;
        }
        eprintln!("[CLX] voice: installing otoji");
        *self.asked.lock().unwrap() = Some(Instant::now());
        self.is_hidden.store(false, Ordering::SeqCst);
        self.leave_overlay();
        platform.show_voice_overlay();
        let (this, platform) = (Arc::clone(self), Arc::clone(platform));
        spawn("voice-install", move || {
            let say = |progress: &str| {
                platform.update_voice_subtitle(&format!("{progress}\nSpace+V hides this."));
            };
            say("Installing otoji…");
            let result = (this.install)(&say);
            *this.state.lock().unwrap() = State::Missing;
            let found = match &result {
                Ok(()) => this.look(),
                Err(_) => this.take_older(),
            };
            let why = match (result, &found) {
                (Ok(()), Ok(program)) => {
                    eprintln!("[CLX] voice: installed {}", program.display());
                    this.say(&platform, READY, NEWS);
                    return;
                }
                (Ok(()), Err(_)) => "it is still not there".to_string(),
                (Err(why), _) => why,
            };
            eprintln!("[CLX] voice: otoji is not installed: {why}");
            match found {
                Ok(_) => this.say(&platform, &failure(&why, OLDER_GOES_ON), NEWS),
                Err(_) => this.ask(&platform, &failure(&why, TRY_AGAIN)),
            };
        });
    }

    /// Show something that V again answers with yes, and wait for that. True if nobody has.
    fn ask(&self, platform: &Arc<dyn Platform>, text: &str) -> bool {
        *self.asked.lock().unwrap() = Some(Instant::now());
        self.say(platform, text, self.offer)
    }

    /// Show `text` for some time, and wait until that is over. False if something else has
    /// used the overlay before.
    pub fn say(&self, platform: &Arc<dyn Platform>, text: &str, time: Duration) -> bool {
        let number = self.messages.fetch_add(1, Ordering::SeqCst) + 1;
        self.shown.store(number, Ordering::SeqCst);
        platform.show_voice_overlay();
        platform.update_voice_subtitle(text);
        std::thread::sleep(time);
        let (seen, none) = (Ordering::SeqCst, Ordering::SeqCst);
        let is_over = self.shown.compare_exchange(number, 0, seen, none).is_ok();
        if is_over {
            platform.hide_voice_overlay();
        }
        is_over
    }

    /// Whether a message is in the overlay.
    pub fn is_shown(&self) -> bool {
        self.shown.load(Ordering::SeqCst) != 0
    }

    /// Something else uses the overlay from now on.
    pub fn leave_overlay(&self) {
        self.shown.store(0, Ordering::SeqCst);
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().name(name.into());
    if let Err(e) = thread.spawn(work) {
        eprintln!("[CLX] voice: no thread for {name}: {e}");
    }
}

fn look(takes_older: bool) -> Result<PathBuf, u64> {
    if spawn_disabled() {
        return Err(0);
    }
    let program = match takes_older {
        true => otoji_files::find(),
        false => otoji_files::find_up_to_date(),
    };
    let has_model = otoji_files::has_model();
    match program {
        Some(program) if has_model => Ok(program),
        program => {
            let mut bytes = 0;
            if program.is_none() {
                bytes += PROGRAM.map_or(0, |file| file.bytes);
            }
            let old = old_model();
            if !has_model && !MODEL_FILES.iter().all(|(name, _)| old.join(name).is_file()) {
                bytes += MODEL.bytes;
            }
            Err(bytes.div_ceil(1_000_000))
        }
    }
}

/// The names of a download, and of what is in it, until it is complete.
const ARCHIVE: &str = "download";
const NEW: &str = "new";

fn install(say: &dyn Fn(&str)) -> Result<(), String> {
    if spawn_disabled() {
        return Err("this is a test".into());
    }
    let own = otoji_files::own_folder().ok_or("this user has no folder for it")?;
    fs::create_dir_all(&own).map_err(text)?;
    let result = install_missing(&own, say);
    clean_up();
    result
}

/// Delete what an install leaves behind, also one that ended with clx.
pub fn clean_up() {
    if spawn_disabled() {
        return;
    }
    if let Some(own) = otoji_files::own_folder() {
        let _ = fs::remove_file(own.join(ARCHIVE));
        let _ = fs::remove_dir_all(own.join(NEW));
    }
}

fn install_missing(own: &Path, say: &dyn Fn(&str)) -> Result<(), String> {
    if otoji_files::find_up_to_date().is_none() {
        let program = PROGRAM.ok_or("it has to be installed by hand on this computer")?;
        install_program(own, &program, say)?;
    }
    if !otoji_files::has_model() {
        let to = otoji_files::models().join(otoji_files::MODEL);
        install_model(own, &old_model(), &to, &MODEL, &MODEL_FILES, say)?;
    }
    Ok(())
}

fn install_program(own: &Path, program: &Download, say: &dyn Fn(&str)) -> Result<(), String> {
    let (archive, new) = (own.join(ARCHIVE), own.join(NEW));
    download(program, &archive, "Installing otoji", say)?;
    unpack(&archive, &new)?;
    if otoji_files::version_of(&new.join("bin/otoji")).is_none() {
        return Err("it does not start on this Mac".into());
    }
    let to = own.join(VERSION);
    let _ = fs::remove_dir_all(&to);
    fs::rename(&new, &to).map_err(text)?;
    otoji_files::remove_older_copies(own);
    Ok(())
}

fn install_model(
    own: &Path,
    old: &Path,
    to: &Path,
    model: &Download,
    files: &[(&str, &str)],
    say: &dyn Fn(&str),
) -> Result<(), String> {
    let (archive, new) = (own.join(ARCHIVE), own.join(NEW));
    say("Preparing the speech model…");
    let is_intact =
        |(name, sha256): &(&str, &str)| hash_of(&old.join(name)) == Some(sha256.to_string());
    let from = if files.iter().all(is_intact) {
        old
    } else {
        download(model, &archive, "Getting the speech model", say)?;
        say("Unpacking the speech model…");
        unpack(&archive, &new)?;
        &new
    };
    fs::create_dir_all(to).map_err(text)?;
    for (name, _) in files {
        // Under its real name only when it is complete. On one disk, a copy takes no space.
        let part = to.join(format!("{name}.partial"));
        fs::copy(from.join(name), &part).map_err(text)?;
        fs::rename(&part, to.join(name)).map_err(text)?;
    }
    Ok(())
}

/// Download `file` to the path `to`, and check it. `what` is shown with the progress.
fn download(file: &Download, to: &Path, what: &str, say: &dyn Fn(&str)) -> Result<(), String> {
    let server = file.url.split('/').nth(2).unwrap_or(file.url);
    let client = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .build();
    let answer = client.get(file.url).call().map_err(|e| {
        eprintln!("[CLX] voice: {e}");
        match e {
            ureq::Error::Status(code, _) => format!("{server} answers with error {code}"),
            ureq::Error::Transport(_) => format!("there is no connection to {server}"),
        }
    })?;
    let mut from = answer.into_reader().take(file.bytes + 1);
    let mut out = fs::File::create(to).map_err(text)?;
    let mut hash = Sha256::new();
    let mut part = vec![0; 1 << 16];
    let (mut done, mut shown) = (0, None);
    loop {
        let percent = done * 100 / file.bytes;
        if shown != Some(percent) {
            say(&format!("{what}… {percent}%"));
            shown = Some(percent);
        }
        let size = from.read(&mut part).map_err(|e| {
            eprintln!("[CLX] voice: {}: {e}", file.url);
            format!("the connection to {server} broke off")
        })?;
        if size == 0 {
            break;
        }
        out.write_all(&part[..size]).map_err(text)?;
        hash.update(&part[..size]);
        done += size as u64;
    }
    if format!("{:x}", hash.finalize()) != file.sha256 {
        return Err(format!("{server} did not send the right file"));
    }
    Ok(())
}

/// Unpack an archive into a new folder, without the outermost folder in it.
fn unpack(archive: &Path, to: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to).map_err(text)?;
    let tar = Command::new("/usr/bin/tar")
        .args(["--strip-components", "1", "-C"])
        .arg(to)
        .arg("-xf")
        .arg(archive)
        .output()
        .map_err(text)?;
    if !tar.status.success() {
        let why = String::from_utf8_lossy(&tar.stderr);
        eprintln!("[CLX] voice: tar: {}", why.trim());
        return Err("the file could not be unpacked".into());
    }
    Ok(())
}

fn hash_of(file: &Path) -> Option<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(file).ok()?, &mut hash).ok()?;
    Some(format!("{:x}", hash.finalize()))
}

fn text(e: std::io::Error) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_platform::{Call, MockPlatform};

    /// Let the time pass in which V is not an answer yet.
    fn read(setup: &VoiceSetup) {
        let mut asked = setup.asked.lock().unwrap();
        *asked = asked.and_then(|at| at.checked_sub(READING));
    }

    /// The last text in the overlay, once it contains `part`.
    fn wait_for(platform: &MockPlatform, part: &str) -> String {
        let begin = Instant::now();
        loop {
            let last = platform
                .calls()
                .into_iter()
                .rev()
                .find_map(|call| match call {
                    Call::UpdateVoiceSubtitle(text) => Some(text),
                    _ => None,
                });
            match last {
                Some(text) if text.contains(part) => return text,
                last => assert!(begin.elapsed().as_secs() < 10, "{part:?} not in {last:?}"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Something to install that is there once `there` is set.
    fn setup(
        there: &Arc<AtomicBool>,
        install: impl Fn(&dyn Fn(&str)) -> Result<(), String> + Send + Sync + 'static,
    ) -> (Arc<VoiceSetup>, Arc<MockPlatform>, Arc<dyn Platform>) {
        let there = Arc::clone(there);
        let look = move |_| match there.load(Ordering::SeqCst) {
            true => Ok(PathBuf::from("/x/otoji")),
            false => Err(177),
        };
        let platform = Arc::new(MockPlatform::new());
        let setup = Arc::new(VoiceSetup::new(look, install));
        (setup, Arc::clone(&platform), platform)
    }

    /// The same with an otoji that an older clx has installed. An offer is soon over.
    fn setup_with_older(
        install: impl Fn(&dyn Fn(&str)) -> Result<(), String> + Send + Sync + 'static,
    ) -> (Arc<VoiceSetup>, Arc<MockPlatform>, Arc<dyn Platform>) {
        let look = |takes_older| match takes_older {
            true => Ok(PathBuf::from("/x/older")),
            false => Err(14),
        };
        let mut setup = VoiceSetup::new(look, install);
        setup.offer = Duration::from_millis(100);
        assert_eq!(setup.look(), Err(14));
        let platform = Arc::new(MockPlatform::new());
        (Arc::new(setup), Arc::clone(&platform), platform)
    }

    #[test]
    fn the_first_press_offers_and_the_second_installs() {
        let there = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&there);
        let (setup, log, platform) = setup(&there, move |say| {
            say("Installing otoji… 50%");
            done.store(true, Ordering::SeqCst);
            Ok(())
        });
        setup.on_press(&platform);
        assert!(wait_for(&log, "Press Space+V again").contains("177 MB"));
        assert_eq!(setup.state(), State::Missing);
        read(&setup);
        setup.on_press(&platform);
        wait_for(&log, "Voice is ready");
        assert_eq!(setup.state(), State::Ready("/x/otoji".into()));
        let progress = "Installing otoji… 50%\nSpace+V hides this.";
        let progress = Call::UpdateVoiceSubtitle(progress.into());
        assert!(log.calls().contains(&progress));
    }

    #[test]
    fn a_double_tap_does_not_install() {
        let there = Arc::new(AtomicBool::new(false));
        let (setup, log, platform) = setup(&there, |_| panic!("nobody has said yes"));
        setup.on_press(&platform);
        wait_for(&log, "Press Space+V again");
        setup.on_press(&platform);
        assert_eq!(setup.state(), State::Missing);
        assert_eq!(log.count(|call| *call == Call::HideVoiceOverlay), 0);
    }

    #[test]
    fn the_progress_can_be_put_away_and_the_result_is_shown() {
        let there = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&there);
        let (setup, log, platform) = setup(&there, move |_| {
            while !done.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        });
        setup.install(&platform);
        assert!(wait_for(&log, "Installing").contains("Space+V hides this"));
        let count = |wanted: Call| log.count(|call| *call == wanted);
        let shown = || (count(Call::ShowVoiceOverlay), count(Call::HideVoiceOverlay));
        assert_eq!(shown(), (1, 0));
        setup.on_press(&platform);
        assert_eq!(shown(), (1, 0), "the second press of a double tap");
        read(&setup);
        setup.on_press(&platform);
        assert_eq!(shown(), (1, 1));
        setup.on_press(&platform);
        assert_eq!(shown(), (2, 1));
        setup.on_press(&platform);
        there.store(true, Ordering::SeqCst);
        wait_for(&log, "Voice is ready");
        assert_eq!(shown(), (3, 2));
    }

    #[test]
    fn a_press_after_the_offer_is_gone_does_not_install() {
        let there = Arc::new(AtomicBool::new(false));
        let (setup, log, platform) = setup(&there, |_| panic!("nobody has said yes"));
        *setup.asked.lock().unwrap() = Instant::now().checked_sub(OFFER);
        setup.on_press(&platform);
        wait_for(&log, "Press Space+V again");
        assert_eq!(setup.state(), State::Missing);
    }

    #[test]
    fn a_failure_is_explained_and_the_next_press_tries_again() {
        let there = Arc::new(AtomicBool::new(false));
        let tries = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&tries);
        let (setup, log, platform) = setup(&there, move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Err("there is no connection to example.com".into())
        });
        setup.install(&platform);
        let text = wait_for(&log, "try again");
        assert!(text.contains("no connection to example.com"), "{text}");
        log.clear();
        read(&setup);
        setup.on_press(&platform);
        wait_for(&log, "try again");
        assert_eq!(tries.load(Ordering::SeqCst), 2);
        assert_eq!(setup.state(), State::Missing);
    }

    #[test]
    fn an_older_otoji_goes_on_when_the_new_one_cannot_be_installed() {
        let why = "there is no connection to example.com";
        let (setup, log, platform) = setup_with_older(move |_| Err(why.into()));
        setup.install(&platform);
        let text = wait_for(&log, OLDER_GOES_ON);
        assert!(text.contains(why), "{text}");
        assert_eq!(setup.state(), State::Ready("/x/older".into()));
    }

    #[test]
    fn an_older_otoji_goes_on_when_the_new_one_is_not_wanted() {
        let (setup, log, platform) = setup_with_older(|_| panic!("nobody has said yes"));
        setup.on_press(&platform);
        let text = wait_for(&log, "Press Space+V again");
        assert!(text.contains(VERSION) && text.contains("14 MB"), "{text}");
        let begin = Instant::now();
        while setup.state() == State::Missing {
            assert!(begin.elapsed().as_secs() < 10, "V only offers");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(setup.state(), State::Ready("/x/older".into()));
        assert_eq!(log.count(|call| *call == Call::HideVoiceOverlay), 1);
    }

    #[test]
    fn an_otoji_that_was_installed_by_hand_is_found_without_a_restart() {
        let there = Arc::new(AtomicBool::new(false));
        let (setup, log, platform) = setup(&there, |_| panic!("nothing is missing"));
        assert_eq!(setup.look(), Err(177));
        there.store(true, Ordering::SeqCst);
        setup.on_press(&platform);
        wait_for(&log, "Voice is ready");
        assert_eq!(setup.state(), State::Ready("/x/otoji".into()));
        there.store(false, Ordering::SeqCst);
        assert_eq!(setup.look(), Err(177), "it was removed");
        assert_eq!(setup.state(), State::Missing);
    }

    #[test]
    fn a_message_does_not_hide_what_came_after_it() {
        let there = Arc::new(AtomicBool::new(true));
        let (setup, log, platform) = setup(&there, |_| panic!("nothing is missing"));
        let hides = || log.count(|call| *call == Call::HideVoiceOverlay);
        assert!(setup.say(&platform, "one", Duration::from_millis(1)));
        assert!(!setup.is_shown());
        assert_eq!(hides(), 1);
        std::thread::scope(|scope| {
            let one = scope.spawn(|| setup.say(&platform, "two", Duration::from_millis(300)));
            wait_for(&log, "two");
            assert!(setup.is_shown());
            setup.leave_overlay();
            assert!(!one.join().unwrap());
        });
        assert_eq!(hides(), 1);
    }

    #[test]
    fn texts_fit_into_the_overlay() {
        // It cuts lines of more than 88 characters, and shows four rows of about 60.
        let why = "there is no connection to registry.npmjs.org";
        for text in [
            offer(177, false),
            offer(0, false),
            offer(177, true),
            failure(why, TRY_AGAIN),
            failure(why, OLDER_GOES_ON),
            READY.to_string(),
        ] {
            assert!(
                text.lines().all(|line| line.chars().count() <= 88),
                "{text}"
            );
        }
    }

    #[test]
    fn what_is_downloaded_is_the_version_that_clx_looks_for() {
        for (program, of) in [(ARM64, "arm64"), (X64, "x64")] {
            let end = format!("/otoji-{VERSION}-darwin-{of}.tgz");
            assert!(program.url.ends_with(&end), "{}", program.url);
            assert!(program.bytes > 1_000_000 && program.sha256.len() == 64);
        }
        assert_ne!(ARM64.sha256, X64.sha256);
    }

    /// These need `tar`, and a program that can be started.
    #[cfg(unix)]
    mod files {
        use super::*;
        use std::net::TcpListener;
        use std::os::unix::fs::PermissionsExt;

        /// A folder for one test, deleted at its end.
        struct Folder(PathBuf);

        impl Folder {
            fn new(test: &str) -> Self {
                let name = format!("clx-voice-setup-{test}-{}", std::process::id());
                let folder = std::env::temp_dir().join(name);
                let _ = fs::remove_dir_all(&folder);
                fs::create_dir_all(folder.join("own")).unwrap();
                Self(folder)
            }

            fn file(&self, path: &str, content: &str) -> PathBuf {
                let file = self.0.join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, content).unwrap();
                fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
                file
            }

            /// The folder `name` as an archive on a server.
            fn serve(&self, name: &str) -> Download {
                let archive = self.0.join("served.tgz");
                let tar = Command::new("/usr/bin/tar")
                    .arg("-czf")
                    .arg(&archive)
                    .arg("-C")
                    .arg(&self.0)
                    .arg(name)
                    .status();
                assert!(tar.unwrap().success());
                let content = fs::read(&archive).unwrap();
                let server = TcpListener::bind("127.0.0.1:0").unwrap();
                let url = format!("http://{}/file.tgz", server.local_addr().unwrap());
                let download = Download {
                    url: Box::leak(url.into_boxed_str()),
                    bytes: content.len() as u64,
                    sha256: Box::leak(hash_of(&archive).unwrap().into_boxed_str()),
                };
                std::thread::spawn(move || {
                    for client in server.incoming() {
                        let mut client = client.unwrap();
                        let _ = client.read(&mut [0; 4096]);
                        let length = content.len();
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
                        let _ = client.write_all(head.as_bytes());
                        let _ = client.write_all(&content);
                    }
                });
                download
            }
        }

        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        const OTOJI: &str = "#!/bin/sh\necho 'otoji 0.2.6 (a test)'\n";

        /// What there is in `own`, however old.
        fn own_copy(own: &Path) -> Option<PathBuf> {
            otoji_files::own_copy(own, [0, 0, 0])
        }

        #[test]
        fn the_program_is_downloaded_and_put_where_it_is_found() {
            let folder = Folder::new("program");
            let own = folder.0.join("own");
            folder.file("package/bin/otoji", OTOJI);
            folder.file("own/0.2.6/bin/otoji", OTOJI);
            let program = folder.serve("package");
            let said = Mutex::new(Vec::new());
            let say = |text: &str| said.lock().unwrap().push(text.to_string());
            assert_eq!(install_program(&own, &program, &say), Ok(()));
            let there = own.join(VERSION).join("bin/otoji");
            assert_eq!(own_copy(&own), Some(there));
            assert!(!own.join("0.2.6").exists(), "it takes 40 MB");
            assert_eq!(
                said.lock().unwrap().last().unwrap(),
                "Installing otoji… 100%"
            );
            // Again over the one that is there, as after a damage.
            assert_eq!(install_program(&own, &program, &say), Ok(()));
        }

        #[test]
        fn another_file_than_the_expected_one_is_refused() {
            let folder = Folder::new("other-file");
            let own = folder.0.join("own");
            folder.file("package/bin/otoji", OTOJI);
            let older = folder.file("own/0.2.6/bin/otoji", OTOJI);
            let mut program = folder.serve("package");
            program.sha256 = "0000";
            let why = install_program(&own, &program, &|_| ()).unwrap_err();
            assert!(why.contains("did not send the right file"), "{why}");
            assert_eq!(own_copy(&own), Some(older));
            // One that is longer than expected is not even read to its end.
            program.bytes = 10;
            assert!(install_program(&own, &program, &|_| ()).is_err());
        }

        #[test]
        fn a_program_that_does_not_start_is_not_installed() {
            let folder = Folder::new("no-start");
            let own = folder.0.join("own");
            folder.file("package/bin/otoji", "#!/bin/sh\nexit 1\n");
            let program = folder.serve("package");
            let why = install_program(&own, &program, &|_| ()).unwrap_err();
            assert!(why.contains("does not start"), "{why}");
            assert_eq!(own_copy(&own), None);
        }

        #[test]
        fn a_server_that_is_not_there_is_named() {
            let folder = Folder::new("no-server");
            let port = TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap();
            let program = Download {
                url: Box::leak(format!("http://{port}/x").into_boxed_str()),
                bytes: 1,
                sha256: "",
            };
            let why = install_program(&folder.0.join("own"), &program, &|_| ()).unwrap_err();
            assert_eq!(why, format!("there is no connection to {port}"));
        }

        #[test]
        fn the_model_of_an_older_clx_is_used_again_unless_it_is_damaged() {
            let folder = Folder::new("model");
            let own = folder.0.join("own");
            for (name, content) in [("tokens.txt", "a b"), ("model.int8.onnx", "right")] {
                folder.file(&format!("old/{name}"), content);
                folder.file(&format!("new-model/{name}"), content);
            }
            let hash = |name: &str| hash_of(&folder.0.join("old").join(name)).unwrap();
            let (tokens, model) = (hash("tokens.txt"), hash("model.int8.onnx"));
            let files = [("tokens.txt", &*tokens), ("model.int8.onnx", &*model)];
            let nowhere = Download {
                url: "http://127.0.0.1:1/x",
                bytes: 1,
                sha256: "",
            };
            let (old, to) = (folder.0.join("old"), folder.0.join("models/one"));
            let install =
                |from: &Download, to: &Path| install_model(&own, &old, to, from, &files, &|_| ());
            assert_eq!(install(&nowhere, &to), Ok(()), "without a download");
            assert_eq!(
                fs::read_to_string(to.join("model.int8.onnx")).unwrap(),
                "right"
            );
            assert!(old.join("model.int8.onnx").is_file(), "it is only copied");

            folder.file("old/model.int8.onnx", "damaged");
            let to = folder.0.join("models/two");
            assert!(install(&nowhere, &to).is_err());
            assert!(!to.exists());
            assert_eq!(install(&folder.serve("new-model"), &to), Ok(()));
            assert_eq!(
                fs::read_to_string(to.join("model.int8.onnx")).unwrap(),
                "right"
            );
            let left: Vec<_> = fs::read_dir(&to).unwrap().flatten().collect();
            assert_eq!(left.len(), 2, "{left:?}");
        }
    }
}

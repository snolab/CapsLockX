//! Programs by their names, and the windows of all of them: for `open app` and `switch to`.

use crate::ax::{self, app, attribute, front_app, pid, set, window_id};
use crate::screen_read::{on_screen, title_of};
use capslockx_core::access::Access;
use capslockx_core::platform::Front;
use capslockx_core::programs::{is_called, not_found};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSBundle, NSDate, NSString};
use std::io::Read;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// So long macOS has for saying why it does not open a program. It can also ask the user
/// something, or look at the program for minutes, and then nobody waits for it.
const SAYS_WHY: Duration = Duration::from_secs(3);
/// With a program from there macOS asks or warns, for example when another one has crashed.
const OF_MACOS: &str = "/System/Library/CoreServices";

/// Brings a program to the front, and starts it if it does not run. What this returns says
/// whether it is there.
pub fn open(asked: &str) -> Result<Box<dyn Fn() -> bool>, String> {
    let name = asked.trim();
    let name = name.strip_suffix(".app").unwrap_or(name);
    if name.is_empty() {
        return Err("bad_line: the name of the program is empty".into());
    }
    let names = || installed().into_iter().map(|path| stem(&path));
    let path = path_of(name).ok_or_else(|| not_found(name, names()))?;
    let before = NSDate::date();
    start(name, &path)?;
    let identifier = bundle(&path).and_then(|bundle| bundle.bundleIdentifier());
    Ok(Box::new(move || {
        // This asks for the permission first.
        if crate::screen_read::front().is_err() {
            return false;
        }
        let front = front_app().and_then(|app| pid(&app)).and_then(with_pid);
        let is_asked = |program: &NSRunningApplication| {
            let same = program.bundleIdentifier();
            // Or a part of it, that has the windows.
            path_to(program).is_some_and(|it| it.starts_with(&path))
                || same.is_some() && same == identifier
        };
        front.is_some_and(|front| {
            let is_new = || {
                let started = front.launchDate();
                started.is_some_and(|it| it.timeIntervalSinceDate(&before) > 0.0)
            };
            let warns = || path_to(&front).is_some_and(|it| it.starts_with(OF_MACOS));
            let runs = || {
                let all = NSWorkspace::sharedWorkspace().runningApplications();
                all.iter().any(|program| is_asked(&program))
            };
            let started_it = || {
                let above = std::iter::successors(parent_of(front.processIdentifier()), |pid| {
                    parent_of(*pid)
                });
                above.take(5).filter_map(with_pid).any(|it| is_asked(&it))
            };
            // Some programs only start another one, and end. But if one is gone because it has
            // crashed, or could not start, macOS tells that.
            is_asked(&front) || is_new() && !warns() && (started_it() || !runs())
        })
    }))
}

/// As a click on its icon in the Dock: one that runs without a window opens one.
fn start(name: &str, path: &Path) -> Result<(), String> {
    let opened = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut opened = opened.map_err(|e| format!("cannot open {name:?}: {e}"))?;
    let start = Instant::now();
    loop {
        match opened.try_wait() {
            Ok(None) if start.elapsed() < SAYS_WHY => std::thread::sleep(Duration::from_millis(5)),
            Ok(Some(status)) if !status.success() => {
                let mut why = String::new();
                if let Some(mut said) = opened.stderr.take() {
                    let _ = said.read_to_string(&mut why);
                }
                return Err(format!("macOS does not open {name:?}: {}", why.trim()));
            }
            Ok(Some(_)) => return Ok(()),
            _ => {
                std::thread::spawn(move || opened.wait());
                return Ok(());
            }
        }
    }
}

/// Of a program that runs, or else of one that is installed.
fn path_of(name: &str) -> Option<PathBuf> {
    // The name of the file comes first. The short one can be that of another program too, such
    // as a beta of this one.
    let rank = |path: &Path, shown: Option<String>| {
        let [display, short] = NAMES.map(|key| told_name(path, key));
        let names = [Some(stem(path)), shown, display, short];
        let is_it = |it: &Option<String>| it.as_ref().is_some_and(|it| is_called(it, name));
        names.iter().position(is_it)
    };
    let runs = running().into_iter().filter_map(|program| {
        let path = path_to(&program)?;
        let shown = program.localizedName().map(|name| name.to_string());
        Some((rank(&path, shown)?, path))
    });
    let runs = runs.min_by_key(|(rank, _)| *rank);
    let known = || {
        // It would take a path as it is.
        if name.contains('/') {
            return None;
        }
        // The other way is to go through all folders, and that takes longer.
        #[allow(deprecated)]
        let path =
            NSWorkspace::sharedWorkspace().fullPathForApplication(&NSString::from_str(name))?;
        Some(PathBuf::from(path.to_string()))
    };
    let installed = || {
        let all = installed().into_iter();
        let all = all.filter_map(|path| Some((rank(&path, None)?, path)));
        // Of two that fit as well, the one that runs.
        let all = runs.iter().cloned().chain(all);
        all.min_by_key(|(rank, _)| *rank).map(|(_, path)| path)
    };
    let sure = runs.as_ref().filter(|(rank, _)| *rank == 0);
    let sure = sure.map(|(_, path)| path.clone());
    sure.or_else(known).or_else(installed)
}

/// Those with an icon in the Dock.
fn running() -> Vec<Retained<NSRunningApplication>> {
    let all = NSWorkspace::sharedWorkspace().runningApplications();
    let is_regular = |program: &Retained<NSRunningApplication>| {
        program.activationPolicy() == NSApplicationActivationPolicy::Regular
    };
    all.iter().filter(is_regular).collect()
}

fn with_pid(pid: i32) -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}

/// When a process began, in microseconds. Its number can have been that of another one before.
pub fn start_of(pid: i32) -> Option<u64> {
    let told = process(pid)?;
    Some(told.pbi_start_tvsec * 1_000_000 + told.pbi_start_tvusec)
}

fn parent_of(pid: i32) -> Option<i32> {
    process(pid)?.pbi_ppid.try_into().ok()
}

fn process(pid: i32) -> Option<libc::proc_bsdinfo> {
    let mut told = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: it writes at most `size` bytes there.
    let much = unsafe {
        let told = told.as_mut_ptr().cast();
        libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, told, size)
    };
    // SAFETY: all of it was written, and before that it was zero.
    (much == size).then(|| unsafe { told.assume_init() })
}

pub fn path_with_pid(pid: i32) -> Option<PathBuf> {
    path_to(&*with_pid(pid)?)
}

fn path_to(program: &NSRunningApplication) -> Option<PathBuf> {
    let path = program.bundleURL()?.path()?;
    Some(PathBuf::from(path.to_string()))
}

fn bundle(path: &Path) -> Option<Retained<NSBundle>> {
    NSBundle::bundleWithPath(&NSString::from_str(path.to_str()?))
}

/// Also what is not told in the menu bar: Chrome is "Google Chrome" in the Finder.
fn names_of(program: &NSRunningApplication) -> Vec<String> {
    let shown = program.localizedName().map(|name| name.to_string());
    let others = path_to(program).map(|path| names_at(&path));
    shown
        .into_iter()
        .chain(others.unwrap_or_default())
        .collect()
}

/// How else the program with this number is called than `known`.
pub fn other_names(pid: i32, known: &str) -> Vec<String> {
    let mut names = with_pid(pid).map_or_else(Vec::new, |program| names_of(&program));
    names.retain(|name| !name.is_empty() && name != known);
    names.sort();
    names.dedup();
    names
}

/// As the file is called, and in the language of the user.
fn names_at(path: &Path) -> Vec<String> {
    let told = NAMES.into_iter().filter_map(|key| told_name(path, key));
    std::iter::once(stem(path)).chain(told).collect()
}

/// Where a program tells how it is called. The second one is short.
const NAMES: [&str; 2] = ["CFBundleDisplayName", "CFBundleName"];

fn told_name(path: &Path, key: &str) -> Option<String> {
    let name = bundle(path)?.objectForInfoDictionaryKey(&NSString::from_str(key))?;
    Some(name.downcast::<NSString>().ok()?.to_string())
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// The programs in the usual folders.
fn installed() -> Vec<PathBuf> {
    let home = dirs::home_dir().map(|home| home.join("Applications"));
    let folders = [
        "/Applications",
        "/System/Applications",
        "/System/Applications/Utilities",
        "/System/Library/CoreServices/Applications",
    ];
    let mut found = Vec::new();
    for folder in folders.map(PathBuf::from).into_iter().chain(home) {
        for path in entries(&folder) {
            match is_program(&path) {
                true => found.push(path),
                // Some come in a folder of their own.
                false => found.extend(entries(&path).into_iter().filter(|path| is_program(path))),
            }
        }
    }
    found
}

fn is_program(path: &Path) -> bool {
    path.extension().is_some_and(|it| it == "app")
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    entries.flatten().map(|entry| entry.path()).collect()
}

/// The windows on this desktop from front to back, and after them those in the Dock.
pub fn windows() -> Result<Vec<Front>, String> {
    crate::permission::able(Access::Read)?;
    let shown = on_screen();
    let mut pids: Vec<(i32, bool)> = running()
        .iter()
        .map(|program| (program.processIdentifier(), program.isHidden()))
        .collect();
    for window in shown.iter().filter(|it| it.layer == 0) {
        if !pids.iter().any(|(pid, _)| *pid == window.pid) {
            pids.push((window.pid, false));
        }
    }
    // The system answers about clx on the thread that asks, see `screen_read`.
    pids.retain(|(pid, _)| *pid != std::process::id() as i32);
    // One that does not answer must not hold up the others.
    let found: Vec<(Front, bool)> = std::thread::scope(|scope| {
        let ask = |(pid, hidden)| scope.spawn(move || windows_of(pid, hidden));
        let asked: Vec<_> = pids.into_iter().map(ask).collect();
        let answers = asked.into_iter().filter_map(|it| it.join().ok());
        answers.flatten().collect()
    });
    let mut all: Vec<(usize, Front)> = Vec::new();
    for (mut window, away) in found {
        match shown.iter().position(|it| u64::from(it.id) == window.id) {
            Some(at) => {
                window.area = shown[at].area;
                all.push((at, window));
            }
            None if away => all.push((usize::MAX, window)),
            // On another desktop.
            None => {}
        }
    }
    all.sort_by_key(|(at, _)| *at);
    Ok(all.into_iter().map(|(_, window)| window).collect())
}

/// Each with whether it is in the Dock, or hidden.
fn windows_of(pid: i32, hidden: bool) -> Vec<(Front, bool)> {
    let Some(app) = app(pid) else {
        return Vec::new();
    };
    let name = title_of(&app);
    let also = other_names(pid, &name);
    let windows = elements(&app).into_iter().filter_map(|window| {
        let front = Front {
            id: window_id(&window)?.into(),
            app: name.clone(),
            also: also.clone(),
            title: title_of(&window),
            area: (0, 0, 0, 0),
        };
        Some((front, hidden || is_minimized(&window)))
    });
    windows.collect()
}

fn elements(app: &CFType) -> Vec<CFType> {
    attribute(app, "AXWindows").map_or_else(Vec::new, |windows| ax::list(&windows))
}

fn is_minimized(window: &CFType) -> bool {
    let answer = attribute(window, "AXMinimized").and_then(|it| it.downcast::<CFBoolean>());
    answer == Some(true.into())
}

/// Also out of the Dock.
pub fn bring_to_front(window: &Front) {
    let id = window.id as u32;
    // It can be of a program without an icon in the Dock.
    let shown = on_screen().into_iter().find(|it| it.id == id);
    let all = || running().iter().map(|it| it.processIdentifier()).collect();
    let pids: Vec<i32> = shown.map_or_else(all, |it| vec![it.pid]);
    for pid in pids {
        if pid == std::process::id() as i32 {
            continue;
        }
        let windows = app(pid).map(|app| elements(&app)).unwrap_or_default();
        let Some(it) = windows.iter().find(|it| window_id(it) == Some(id)) else {
            continue;
        };
        if is_minimized(it) {
            set(it, "AXMinimized", &CFBoolean::from(false).as_CFType());
        }
        return crate::output::focus_window(pid, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_has_several_names() {
        let path = path_of("calculator").expect("every Mac has it");
        assert_eq!(stem(&path), "Calculator");
        assert!(names_at(&path).iter().any(|name| name == "Calculator"));
        assert_eq!(path_of("No such program"), None);
        assert!(installed().contains(&path));
    }

    #[test]
    fn a_process_began_once() {
        let own = std::process::id() as i32;
        let began = start_of(own).expect("it runs");
        assert_eq!(start_of(own), Some(began));
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_micros() as u64;
        assert!(began < now && now - began < 24 * 3600 * 1_000_000);
        assert_eq!(start_of(-1), None);
        assert_eq!(
            parent_of(own),
            Some(std::os::unix::process::parent_id() as i32)
        );
    }

    #[test]
    fn an_error_tells_what_is_called_nearly_so() {
        let why = match open("No such calculator") {
            Err(why) => why,
            Ok(_) => panic!("there is none"),
        };
        assert!(why.starts_with("not_found: "), "{why}");
        assert!(why.contains(r#""Calculator""#), "{why}");
        assert!(open(" .app").is_err());
    }
}

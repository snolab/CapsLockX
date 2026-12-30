//! Programs by their names, and the windows of all of them: for `open app` and `switch to`.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use capslockx_core::access::Access;
use capslockx_core::platform::Front;
use capslockx_core::programs::{is_called, not_found};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, ERROR_SUCCESS, FILETIME, HWND, LPARAM, TRUE};
use windows::Win32::Storage::Packaging::Appx::{
    GetApplicationUserModelId, APPLICATION_USER_MODEL_ID_MAX_LENGTH,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
    SHCreateItemInKnownFolder, SHGetKnownFolderItem, ShellExecuteW, KF_FLAG_DEFAULT,
    KF_FLAG_DONT_VERIFY, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId,
    IsIconic, ShowWindowAsync, GWL_EXSTYLE, SW_RESTORE, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
};

use crate::picture::{answers, visible_frame};
use crate::screen_read::{class_of, is_seen, title_of};

/// `System.AppUserModel.ID`: what the Start menu and the taskbar know a program by.
const APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};
/// `System.Link.TargetParsingPath`: the file behind an entry of the Start menu.
const TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};
/// `System.Link.Arguments`: what the entry tells that file to do.
const ARGUMENTS: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674),
    pid: 100,
};

/// A window that answers comes out of the taskbar within that time.
const RESTORES: Duration = Duration::from_secs(1);

/// The program that shows a window.
pub struct Program {
    pub pid: u32,
    path: String,
    /// `Google Chrome` for `chrome.exe`.
    pub name: String,
    pub also: Vec<String>,
}

/// How the Start menu calls the programs that `open` was asked for, by their files in small
/// letters: Word is "Microsoft Word" elsewhere.
static BY_FILE: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

fn by_file() -> MutexGuard<'static, HashMap<String, String>> {
    BY_FILE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The same by `APP_ID`, for all that have one. `None`: it is not there.
static BY_ID: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Mutex::default);

impl Program {
    pub fn of(window: HWND) -> Self {
        let mut pid = pid_of(window);
        // Of a program of another user only the file is known.
        let path_of = |pid| crate::output::process_image_path(pid).or_else(|| file_of(pid));
        let mut path = path_of(pid);
        let id = app_id(window);
        // A store app lives in a frame of another program, but not while it is in the taskbar.
        if class_of(window) == "ApplicationFrameWindow" {
            let away = || id.as_deref().and_then(store_app);
            let guest = guest_of(window, pid).or_else(away);
            pid = guest.unwrap_or(pid);
            // While it starts, there is only the frame.
            path = guest.and_then(path_of);
        }
        let path = path.unwrap_or_default();
        let file = path.rsplit('\\').next().unwrap_or_default();
        let stem = file.strip_suffix(".exe").unwrap_or(file).to_owned();
        let by_id = id.or_else(|| id_of(pid)).and_then(|id| name_by_id(&id));
        let by_file = by_file().get(&path.to_lowercase()).cloned();
        let mut names = [by_id, by_file, Some(stem)].into_iter().flatten();
        let name = crate::screen_read::description_of(&path);
        let name = name.or_else(|| names.next()).unwrap_or_default();
        let mut also: Vec<String> = names.collect();
        also.retain(|other| !other.is_empty() && *other != name);
        also.dedup();
        Self {
            pid,
            path,
            name,
            also,
        }
    }

    fn is_called(&self, name: &str) -> bool {
        let mut names = std::iter::once(&self.name).chain(&self.also);
        names.any(|it| is_called(it, name))
    }
}

/// Such as `notepad.exe`. Everybody may know that much.
fn file_of(pid: u32) -> Option<String> {
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut is_there = Process32FirstW(all, &mut entry).is_ok();
        while is_there && entry.th32ProcessID != pid {
            is_there = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
        let name = &entry.szExeFile;
        let end = name
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(name.len());
        is_there.then(|| String::from_utf16_lossy(&name[..end]))
    }
}

pub fn pid_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// The store app with this `APP_ID`, by the window that it has for itself while it is away.
fn store_app(id: &str) -> Option<u32> {
    let own = |it: &HWND| class_of(*it) == "Windows.UI.Core.CoreWindow";
    let mut pids = every().into_iter().filter(own).map(pid_of);
    pids.find(|pid| id_of(*pid).as_deref() == Some(id))
}

/// The other process that has a window within this one.
fn guest_of(window: HWND, host: u32) -> Option<u32> {
    struct Search(u32, Option<u32>);
    unsafe extern "system" fn each(child: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search.0 as *mut Search);
        let pid = pid_of(child);
        if pid != search.0 {
            search.1 = Some(pid);
        }
        BOOL::from(search.1.is_none())
    }
    let mut search = Search(host, None);
    let _ = unsafe { EnumChildWindows(window, Some(each), LPARAM(&mut search as *mut _ as isize)) };
    search.1
}

/// The windows on this desktop from front to back, and after them those in the taskbar.
pub fn windows() -> Result<Vec<Front>, String> {
    crate::output::able(Access::Read)?;
    let (away, there): (Vec<HWND>, Vec<HWND>) = all().into_iter().partition(|it| is_away(*it));
    let front = |window| {
        let program = Program::of(window);
        Front {
            id: window.0 as u64,
            app: program.name,
            also: program.also,
            title: title_of(window),
            area: visible_frame(window).unwrap_or_default(),
        }
    };
    Ok(there.into_iter().chain(away).map(front).collect())
}

/// Those that are on this desktop, from front to back.
pub fn shown() -> Vec<HWND> {
    all().into_iter().filter(|it| !is_away(*it)).collect()
}

fn is_away(window: HWND) -> bool {
    unsafe { IsIconic(window) }.as_bool()
}

/// Those that have a name, from front to back.
fn all() -> Vec<HWND> {
    every().into_iter().filter(|it| is_a_window(*it)).collect()
}

/// Also those that nobody sees.
fn every() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        (*(all.0 as *mut Vec<HWND>)).push(window);
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// For the user, not only for its program.
fn is_a_window(window: HWND) -> bool {
    let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
    is_seen(window)
        && style & WS_EX_TOOLWINDOW.0 == 0
        && !title_of(window).is_empty()
        // The desktop.
        && !matches!(&class_of(window)[..], "Progman" | "WorkerW")
}

/// Also out of the taskbar. Not if its program does not answer, because this would wait too.
pub fn bring_to_front(id: u64) -> Result<(), String> {
    let window = HWND(id as isize as *mut _);
    if !answers(window) {
        let program = Program::of(window).name;
        return Err(format!(
            "unclear: {program} does not answer; it may be busy"
        ));
    }
    if is_away(window) {
        let _ = unsafe { ShowWindowAsync(window, SW_RESTORE) };
        // Before that it does not come to the front, and then nothing is there.
        let start = Instant::now();
        while is_away(window) && start.elapsed() < RESTORES {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    crate::output::give_front(window);
    Ok(())
}

// ── open app ─────────────────────────────────────────────────────────────────

/// An entry of the Start menu.
struct Entry {
    name: String,
    /// Its name in `shell:AppsFolder`, which is the `APP_ID` of the program if that has one.
    id: String,
    /// Its file, if it is no store app.
    file: Option<String>,
    /// It tells that file what to do, as `cmd.exe /k …` does. So not all that shows a window
    /// with this file is it.
    has_arguments: bool,
}

/// Whether something is there.
type IsThere = Box<dyn Fn() -> bool + Send>;

/// Brings a program to the front, and starts it if it does not run. What this returns says
/// whether it is there.
pub fn open(asked: &str) -> Result<IsThere, String> {
    let name = asked.trim();
    let name = name.strip_suffix(".exe").unwrap_or(name).to_owned();
    if name.is_empty() {
        return Err("bad_line: the name of the program is empty".into());
    }
    if let Some(running) = bring_one_called(&name) {
        return running;
    }
    let entry = on_shell_thread(move || -> Result<Entry, String> {
        let mut entries = entries().map_err(|e| format!("cannot read the Start menu: {e}"))?;
        match entries.iter().position(|it| is_called(&it.name, &name)) {
            Some(at) => Ok(entries.swap_remove(at)),
            None => Err(not_found(&name, entries.into_iter().map(|it| it.name))),
        }
    })?;
    if let Some(file) = entry.file.as_ref().filter(|_| !entry.has_arguments) {
        by_file().insert(file.to_lowercase(), entry.name.clone());
        // It can have run already, under another name than that in the Start menu.
        if let Some(running) = bring_one_called(&entry.name) {
            return running;
        }
    }
    let front = || unsafe { GetForegroundWindow() };
    let number = |window: HWND| window.0 as isize;
    let (first, since) = (number(front()), now());
    let before: Vec<isize> = all().into_iter().map(number).collect();
    let entry = on_shell_thread(move || start(&entry).map(|()| entry))?;
    let is_new = move |window: HWND| !before.contains(&number(window));
    // One of which only one can run brings its old window.
    let file = entry.file.clone();
    let is_brought = move |window: HWND| {
        let has_it = |file: &String| Program::of(window).path.eq_ignore_ascii_case(file);
        number(window) != first && file.as_ref().is_some_and(has_it)
    };
    let is_its = move |window: HWND| {
        let program = Program::of(window);
        // Some only start another one.
        program.is_called(&entry.name) || began(program.pid).is_some_and(|began| began >= since)
    };
    Ok(Box::new(move || {
        let there = front();
        // One that ran before can have made it for this one, as the Windows Terminal does.
        if is_a_window(there) && (is_new(there) || is_brought(there)) {
            return true;
        }
        // Windows often leaves a new one behind the others.
        let new = all().into_iter().find(|it| is_new(*it) && is_its(*it));
        new.is_some_and(|new| bring_to_front(new.0 as u64).is_ok() && front() == new)
    }))
}

/// A window of a program that runs already.
fn bring_one_called(name: &str) -> Option<Result<IsThere, String>> {
    let is_it = |window: &HWND| Program::of(*window).is_called(name);
    let window = all().into_iter().find(is_it)?;
    let name = name.to_owned();
    let is_there = move || {
        // It can also be a dialog of it.
        let front = unsafe { GetForegroundWindow() };
        is_seen(front) && Program::of(front).is_called(&name)
    };
    let brought = bring_to_front(window.0 as u64);
    Some(brought.map(|()| Box::new(is_there) as IsThere))
}

/// In units of 100 ns, as Windows counts.
fn now() -> u64 {
    whole(unsafe { GetSystemTimeAsFileTime() })
}

fn whole(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

fn began(pid: u32) -> Option<u64> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut times = [FILETIME::default(); 4];
        let [began, ended, kernel, user] = &mut times;
        let known = GetProcessTimes(process, began, ended, kernel, user);
        let _ = CloseHandle(process);
        known.ok().map(|()| whole(times[0]))
    }
}

/// The shell wants a thread that is set up for windows.
fn on_shell_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let thread = std::thread::spawn(move || unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let done = work();
        if ready.is_ok() {
            CoUninitialize();
        }
        done
    });
    match thread.join() {
        Ok(done) => done,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// All of the Start menu, also those that are in no folder of files.
fn entries() -> windows::core::Result<Vec<Entry>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        let mut entries = Vec::new();
        loop {
            let mut next = [None];
            // It fails with "false" at the end, which is no error.
            let _ = all.Next(&mut next, None);
            let [Some(item)] = next else { break };
            let known = name_of(&item, SIGDN_NORMALDISPLAY)
                .zip(name_of(&item, SIGDN_PARENTRELATIVEPARSING));
            let Some((name, id)) = known else { continue };
            let more = windows::core::Interface::cast::<IShellItem2>(&item).ok();
            let told = |key| more.as_ref().and_then(|it| it.GetString(key).ok());
            let told = |key| told(key).map(|text| taken(text));
            entries.push(Entry {
                name,
                id,
                file: told(&TARGET),
                has_arguments: told(&ARGUMENTS).is_some_and(|it| !it.trim().is_empty()),
            });
        }
        Ok(entries)
    }
}

unsafe fn name_of(item: &IShellItem, how: SIGDN) -> Option<String> {
    item.GetDisplayName(how).ok().map(|text| taken(text))
}

/// A text that the shell has made for us.
unsafe fn taken(text: PWSTR) -> String {
    let whole = String::from_utf16_lossy(text.as_wide());
    CoTaskMemFree(Some(text.0 as *const _));
    whole
}

/// As a click in the Start menu.
fn start(entry: &Entry) -> Result<(), String> {
    let mut program = format!("shell:AppsFolder\\{}", entry.id);
    let mut what = String::new();
    // What an administrator starts is one too. The Explorer has only the rights of the user.
    if crate::is_elevated() {
        what = format!("\"{program}\"");
        let mut folder = [0; 260];
        let length = unsafe { GetWindowsDirectoryW(Some(&mut folder)) } as usize;
        let folder = String::from_utf16_lossy(&folder[..length.min(260)]);
        program = format!("{folder}\\explorer.exe");
    }
    let (program, what) = (HSTRING::from(program), HSTRING::from(what));
    let none = PCWSTR::null();
    let answer = unsafe { ShellExecuteW(None, w!("open"), &program, &what, none, SW_SHOWNORMAL) };
    // Everything up to there is the number of an error.
    match answer.0 as usize {
        0..=32 => Err(format!(
            "Windows does not start {:?}: {}",
            entry.name,
            std::io::Error::last_os_error()
        )),
        _ => Ok(()),
    }
}

/// How the Start menu calls the program with this `APP_ID`.
fn name_by_id(id: &str) -> Option<String> {
    let known = || BY_ID.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(name) = known().get(id).cloned() {
        return name;
    }
    let place = HSTRING::from(id);
    let name = on_shell_thread(move || unsafe {
        let how = KF_FLAG_DONT_VERIFY;
        let item = SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, how, &place);
        name_of(&item.ok()?, SIGDN_NORMALDISPLAY)
    });
    known().insert(id.to_owned(), name.clone());
    name
}

/// What the program of a store app, or of another package, is known by.
fn id_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut id = [0; APPLICATION_USER_MODEL_ID_MAX_LENGTH as usize];
        let mut length = id.len() as u32;
        let known = GetApplicationUserModelId(process, &mut length, PWSTR(id.as_mut_ptr()));
        let _ = CloseHandle(process);
        // With the 0 at the end.
        let length = (length as usize).clamp(1, id.len()) - 1;
        (known == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&id[..length]))
    }
}

/// Only some windows tell it, such as those of store apps.
fn app_id(window: HWND) -> Option<String> {
    // A folder does not, and the Start menu calls it otherwise than its file.
    if class_of(window) == "CabinetWClass" {
        return Some("Microsoft.Windows.Explorer".into());
    }
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).ok()?;
        let id = store.GetValue(&APP_ID).ok()?.to_string();
        (!id.is_empty()).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_of_every_program_is_known() {
        let own = std::env::current_exe().unwrap();
        let file = file_of(std::process::id()).unwrap();
        assert_eq!(own.file_name().unwrap().to_str(), Some(&file[..]));
        // There is none with an odd number.
        assert_eq!(file_of(4_000_001), None);
    }

    #[test]
    fn the_start_menu_has_programs() {
        let entries = on_shell_thread(entries).unwrap();
        assert!(entries.len() > 5, "only {}", entries.len());
        assert!(entries
            .iter()
            .all(|it| !it.name.is_empty() && !it.id.is_empty()));
        // Such as `C:\Windows\regedit.exe`.
        assert!(entries.iter().any(|it| it.file.is_some()));
    }

    #[test]
    fn a_program_that_is_not_there() {
        let why = open("No such program").err().expect("there is none");
        assert!(why.starts_with("not_found: "), "{why}");
        assert!(open(" .exe").is_err());
    }

    #[test]
    fn this_test_began_before_now() {
        let began = began(std::process::id()).unwrap();
        assert!(began <= now());
        assert!(now() - began < 24 * 3600 * 10_000_000);
    }
}

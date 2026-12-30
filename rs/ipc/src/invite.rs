//! What the user gives to an agent, so that it can work with this computer.

use std::path::{Path, PathBuf};

const NAME: &str = if cfg!(windows) {
    "clx-do.exe"
} else {
    "clx-do"
};

/// The `clx-do` beside the program that runs, by its whole path, because it need not be on
/// the PATH of an agent.
pub fn clx_do() -> PathBuf {
    let beside = std::env::current_exe().map(|exe| exe.with_file_name(NAME));
    let there = beside.ok().filter(|file| file.is_file());
    there.unwrap_or_else(|| "clx-do".into())
}

/// As one writes it in a shell. Agents use several on Windows, and only forward slashes are
/// the same in all of them.
fn written(program: &Path, windows: bool) -> String {
    let mut path = program.display().to_string();
    if windows {
        path = path.replace('\\', "/");
    }
    match path.contains(|c: char| !(c.is_alphanumeric() || "/._-:~+".contains(c))) {
        true => format!("\"{path}\""),
        false => path,
    }
}

/// Only for a path in quotes, which PowerShell takes for a text.
fn in_powershell(written: &str, windows: bool) -> &'static str {
    match windows && written.starts_with('"') {
        true => " In PowerShell, write & and a space in front of that path.",
        false => "",
    }
}

/// The text to copy.
pub fn prompt(clx_do: &Path) -> String {
    prompt_for(clx_do, cfg!(windows))
}

fn prompt_for(clx_do: &Path, windows: bool) -> String {
    let clx_do = written(clx_do, windows);
    let hint = in_powershell(&clx_do, windows);
    format!(
        "You can use this computer for me: see what is in the window in front, click, and type. \
         First run this, and work as it says:{hint}\n\
         \n\
         {clx_do} --skill\n\
         \n\
         Then wait for my call, with your name in it:\n\
         \n\
         {clx_do} --listen --once \"your name\"\n\
         \n\
         It ends when I press CapsLock+M. That means: look at what I have in front of me now, and \
         help me with it. If the end of a command in the background wakes you, run it there now, \
         and again after each call. If not, tell me that, and run it when I ask you to wait.\n\
         \n\
         If something is not allowed, tell me which switch to turn on. Never change the settings \
         of CapsLockX yourself.\n"
    )
}

/// For the guide, if `me`, the program that prints it, is not what a shell finds by the name
/// alone.
pub(crate) fn how_to_write(me: &Path, path: Option<&std::ffi::OsStr>) -> Option<String> {
    let same = |file: PathBuf| file.canonicalize().ok() == me.canonicalize().ok();
    let dirs = path.into_iter().flat_map(std::env::split_paths);
    // The first one counts.
    let found = dirs.map(|dir| dir.join(NAME)).find(|file| file.is_file());
    if found.is_some_and(same) {
        return None;
    }
    let clx_do = written(me, cfg!(windows));
    let hint = in_powershell(&clx_do, cfg!(windows));
    Some(format!(
        "On this computer the name alone does not find it. Write this wherever the guide has \
         `clx-do`:{hint}\n\n    {clx_do}\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_works_in_every_shell() {
        let windows = |path: &str| written(Path::new(path), true);
        assert_eq!(
            windows(r"C:\Users\tea\AppData\Local\CapsLockX\clx-do.exe"),
            "C:/Users/tea/AppData/Local/CapsLockX/clx-do.exe"
        );
        let quoted = windows(r"C:\Users\Tea Pot\clx-do.exe");
        assert_eq!(quoted, "\"C:/Users/Tea Pot/clx-do.exe\"");
        assert!(in_powershell(&quoted, true).contains('&'));
        assert_eq!(in_powershell(&quoted, false), "");
        for (path, wanted) in [
            ("/opt/clx-do", "/opt/clx-do"),
            ("/Users/茶/clx-do", "/Users/茶/clx-do"),
            (
                "/Applications/a b.app/clx-do",
                "\"/Applications/a b.app/clx-do\"",
            ),
            ("/a(1)/clx-do", "\"/a(1)/clx-do\""),
            ("clx-do", "clx-do"),
        ] {
            assert_eq!(written(Path::new(path), false), wanted);
        }
    }

    #[test]
    fn the_text_names_the_whole_path() {
        let text = prompt_for(Path::new("/Applications/Caps Lock.app/clx-do"), false);
        let path = "\n\"/Applications/Caps Lock.app/clx-do\"";
        for line in ["--skill\n", "--listen --once \"your name\"\n"] {
            assert!(text.contains(&format!("{path} {line}")), "{text}");
        }
        assert!(
            !text.contains("  ") && !text.contains("PowerShell"),
            "{text}"
        );
        let text = prompt_for(Path::new(r"C:\Tea Pot\clx-do.exe"), true);
        assert!(text.contains("says: In PowerShell"), "{text}");
    }

    #[test]
    fn the_guide_tells_how_to_write_it() {
        let dir = crate::tests::scratch("bin");
        std::fs::create_dir_all(&dir).unwrap();
        let me = dir.join(NAME);
        std::fs::write(&me, "").unwrap();
        let paths = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();
        let there = paths(&[Path::new("/nowhere"), &dir]);
        assert_eq!(how_to_write(&me, Some(&there)), None);
        for path in [None, Some(paths(&[Path::new("/nowhere")]))] {
            let told = how_to_write(&me, path.as_deref()).unwrap();
            assert!(told.contains(&written(&me, cfg!(windows))), "{told}");
        }
        // Another one is in front of it.
        let other = crate::tests::scratch("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(NAME), "").unwrap();
        assert!(how_to_write(&me, Some(&paths(&[&other, &dir]))).is_some());
    }
}

//! Keeping the endpoint file of an elevated clx away from normal processes.
//!
//! Windows stops a normal process from sending input to an elevated window. An
//! elevated clx may send it, so its token must not reach a normal process of
//! the same user. Declared by hand because this crate has no dependencies.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

/// Owned by Administrators, or the user could rewrite the list. Full access
/// for Administrators and SYSTEM, nothing inherited, nobody else.
const ADMIN_ONLY: &str = "O:BAD:P(A;;FA;;;BA)(A;;FA;;;SY)";

const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_ELEVATION_CLASS: i32 = 20;
const SDDL_REVISION_1: u32 = 1;
const GENERIC_WRITE: u32 = 0x4000_0000;
const CREATE_NEW: u32 = 1;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> RawHandle;
    fn CloseHandle(handle: RawHandle) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: RawHandle,
    ) -> RawHandle;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: RawHandle, access: u32, token: *mut RawHandle) -> i32;
    fn GetTokenInformation(
        token: RawHandle,
        class: i32,
        info: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}

/// Whether this process runs as administrator. An error is not a "no".
pub(crate) fn is_elevated() -> io::Result<bool> {
    let mut token: RawHandle = null_mut();
    let mut elevated = 0u32;
    let mut needed = 0u32;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let read = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            (&mut elevated as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut needed,
        );
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if read == 0 {
            return Err(error);
        }
    }
    Ok(elevated != 0)
}

/// Create `path`, which must not exist, readable only by administrators from
/// the moment it exists.
pub(crate) fn create_admin_only(path: &Path) -> io::Result<File> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let sddl: Vec<u16> = ADMIN_ONLY.encode_utf16().chain([0]).collect();
    let mut security = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor: null_mut(),
        inherit: 0,
    };
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut security.descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let handle = CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            0,
            &security,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            null::<c_void>() as RawHandle,
        );
        let error = io::Error::last_os_error();
        LocalFree(security.descriptor);
        if handle as isize == -1 {
            return Err(error);
        }
        Ok(File::from_raw_handle(handle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tcp, Endpoint};
    use std::io::Read;

    const TOKEN_ALL_NEEDED: u32 = 0x0002 | 0x0004 | 0x0008; // duplicate, impersonate, query
    const LUA_TOKEN: u32 = 0x4;

    #[link(name = "advapi32")]
    extern "system" {
        fn CreateRestrictedToken(
            token: RawHandle,
            flags: u32,
            disable_count: u32,
            disable: *const c_void,
            delete_count: u32,
            delete: *const c_void,
            restrict_count: u32,
            restrict: *const c_void,
            new: *mut RawHandle,
        ) -> i32;
        fn ImpersonateLoggedOnUser(token: RawHandle) -> i32;
        fn RevertToSelf() -> i32;
    }

    /// Run `f` with the rights UAC gives this user's normal processes.
    fn as_normal_process<T>(f: impl FnOnce() -> T) -> T {
        let mut token: RawHandle = null_mut();
        let mut normal: RawHandle = null_mut();
        unsafe {
            assert_ne!(
                OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_NEEDED, &mut token),
                0,
                "{}",
                io::Error::last_os_error()
            );
            let made = CreateRestrictedToken(
                token,
                LUA_TOKEN,
                0,
                null(),
                0,
                null(),
                0,
                null(),
                &mut normal,
            );
            assert_ne!(made, 0, "{}", io::Error::last_os_error());
            let switched = ImpersonateLoggedOnUser(normal);
            assert_ne!(switched, 0, "{}", io::Error::last_os_error());
            let result = f();
            assert_ne!(RevertToSelf(), 0);
            CloseHandle(normal);
            CloseHandle(token);
            result
        }
    }

    #[test]
    fn elevated_endpoint_serves_administrators_only() {
        if !is_elevated().unwrap() {
            // Hosted runners are elevated; never let CI pass by skipping.
            assert!(std::env::var_os("CI").is_none(), "CI is not elevated");
            eprintln!("skipped: needs an elevated terminal");
            return;
        }
        let dir = std::env::temp_dir().join(format!("clxipc-acl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = dir.join("open");
        std::fs::write(&open, "x").unwrap();
        let endpoint = Endpoint::at(dir.join("clx-ipc"));
        // A normal clx ran here before: its readable file must not survive.
        std::fs::write(&endpoint.path, "1 old").unwrap();
        let listener = tcp::Listener::bind(&endpoint).unwrap();

        let (control, refused) = as_normal_process(|| {
            (
                std::fs::read(&open).map(|_| ()),
                tcp::connect(&endpoint).map(|_| ()),
            )
        });
        control.expect("a normal process can read ordinary files here");
        assert_eq!(
            refused.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied,
            "a normal process must not get the token"
        );

        let client = tcp::connect(&endpoint).expect("an administrator gets in");
        let mut server = listener.accept().unwrap();
        drop(client);
        let mut hello = String::new();
        server.read_to_string(&mut hello).unwrap();
        assert_eq!(hello, format!("auth {}\n", listener.token().unwrap()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

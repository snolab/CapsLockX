//! Explicit opt-in control of an existing otoji instance. Legacy voice stays
//! untouched. This path never launches apps, changes config or starts CLX.
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: clx otoji --socket <absolute-path> <on|off|toggle|ptt-start|ptt-end|settings|sys-on|sys-off>";

fn parse(args: &[String]) -> Result<(PathBuf, &str), String> {
    if args.len() != 3 || args[0] != "--socket" {
        return Err(USAGE.into());
    }
    let path = PathBuf::from(&args[1]);
    if !path.is_absolute() {
        return Err(USAGE.into());
    }
    let command = args[2].as_str();
    if !matches!(
        command,
        "on" | "off" | "toggle" | "ptt-start" | "ptt-end" | "settings" | "sys-on" | "sys-off"
    ) {
        return Err(USAGE.into());
    }
    Ok((path, command))
}

fn deliver(path: &Path, command: &str) -> Result<(), String> {
    let socket = UnixDatagram::unbound().map_err(|_| "Cannot create control socket")?;
    socket
        .set_nonblocking(true)
        .map_err(|_| "Cannot bound control delivery")?;
    // One attempt only. A successful datagram is not a capture or ASR receipt.
    let sent = socket.send_to(command.as_bytes(), path).map_err(|_| {
        "Command delivery failed or is unknown; no retry or app launch was attempted"
    })?;
    if sent != command.len() {
        return Err(
            "Incomplete command delivery; outcome unknown, do not retry automatically".into(),
        );
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let (path, command) = parse(args)?;
    deliver(&path, command)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }
    #[test]
    fn requires_explicit_endpoint_and_known_single_command() {
        for values in [
            vec![],
            vec!["toggle"],
            vec!["--socket", "relative", "on"],
            vec!["--socket", "/fixture/control.sock", "on\noff"],
            vec!["--socket", "/fixture/control.sock", "unknown"],
            vec!["--socket", "/fixture/control.sock", "on", "extra"],
        ] {
            assert!(parse(&args(&values)).is_err());
        }
        for command in [
            "on",
            "off",
            "toggle",
            "ptt-start",
            "ptt-end",
            "settings",
            "sys-on",
            "sys-off",
        ] {
            assert_eq!(
                parse(&args(&["--socket", "/fixture/control.sock", command])).unwrap(),
                (PathBuf::from("/fixture/control.sock"), command)
            );
        }
    }
    #[test]
    fn sends_one_datagram_only_and_missing_endpoint_fails() {
        std::fs::create_dir_all("tmp").unwrap();
        let path = PathBuf::from(format!("tmp/otoji-bridge-test-{}.sock", std::process::id()));
        let receiver = UnixDatagram::bind(&path).unwrap();
        receiver.set_nonblocking(true).unwrap();
        deliver(&path, "ptt-start").unwrap();
        let mut bytes = [0; 64];
        let count = receiver.recv(&mut bytes).unwrap();
        assert_eq!(&bytes[..count], b"ptt-start");
        assert_eq!(
            receiver.recv(&mut bytes).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(receiver);
        assert!(deliver(&path, "toggle").is_err());
        assert!(
            path.exists(),
            "stale endpoints must not be removed or replaced"
        );
        std::fs::remove_file(&path).unwrap();
        assert!(deliver(&path, "toggle").is_err());
    }
}

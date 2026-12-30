//! `clx-do --listen`: one line for each time that the user calls an agent with CLX+M.
//!
//! It stays connected, and by that clx knows that somebody listens. A call counts as heard
//! when the next line comes from here, and that is after this has written its own. So it is
//! not heard by one that hangs, or that writes into a pipe without a reader. Of a file nobody
//! can tell whether somebody reads it.

use crate::clock::{now, shown, sleep};
use crate::code::Code;
use crate::json::{Json, Object};
use crate::run::{Link, Refusal};
use crate::{kept_out, Conn};
use std::io::{self, Write};
use std::time::Duration;

/// Between two looks whether clx is there again.
const AGAIN: Duration = Duration::from_secs(1);

/// clx says every 20 seconds that nobody has called yet. A clx that says nothing for so long
/// has ended, although the connection is still open: Windows can keep it for ever.
const SILENCE: Duration = Duration::from_secs(45);

/// Nobody may connect while clx begins, so it has to say so for longer than that.
const DENIALS: usize = 3;

pub struct Listener<'a> {
    /// As the user sees it.
    pub name: &'a str,
    /// Since when, in milliseconds since 1970. Of several, clx calls the one that came last,
    /// also if clx is started anew and they all come at once.
    pub since: u64,
    /// Ends after the first call.
    pub once: bool,
    pub json: bool,
}

/// Why it ended.
pub enum End {
    /// `once`, and that was it.
    Called,
    /// Nobody reads the lines.
    Unread,
    /// The clx that runs cannot do this.
    Refused(Refusal),
}

fn patient<S: Conn>(stream: S) -> io::Result<Link<S>> {
    let mut link = Link::new(stream)?;
    link.patience = Some(SILENCE);
    Ok(link)
}

impl Listener<'_> {
    /// Goes on when clx was started anew: `connect` is asked until there is one.
    pub fn listen<S: Conn>(
        &self,
        stream: S,
        out: &mut dyn Write,
        mut connect: impl FnMut() -> io::Result<S>,
    ) -> End {
        let mut link = patient(stream).ok();
        let mut denials = 0;
        let (since, name) = (self.since / 1000, self.name.replace(['\r', '\n'], " "));
        let line = format!("? call {since} {name}");
        loop {
            let answer = match &mut link {
                Some(there) => there.ask(line.trim_end().as_bytes()),
                None => Err(io::ErrorKind::NotConnected.into()),
            };
            match answer {
                // Nobody has called yet.
                Ok(Ok(None)) => {}
                Ok(Ok(Some(call))) => {
                    let call = Json::parse(&call);
                    // It came while this hung, and since then another one has it.
                    if number(&call, "until").is_some_and(|until| until < now()) {
                        continue;
                    }
                    let line = self.tell(&call);
                    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                        return End::Unread;
                    }
                    if self.once {
                        // Any line says that this one was heard.
                        let _ = link.map(|mut there| there.ask(b"? ping"));
                        return End::Called;
                    }
                }
                Ok(Err(refusal)) => {
                    let why = "the clx that runs cannot call an agent; update CapsLockX";
                    return End::Refused(match refusal.code {
                        Code::BadLine => Refusal::new(Code::NotSupported, why),
                        _ => refusal,
                    });
                }
                Err(_) => {
                    link = None;
                    sleep(AGAIN);
                    match connect().and_then(patient) {
                        Ok(again) => (link, denials) = (Some(again), 0),
                        // Waiting does not change that.
                        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                            denials += 1;
                            if denials == DENIALS {
                                return End::Refused(kept_out(&e));
                            }
                        }
                        Err(_) => denials = 0,
                    }
                }
            }
        }
    }

    fn tell(&self, call: &Option<Json>) -> String {
        let of = |key| call.as_ref().and_then(|call| call.get(key)?.text());
        let time = shown(number(call, "at").unwrap_or_else(now));
        if self.json {
            let mut json = Object::new()
                .raw("ok", true)
                .text("event", "clx+m")
                .text("at", &time.replace(' ', "T"));
            for key in ["app", "window"] {
                if let Some(text) = of(key) {
                    json = json.text(key, text);
                }
            }
            return json.end();
        }
        // Not the title of the window: anybody can write something into that, and this line
        // comes to an agent as if from the user.
        match of("app") {
            Some(app) => {
                let app: String = app.chars().filter(|c| !c.is_control()).take(80).collect();
                format!("{time}  CLX+M pressed, in front: \"{app}\"")
            }
            None => format!("{time}  CLX+M pressed"),
        }
    }
}

fn number(call: &Option<Json>, key: &str) -> Option<u64> {
    let number = call.as_ref()?.get(key)?.number()?;
    Some(number as u64)
}

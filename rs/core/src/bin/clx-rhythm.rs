//! `clx-rhythm`: try, check and train the typing rhythm of `mode=human`.
//!
//! It never types, and never sees what is typed elsewhere. Recording happens only on a
//! page that `practice` serves to this computer, after a click on its button.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use capslockx_core::human::Dice;
use capslockx_core::rhythm::{
    distance, early_releases, measures, percentile, steadiness, synthetic, FingerPath, Kind, Part,
    Press, Rhythm, Sample, Stroke,
};
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

const HELP: &str = "clx-rhythm — the typing rhythm of mode=human

  clx-rhythm demo [\"text\"]     print when each key would go down and up; types nothing
  clx-rhythm check [--made-up] compare the rhythms with your recordings, or with made-up ones
  clx-rhythm practice          serve a practice page to this computer, until Ctrl+C.
                               It records only after you press its button
  clx-rhythm train             learn from the recordings, and keep the result if it is better
  clx-rhythm undo              go back to the rhythm before the last training
  clx-rhythm delete [--all]    delete the recordings; --all: also what was learned

  Recordings: ~/.capslockx/typing/*.json (times, kinds of keys, finger distances; no text)
  Learned:    ~/.capslockx/rhythm.json (27 numbers, used from the next key on)
  --dir DIR in front uses another folder instead of ~/.capslockx.
  Nothing is sent anywhere.";

/// Fewer keys say too little about a person.
const ENOUGH: usize = 600;
const LARGEST: usize = 8 << 20;

/// Less than this is chance, or only rounding.
const CLEARLY: f64 = 0.005;

type Runs = Vec<Vec<Sample>>;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut dir = Rhythm::own_file().and_then(|f| Some(f.parent()?.to_owned()));
    if args.first().is_some_and(|a| a == "--dir") && args.len() > 1 {
        dir = Some(args[1].clone().into());
        args.drain(..2);
    }
    let Some(dir) = dir else {
        eprintln!("clx-rhythm: no home folder");
        std::process::exit(1);
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["demo"] => demo("Hello, water bottle", &dir),
        ["demo", text] => demo(text, &dir),
        ["check"] => read(&dir).and_then(|runs| check(&runs, &dir)),
        ["check", "--made-up"] => check(&synthetic(3000, 1.0, &mut Dice::new()), &dir),
        ["train"] => train(&dir),
        ["undo"] => undo(&dir),
        ["practice"] => practice(&dir),
        ["delete"] => delete(&dir).map(|n| println!("deleted {n} recordings")),
        ["delete", "--all"] => delete(&dir).and_then(|n| {
            println!("deleted {n} recordings and what was learned");
            remove(&dir.join("rhythm.json")).and_then(|()| remove(&dir.join(BEFORE)))
        }),
        ["-h" | "--help"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => {
            eprintln!("{HELP}");
            std::process::exit(64);
        }
    };
    if let Err(why) = done {
        eprintln!("clx-rhythm: {why}");
        std::process::exit(1);
    }
}

/// The rhythm that the last training replaced.
const BEFORE: &str = "rhythm.before.json";

fn remove(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn undo(dir: &Path) -> Result<(), String> {
    let (now, before) = (dir.join("rhythm.json"), dir.join(BEFORE));
    if before.exists() {
        std::fs::rename(before, now).map_err(|e| e.to_string())?;
        println!("back to the rhythm before the last training");
    } else {
        remove(&now)?;
        println!("back to the built-in rhythm");
    }
    Ok(())
}

fn own(dir: &Path) -> Option<Rhythm> {
    let text = std::fs::read_to_string(dir.join("rhythm.json")).ok()?;
    Rhythm::from_numbers(&serde_json::from_str::<Vec<f64>>(&text).ok()?)
}

fn demo(text: &str, dir: &Path) -> Result<(), String> {
    let ones: Vec<&str> = text.graphemes(true).collect();
    let presses: Vec<Press> = ones.iter().map(|one| Press::Text(one)).collect();
    let rhythm = own(dir).unwrap_or_default();
    for event in rhythm.plan(&Press::strokes(&presses), &mut Dice::new()) {
        let (ms, way) = (event.at.as_millis(), if event.down { "down" } else { "up" });
        debug_assert_eq!(event.part, Part::Key);
        println!("{ms:>6} ms  {way:<4}  {:?}", ones[event.stroke]);
    }
    Ok(())
}

/// How close each rhythm comes to `runs`.
fn check(runs: &Runs, dir: &Path) -> Result<(), String> {
    let line = |name: &str, runs: &Runs, surprise: Option<f64>| {
        let (holds, gaps, overlap) = measures(runs);
        let ms = |values: &[f64], share| percentile(values, share) * 1000.0;
        print!(
            "{name:<10} hold p50 {:>3.0} p90 {:>3.0} ms   gap p50 {:>3.0} p90 {:>3.0} ms   \
             overlap {:>2.0}%   next gap alike {:>5.2}   modifier up first {:>2.0}%",
            ms(&holds, 0.5),
            ms(&holds, 0.9),
            ms(&gaps, 0.5),
            ms(&gaps, 0.9),
            overlap * 100.0,
            steadiness(runs),
            early_releases(runs) * 100.0
        );
        match surprise {
            Some(surprise) => println!("   surprise {surprise:.3}"),
            None => println!(),
        }
    };
    line("typed", runs, None);
    let (holds, gaps, _) = measures(runs);
    let rhythms = [("built in", Some(Rhythm::default())), ("yours", own(dir))];
    for (name, rhythm) in rhythms {
        let Some(rhythm) = rhythm else { continue };
        let mut dice = Dice::new();
        let copy: Runs = runs.iter().map(|r| rhythm.imitate(r, &mut dice)).collect();
        line(name, &copy, Some(rhythm.surprise(runs)));
        let (h, g, _) = measures(&copy);
        println!(
            "           distance from typed: hold {:.2}, gap {:.2} (0 alike, 1 nothing in common)",
            distance(&h, &holds),
            distance(&g, &gaps)
        );
    }
    Ok(())
}

/// Learns from the earlier recordings and is judged by the later ones.
fn train(dir: &Path) -> Result<(), String> {
    let runs = read(dir)?;
    let keys: usize = runs.iter().map(Vec::len).sum();
    if keys < ENOUGH || runs.len() < 5 {
        return Err(format!(
            "{keys} keys in {} recordings; it takes at least {ENOUGH} in 5",
            runs.len()
        ));
    }
    let (learn, judge) = runs.split_at(runs.len() - runs.len().div_ceil(5));
    let now = own(dir).unwrap_or_default();
    let new = Rhythm::default().trained(learn);
    let (before, after) = (now.surprise(judge), new.surprise(judge));
    println!(
        "learned from {} recordings, judged by {} others: surprise {before:.3} before, {after:.3} now",
        learn.len(),
        judge.len()
    );
    if after.is_nan() || after > before - CLEARLY {
        return Err("not better than before, so nothing was changed".into());
    }
    let file = dir.join("rhythm.json");
    match own(dir) {
        Some(old) => write_private(&dir.join(BEFORE), &json!(old.numbers()).to_string())?,
        None => remove(&dir.join(BEFORE))?,
    }
    write_private(&file, &json!(new.numbers()).to_string())?;
    println!("saved; `mode=human` types like this from now on. `clx-rhythm undo` goes back");
    check(&judge.to_vec(), dir)
}

// ── Recordings ───────────────────────────────────────────────────────────────

fn files(dir: &Path) -> Vec<PathBuf> {
    let listed = std::fs::read_dir(dir.join("typing"));
    let paths = listed.into_iter().flatten().flatten().map(|f| f.path());
    let mut files: Vec<_> = paths
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
}

fn read(dir: &Path) -> Result<Runs, String> {
    let mut runs = Vec::new();
    for file in files(dir) {
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        runs.push(parse(&text).ok_or(format!("{} is damaged", file.display()))?);
    }
    match runs.is_empty() {
        true => Err("there are no recordings; see `clx-rhythm practice`".into()),
        false => Ok(runs),
    }
}

/// Takes only numbers, kinds and yes or no. Anything else is refused.
fn parse(text: &str) -> Option<Vec<Sample>> {
    let rows: Vec<Value> = serde_json::from_str(text).ok()?;
    let mut run = Vec::new();
    for row in rows {
        // Earlier recordings do not say where the finger went.
        let path = match row.get("g") {
            None | Some(Value::Null) => None,
            Some(g) => Some(path(g)?),
        };
        if row.as_object()?.len() != 5 + usize::from(row.get("g").is_some()) {
            return None;
        }
        let times = |m: &Value| Some((m.get(0)?.as_f64()?, m.get(1)?.as_f64()?));
        let modifiers: Option<Vec<_>> = row["m"].as_array()?.iter().map(times).collect();
        let modifiers = modifiers?;
        run.push(Sample {
            stroke: Stroke {
                kind: Kind::from_name(row["k"].as_str()?)?,
                same: row["s"].as_bool()?,
                modifiers: modifiers.len(),
            },
            down: row["d"].as_f64()?,
            up: row["u"].as_f64()?,
            modifiers,
            path,
        });
    }
    Some(run)
}

fn path(g: &Value) -> Option<FingerPath> {
    let [reach, travel, same, turn] = g.as_array()?.as_slice() else {
        return None;
    };
    let sane = |v: &f64| (0.0..=12.0).contains(v);
    Some(FingerPath {
        reach: reach.as_f64().filter(sane)?,
        travel: travel.as_f64().filter(sane)?,
        same_finger: same.as_u64()? == 1,
        turn: turn.as_i64().filter(|t| (-1..=1).contains(t))? as i8,
    })
}

/// Written anew from what was understood, and from zero, so not even the hour is kept.
fn to_text(run: &[Sample]) -> String {
    let first = |s: &Sample| s.modifiers.iter().map(|m| m.0).fold(s.down, f64::min);
    let zero = run.iter().map(first).fold(f64::MAX, f64::min);
    let at = |t: f64| ((t - zero) * 10_000.0).round() / 10_000.0;
    let row = |s: &Sample| {
        let modifiers: Vec<_> = s.modifiers.iter().map(|m| [at(m.0), at(m.1)]).collect();
        json!({"k": s.stroke.kind.name(), "s": s.stroke.same, "d": at(s.down), "u": at(s.up), "m": modifiers,
            "g": s.path.map(|p| json!([p.reach, p.travel, u8::from(p.same_finger), p.turn]))})
    };
    json!(run.iter().map(row).collect::<Vec<_>>()).to_string()
}

fn save(dir: &Path, text: &str) -> Result<usize, String> {
    let run = parse(text).ok_or("that is not a recording")?;
    let next = files(dir)
        .last()
        .and_then(|f| f.file_stem()?.to_str()?.parse::<u32>().ok());
    let name = format!("{:06}.json", next.unwrap_or(0) + 1);
    write_private(&dir.join("typing").join(name), &to_text(&run))?;
    Ok(run.len())
}

fn delete(dir: &Path) -> Result<usize, String> {
    let files = files(dir);
    for file in &files {
        std::fs::remove_file(file).map_err(|e| e.to_string())?;
    }
    Ok(files.len())
}

/// For nobody else on this computer.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let write = || {
        let folder = path.parent().expect("a file in a folder");
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            builder.mode(0o700);
            options.mode(0o600);
        }
        builder.create(folder)?;
        options.open(path)?.write_all(text.as_bytes())
    };
    write().map_err(|e: std::io::Error| format!("{}: {e}", path.display()))
}

// ── The practice page ────────────────────────────────────────────────────────

fn practice(dir: &Path) -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let host = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .to_string();
    let mut dice = Dice::new();
    let secret: String = (0..32)
        .map(|_| char::from_digit(dice.between(0.0, 16.0) as u32, 16).unwrap())
        .collect();
    // Not on the terminal, where it could stay in a log.
    let door = dir.join("practice.html");
    let url = format!("http://{host}/{secret}/");
    let link = format!(
        "<meta http-equiv=\"refresh\" content=\"0;url={url}\"><a href=\"{url}\">Practice</a>"
    );
    write_private(&door, &link)?;
    println!(
        "Open this file in a browser on this computer:\n\n  {}\n",
        door.display()
    );
    println!("Nothing is recorded before you press Start. Ctrl+C ends it.");
    for stream in listener.incoming().flatten() {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = serve(stream, &host, &secret, dir);
    }
    Ok(())
}

fn serve(stream: TcpStream, host: &str, secret: &str, dir: &Path) -> std::io::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?).take(LARGEST as u64);
    let mut head = Vec::new();
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        head.push(line.trim().to_owned());
    }
    let header = |name: &str| {
        head.iter().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    let request = head.first().map(String::as_str).unwrap_or_default();
    let origin = format!("http://{host}");
    // Another name in Host means that a web page points its own name here.
    let ours = header("host") == Some(host);
    let from_page = header("origin") == Some(&origin);
    let length: usize = header("content-length")
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
    let (status, kind, body) = match request
        .strip_suffix(" HTTP/1.1")
        .and_then(|r| r.split_once(' '))
    {
        _ if !ours || length > LARGEST => (403, "text/plain", "no".to_owned()),
        Some(("GET", path)) if path == format!("/{secret}/") => {
            (200, "text/html", include_str!("clx-rhythm.html").to_owned())
        }
        Some(("POST", path)) if from_page && path == format!("/{secret}/save") => {
            let mut text = vec![0; length];
            input.read_exact(&mut text)?;
            match save(dir, &String::from_utf8_lossy(&text)) {
                Ok(keys) => (200, "text/plain", format!("Saved {keys} keys.")),
                Err(why) => (400, "text/plain", why),
            }
        }
        Some(("POST", path)) if from_page && path == format!("/{secret}/delete") => {
            match delete(dir) {
                Ok(n) => (200, "text/plain", format!("Deleted {n} recordings.")),
                Err(why) => (500, "text/plain", why),
            }
        }
        _ => (404, "text/plain", "nothing here".to_owned()),
    };
    write!(
        &stream,
        "HTTP/1.1 {status} -\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; \
         style-src 'unsafe-inline'; connect-src 'self'\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clx-rhythm-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn ask(request: &str, dir: &Path) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let mut client = TcpStream::connect(&host).unwrap();
        client
            .write_all(request.replace("HOST", &host).as_bytes())
            .unwrap();
        serve(listener.accept().unwrap().0, &host, "abc", dir).unwrap();
        let mut answer = String::new();
        let _ = client.read_to_string(&mut answer);
        answer
    }

    fn post(path: &str, body: &str) -> String {
        format!(
            "POST {path} HTTP/1.1\r\nHost: HOST\r\nOrigin: http://HOST\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn a_recording_is_kept_without_letters_and_can_be_deleted() {
        let dir = scratch("keep");
        let good = r#"[{"k":"left","s":false,"d":900.5,"u":900.61234,"m":[[900.4,900.7]]}]"#;
        assert!(ask(&post("/abc/save", good), &dir).contains("Saved 1 keys"));
        let file = &files(&dir)[0];
        let kept = std::fs::read_to_string(file).unwrap();
        assert_eq!(parse(&kept).unwrap()[0].stroke.kind, Kind::Left);
        assert!(!kept.contains("900"), "{kept}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        for bad in [
            r#"[{"k":"q","s":false,"d":1,"u":2,"m":[]}]"#,
            r#"[{"k":"left","s":false,"d":1,"u":2,"m":[],"text":"tea"}]"#,
            r#"[{"k":"left","s":false,"d":1,"u":2,"m":[],"g":[1,0,0,"q"]}]"#,
            "tea",
        ] {
            assert!(
                ask(&post("/abc/save", bad), &dir).starts_with("HTTP/1.1 400"),
                "{bad}"
            );
        }
        let with_path = r#"[{"k":"left","s":false,"d":1,"u":2,"m":[],"g":[1.118,0,0,-1]}]"#;
        let path = parse(&to_text(&parse(with_path).unwrap())).unwrap()[0]
            .path
            .unwrap();
        assert_eq!((path.reach, path.turn), (1.118, -1));
        assert!(ask(&post("/abc/delete", ""), &dir).contains("Deleted 1"));
        assert!(files(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_its_own_page_is_served() {
        let dir = scratch("guard");
        let get = |path: &str, host: &str| format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let page = ask(&get("/abc/", "HOST"), &dir);
        assert!(page.contains("Not recording") && page.contains("default-src 'none'"));
        assert!(ask(&get("/", "HOST"), &dir).starts_with("HTTP/1.1 404"));
        assert!(ask(&get("/abc/", "evil.example"), &dir).starts_with("HTTP/1.1 403"));
        let foreign = post("/abc/delete", "").replace("http://HOST", "http://evil.example");
        assert!(ask(&foreign, &dir).starts_with("HTTP/1.1 404"));
        assert!(!dir.exists());
    }

    #[test]
    fn training_needs_enough_and_must_be_better() {
        let dir = scratch("train");
        assert!(train(&dir).is_err());
        for run in synthetic(1200, 1.5, &mut Dice::new()) {
            save(&dir, &to_text(&run)).unwrap();
        }
        train(&dir).unwrap();
        assert!(own(&dir).is_some());
        // The same again is no improvement.
        assert!(train(&dir).unwrap_err().contains("not better"));
        // Back to what there was before, step by step.
        let first = own(&dir);
        write_private(
            &dir.join(BEFORE),
            &json!(Rhythm::default().numbers()).to_string(),
        )
        .unwrap();
        undo(&dir).unwrap();
        assert!(first != own(&dir) && own(&dir) == Some(Rhythm::default()));
        undo(&dir).unwrap();
        assert_eq!(own(&dir), None);
        delete(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}

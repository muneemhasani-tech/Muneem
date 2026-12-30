//! /site and /fill: the satellite helpers, wired like /plotfind's PLOT_FIND_CMD. Each is an outside program
//! (SITE_CMD, FILL_CMD, e.g. `~/zb-sat/bin/python ~/zb-sat-work/satellite/site.py`; free open data), run with what
//! he sent as one argument. It prints up to 12 plain lines; a last line `IMAGE:/tmp/zb-sat/....png` is a picture to
//! show. Exit 0 = ok, 2 = place not found, 3 = data source down. (A JSON line {"ok","text","image"} is read too.)
//! About 150 s at most. 0 model tokens. When the setting is unset nothing starts.

use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Site,
    Fill,
}
impl Which {
    pub fn env(self) -> &'static str {
        match self {
            Which::Site => "SITE_CMD",
            Which::Fill => "FILL_CMD",
        }
    }
    fn usage(self) -> &'static str {
        match self {
            Which::Site => "Send /site and an area or a pin, like:\n/site Bashundhara block D\n/site pin 23.8128, 90.4310",
            Which::Fill => "Send /fill and an area or a pin, like:\n/fill Purbachal sector 3\n/fill pin 23.8128, 90.4310",
        }
    }
    fn what(self) -> &'static str {
        match self {
            Which::Site => "site check",
            Which::Fill => "fill check",
        }
    }
}

/// The answer: text, and a picture to show when the helper made one.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub text: String,
    pub image: Option<PathBuf>,
}

pub fn not_set_up(w: Which) -> Answer {
    Answer { text: format!("The {} isn't set up on this laptop yet ({} is not set). Nothing was started.", w.what(), w.env()), image: None }
}

/// argv for one ask.
pub fn command_line(base: &str, arg: &str) -> Vec<String> {
    let mut v: Vec<String> = base.split_whitespace().map(String::from).collect();
    // one argument, never parsed by a shell; a leading dash can't be taken for a flag
    v.push(arg.split_whitespace().collect::<Vec<_>>().join(" ").trim_start_matches('-').to_string());
    v
}

fn usable_image(p: &str) -> Option<PathBuf> {
    let p = PathBuf::from(p.trim());
    let ext = p.extension()?.to_str()?.to_lowercase();
    let meta = std::fs::metadata(&p).ok()?;
    (meta.is_file() && meta.len() > 0 && meta.len() <= 10 * 1024 * 1024 && matches!(ext.as_str(), "jpg" | "jpeg" | "png")).then_some(p)
}

/// Read what the helper printed (exit code: 0 ok, 2 place not found, 3 data source down).
pub fn read_output(w: Which, stdout: &str, code: Option<i32>) -> Answer {
    let success = code == Some(0);
    match code {
        Some(2) => {
            let t = stdout.trim();
            return Answer { text: if t.is_empty() { "I couldn't find that place. Try the area's full name, or send a pin like: pin 23.8128, 90.4310".into() } else { t.chars().take(3500).collect() }, image: None };
        }
        Some(3) => {
            let t = stdout.trim();
            return Answer { text: if t.is_empty() { "The free satellite data didn't answer just now. Try again later.".into() } else { t.chars().take(3500).collect() }, image: None };
        }
        _ => {}
    }
    let lines: Vec<&str> = stdout.trim_end().lines().collect();
    if let Some(last) = lines.last().and_then(|l| l.trim().strip_prefix("IMAGE:")) {
        let text = lines[..lines.len() - 1].join("\n").trim().chars().take(3500).collect::<String>();
        return Answer { text: if text.is_empty() { format!("The {} made a picture.", w.what()) } else { text }, image: usable_image(last) };
    }
    if let Some(v) = stdout.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok().filter(|v| v.is_object())) {
        let text = v["text"].as_str().or(v["error"].as_str()).unwrap_or("").trim().to_string();
        if v["ok"] == false {
            return Answer { text: format!("❌ The {} didn't work: {}", w.what(), if text.is_empty() { "no reason given" } else { &text }), image: None };
        }
        return Answer { text: if text.is_empty() { format!("The {} gave no words.", w.what()) } else { text.chars().take(3500).collect() }, image: v["image"].as_str().and_then(usable_image) };
    }
    let t = stdout.trim();
    if t.is_empty() {
        return Answer { text: format!("❌ The {} gave no answer{}.", w.what(), if success { "" } else { " (it stopped with an error)" }), image: None };
    }
    Answer { text: t.chars().take(3500).collect(), image: None }
}

/// Run one ask with the command `cmd` (None = not set up: nothing starts).
pub async fn run(w: Which, cmd: Option<&str>, arg: &str) -> Answer {
    let Some(base) = cmd.filter(|c| !c.trim().is_empty()) else { return not_set_up(w) };
    if arg.trim().is_empty() {
        return Answer { text: w.usage().into(), image: None };
    }
    let argv = command_line(base, arg);
    let mut c = tokio::process::Command::new(&argv[0]);
    c.args(&argv[1..]);
    match crate::executor::output_reaped(c, 180, None).await {
        Err(e) => Answer { text: format!("❌ The {} {e}. Try again later.", w.what()), image: None },
        Ok(out) => read_output(w, &String::from_utf8_lossy(&out.stdout), out.status.code()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_read_as_json_or_plain_text() {
        let d = tempfile::tempdir().unwrap();
        let img = d.path().join("a.jpg");
        std::fs::write(&img, b"\xff\xd8\xff").unwrap();
        let line = serde_json::json!({"ok": true, "text": "Water 1984-2021: never flooded", "image": img.display().to_string()}).to_string();
        let a = read_output(Which::Site, &format!("progress...\n{line}\n"), Some(0));
        assert_eq!((a.text.as_str(), a.image.as_deref()), ("Water 1984-2021: never flooded", Some(img.as_path())));
        let a = read_output(Which::Fill, "{\"ok\":true,\"text\":\"filled\",\"image\":\"/no/such.jpg\"}", Some(0));
        assert!(a.image.is_none(), "a missing picture is left out");
        assert!(read_output(Which::Fill, "{\"ok\":false,\"error\":\"no data\"}", Some(1)).text.contains("didn't work: no data"));
        assert_eq!(read_output(Which::Site, "plain words\n", Some(0)).text, "plain words");
        // the satellite helpers' own shape: plain lines, a last IMAGE: line, exit 2 / 3
        let png = d.path().join("b.png");
        std::fs::write(&png, b"\x89PNG").unwrap();
        let a = read_output(Which::Fill, &format!("Filled: yes, 2019-2021\nDry season pictures: 6\nIMAGE:{}\n", png.display()), Some(0));
        assert_eq!((a.text.as_str(), a.image.as_deref()), ("Filled: yes, 2019-2021\nDry season pictures: 6", Some(png.as_path())));
        assert!(read_output(Which::Site, "", Some(2)).text.contains("couldn't find that place"));
        assert!(read_output(Which::Site, "", Some(3)).text.contains("didn't answer"));
        assert_eq!(command_line("python3 site.py", " Bashundhara  block D "), vec!["python3", "site.py", "Bashundhara block D"]);
        assert_eq!(command_line("python3 site.py", "--no-cache x"), vec!["python3", "site.py", "no-cache x"]);
    }

    #[tokio::test]
    async fn nothing_starts_when_the_setting_is_unset() {
        let a = run(Which::Site, None, "Bashundhara block D").await;
        assert!(a.text.contains("SITE_CMD is not set") && a.text.contains("Nothing was started"));
        let a = run(Which::Fill, Some("  "), "x").await;
        assert!(a.text.contains("FILL_CMD"));
    }

    #[tokio::test]
    async fn the_program_runs_with_the_ask() {
        if std::process::Command::new("sh").arg("-c").arg("true").output().is_err() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("fake.sh");
        std::fs::write(&script, "#!/bin/sh\necho \"got $1\"\n").unwrap();
        let a = run(Which::Site, Some(&format!("sh {}", script.display())), "Uttara").await;
        assert!(a.text.contains("got") && a.text.contains("Uttara"), "{a:?}");
    }
}

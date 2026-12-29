//! `START HERE.html`: the guide, to read later or to print. It goes into the folder with the
//! startup files, and from there to the USB stick.

use crate::advice::{Advice, Try};
use crate::after::Check;
use crate::guide::{Guide, Line};
use crate::install::from_the_stick;
use crate::pc::mac;
use crate::versions::Release;
use hackbook_fetch::recovery::full_exists;
use std::io::Read;
use std::path::Path;

/// Stands in every page that has the whole guide.
const MARK: &str = "<meta name=\"hackbook\" content=\"guide 1\">";

/// The folder is from a Hackbook that wrote the guide into it.
pub(crate) fn has_guide(folder: &Path) -> bool {
    let mut start = Vec::new();
    let read = std::fs::File::open(folder.join("START HERE.html")).and_then(|file| file.take(4096).read_to_end(&mut start));
    read.is_ok() && String::from_utf8_lossy(&start).contains(MARK)
}

const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;max-width:42em;margin:3em auto;padding:0 1em;color:#1d1d1f;background:#fff}\
h1,h2{line-height:1.2}h2{margin-top:2em}li,tr{break-inside:avoid}li{margin:.6em 0}h2,h3{break-after:avoid}\
.save{white-space:pre-line}.box{border:2px solid #1d1d1f;border-radius:8px;padding:.8em 1em;margin:1.5em 0}table{border-collapse:collapse;width:100%}td{border-bottom:1px solid #ccc;padding:.5em .8em .5em 0;vertical-align:top}td:last-child{white-space:nowrap}\
@media print{body{font-size:11pt;margin:0;max-width:none}}";

const LIST_STYLE: &str = ".list{border:1px solid #d9d9de;border-radius:12px;margin:1.6em 0}label{display:flex;flex-direction:row-reverse;gap:1em;justify-content:space-between;align-items:center;padding:.8em 1.1em}\
label+label{border-top:1px solid #d9d9de}input{width:1.3em;height:1.3em;flex:none}small{color:#6e6e73}";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn item(title: &str, body: &str) -> String {
    format!("<li><b>{}</b><br>{}</li>\n", escape(title), escape(body))
}

fn list(lines: impl Iterator<Item = String>) -> String {
    format!("<ul>\n{}</ul>\n", lines.collect::<String>())
}

fn lines(tag: &str, lines: &[Line]) -> String {
    format!("<{tag}>\n{}</{tag}>\n", lines.iter().map(|l| item(&l.title, &l.detail)).collect::<String>())
}

fn settings(title: &str, lines: &[Line]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let row = |l: &Line| format!("<tr><td><b>{}</b><br>{}</td><td>{}</td></tr>\n", escape(&l.title), escape(&l.detail), escape(l.value.as_deref().unwrap_or_default()));
    format!("<h3>{title}</h3>\n<table>\n{}</table>\n", lines.iter().map(row).collect::<String>())
}

/// What is in the files stands with its own name. The others stand with what the person sees.
fn change(one: &Try) -> String {
    let Try { title, body, purpose, symptom, symptom_text, .. } = one;
    match one.used {
        true => item(&format!("{title} (used in these files)"), &format!("{purpose} {body}")),
        false => item(symptom, &format!("{symptom_text} {title}: {body}")),
    }
}

/// `pc` is the name of the PC. Everything that comes from outside is escaped here.
pub(crate) fn page(pc: &str, release: Release, advice: &Advice, guide: &Guide) -> String {
    let Advice { notes, bios, tries, .. } = advice;
    let mut page = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\">{MARK}<meta name=\"viewport\" content=\"width=device-width\"><title>Start here</title>\n<style>{STYLE}</style></head>\n<body>\n\
         <h1>Install macOS {}</h1>\n\
         <p>Hackbook made these files for one PC: <b>{}</b>. They do not fit another PC. Don't share them, because the serial numbers in them are made for this PC.</p>\n\
         <p>The files belong on a USB stick. If you read this in a folder on your PC, open Hackbook there and let it make the stick first. Don't put the files on a drive of this PC.</p>\n",
        release.name(),
        escape(pc),
    );
    page += "<p>Print this page, or open it on your phone. You can't see it on this PC while you install.</p>\n";
    page += &format!("<div class=\"box\"><b>Erase only this drive: {}</b>", escape(&guide.target));
    page += &guide.keep.iter().map(|k| format!("<br>Do not erase {}. {}", escape(&k.title), escape(&k.detail))).collect::<String>();
    page += "</div>\n";
    page += &format!("<h2>1. Change settings in the BIOS</h2>\n<p>{}</p>\n", escape(&bios.open));
    if let Some(key) = &guide.key {
        page += &format!("<p><b>{}</b><br>{}</p>\n", escape(&key.title), escape(&key.detail));
    }
    page += &settings("Change these", &bios.must);
    page += &settings("Look at these. If you can't find one, just go on", &bios.check);
    page += &format!("<p class=\"save\"><b>{}</b>. {}</p>\n", escape(&bios.save.title), escape(&bios.save.detail));
    if let Some(way) = &guide.way {
        page += &format!("<p>{}</p>\n", escape(way.started));
    }
    page += &format!("<h2>2. Install macOS</h2>\n<p>Allow several hours, more if your internet is slow. The screen can stay dark for a while.</p>\n{}", lines("ol", &guide.install));
    if full_exists(mac(release)) {
        page += &format!(
            "<h3>If you chose \u{201c}Without internet\u{201d} in Hackbook</h3>\n<p>All of macOS is on the USB stick then. Leave out the step about the internet. After you have erased the drive, do this instead of choosing Reinstall macOS:</p>\n{}",
            lines("ul", &from_the_stick(release.name()))
        );
    }
    page += &format!("<h2>3. After macOS is installed</h2>\n{}", lines("ul", &guide.after));
    page += &format!("<h2>If something goes wrong</h2>\n<p>{}</p>\n", escape(&guide.undo));
    if !guide.trouble.is_empty() {
        page += "<h2>If the PC does not start with the stick</h2>\n<p>Open the BIOS again and look for these settings. If you can't find one, just go on. If they don't help, change them back.</p>\n";
        page += &settings("More BIOS settings", &guide.trouble);
    }
    if !tries.is_empty() {
        page += "<h2>If macOS does not start, or a part does not work</h2>\n\
                 <p>Hackbook can make the files again with one of these changes. Try one at a time, from top to bottom.</p>\n\
";
        page += if guide.gone {
            "<p>The system with Hackbook in it is gone once you have erased the drive. So put Hackbook on another computer before you begin. If macOS stops, plug the stick in there and choose Edit Startup Files.</p>\n"
        } else {
            "<p>To get back to them, open Hackbook on this PC and choose Check This PC, then Open Last Files, then the tab If it does not start.</p>\n"
        };
        page += &list(tries.iter().map(change));
    }
    if !notes.is_empty() {
        page += "<h2>Good to know</h2>\n";
        page += &list(notes.iter().map(|n| item(&n.title, &n.body)));
    }
    page + "</body>\n</html>\n"
}

/// Hackbook itself starts in this macOS.
pub(crate) fn runs_hackbook(release: Release) -> bool {
    release >= Release::Catalina
}

/// How to open Hackbook in macOS. A browser marks what it gets, and then macOS wants to be told that the app is wanted.
const OPEN: &str = "<div class=\"box\"><b>Hackbook can look for you</b><br>Double-click <b>Open Hackbook</b> on this stick. It gets Hackbook for macOS, checks most of this by itself, and helps later with updates and repairs. It needs the internet once.</div>\n";
const STOPPED: &str = "<h2>If macOS does not want to open it</h2>\n<p>macOS asks about every program that Apple does not know. Hackbook is free and made by volunteers, so it is not registered there.</p>\n\
<ol><li>Close the message with Done. Don't choose Move to Trash.</li>\n<li>Open System Settings, then Privacy &amp; Security. In older versions it is System Preferences, then Security &amp; Privacy.</li>\n\
<li>Scroll down to Security. Beside the name of the file, choose Open Anyway.</li>\n<li>Confirm it once more. macOS asks only the first time.</li></ol>\n";

/// `CHECK IN MACOS.html`: the list of [`crate::after`] for macOS, for people who don't open Hackbook there. The ticks are only for the
/// eye, because the page can't save anything.
pub(crate) fn list_page(pc: &str, release: Release, checks: &[Check]) -> String {
    let row = |check: &Check| format!("<label><input type=\"checkbox\"><span><b>{}</b><br>{}</span></label>\n", escape(check.title), escape(&check.how));
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Check in macOS</title>\n<style>{STYLE}{LIST_STYLE}</style></head>\n<body>\n\
         <h1>Does everything work?</h1>\n\
         <p>Try these in macOS on this PC. Then start your usual system and tell Hackbook what did not work.</p>\n\
         {}<div class=\"list\">\n{}</div>\n{}\
         <p><small>Made by Hackbook for {} and macOS {}. It holds no serial numbers.</small></p>\n</body>\n</html>\n",
        if runs_hackbook(release) { OPEN } else { "" },
        checks.iter().map(row).collect::<String>(),
        if runs_hackbook(release) { STOPPED } else { "" },
        escape(pc),
        release.name(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::Bios;
    use crate::guide::line;
    use crate::words::Question;

    fn advice(text: &str) -> Advice {
        let l = || line(text, text, Some("Set to Off"));
        let one = |used| Try { id: "a".into(), title: text.into(), body: text.into(), purpose: text.into(), symptom: text.into(), symptom_text: text.into(), used };
        Advice {
            notes: vec![Question::new(text, text)],
            bios: Bios { must: vec![l()], check: vec![], save: l(), open: text.into() },
            next: vec![l()],
            tries: vec![one(true), one(false)],
            sounds: vec![],
        }
    }

    fn guide(text: &str) -> Guide {
        let l = || line(text, text, None);
        Guide {
            must: vec![], good: vec![], trouble: vec![l()], save: l(), install: vec![l()], after: vec![l()], target: text.into(), keep: vec![l()], undo: text.into(), bios: text.into(),
            key: Some(l()), way: Some(crate::guide::way(None, false, None)), gone: false,
        }
    }

    #[test]
    fn every_text_is_escaped() {
        let bad = "<script>\"x\" & 'y'</script>";
        let html = page(bad, Release::Sequoia, &advice(bad), &guide(bad));
        assert!(!html.contains("<script") && !html.contains("\"x\"") && !html.contains("'y'"), "{html}");
        // The name, one note, one setting, the last line of the settings and how to open them: 1, 2, 2, 2, 1.
        // Three and four texts of the two changes. Of the guide: the drive, one to keep, the way
        // back, the key, one line in two lists and one more setting: 1, 2, 1, 2, 4, 2.
        assert_eq!(html.matches("&lt;script&gt;&quot;x&quot; &amp; &#39;y&#39;&lt;/script&gt;").count(), 8 + 7 + 12);
    }

    #[test]
    fn the_list_names_the_pc_and_every_check() {
        let checks = crate::after::sample_checks(&crate::sample::ready(), Release::Sequoia);
        let html = list_page("<b>PC</b>", Release::Sequoia, &checks);
        assert_eq!(html.matches("type=\"checkbox\"").count(), 7);
        assert!(html.contains("&lt;b&gt;PC&lt;/b&gt; and macOS Sequoia") && html.contains("HeliPort") && !html.contains("<script"));
        assert!(html.contains("Double-click <b>Open Hackbook</b>") && html.contains("choose Open Anyway"));
        // Hackbook does not start there.
        assert!(!list_page("PC", Release::Mojave, &checks).contains("Open Hackbook"));
    }

    #[test]
    fn it_has_every_part_and_no_empty_table() {
        let html = page("Home PC", Release::Sonoma, &advice("Something"), &guide("Something"));
        for part in ["macOS Sonoma", "Home PC", "1. Change settings in the BIOS", "2. Install macOS", "3. After macOS is installed", "Erase only this drive", "Do not erase", "If something goes wrong", "Good to know", "Change these", "Set to Off", "(used in these files)", "@media print", "Check This PC, then Open Last Files"] {
            assert!(html.contains(part), "{part}");
        }
        assert!(html.contains("Turn off the PC, take out the stick and turn it on again") && html.contains(".save{white-space:pre-line}"));
        // Without this, a phone shows the page as small as on a big screen.
        assert!(html.contains("<meta name=\"viewport\" content=\"width=device-width\">") && html.contains("More BIOS settings"));
        assert!(!html.contains("Look at these") && !html.contains('\u{2014}'));
    }

    #[test]
    fn a_page_without_the_guide_is_noticed() {
        let folder = std::env::temp_dir().join(format!("hackbook-page-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!has_guide(&folder));
        let file = folder.join("START HERE.html");
        std::fs::write(&file, "<!doctype html><title>Start here</title>The USB stick is still missing").unwrap();
        assert!(!has_guide(&folder));
        std::fs::write(&file, page("Home PC", Release::Sonoma, &advice("a"), &guide("a"))).unwrap();
        assert!(has_guide(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

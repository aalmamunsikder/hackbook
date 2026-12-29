//! `hackbook-cli look-at-files --files current`: the tools for a person, or for a script.

use crate::tools::{all, here, home, tool, Call, Form, Stopper, Tool};
use serde_json::{Map, Value};
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;
use std::sync::Arc;

fn shown(name: &str) -> String {
    name.replace('_', "-")
}

/// The texts name the tools as an agent calls them.
fn commands(text: &str) -> String {
    all().fold(text.to_owned(), |text, tool| text.replace(tool.name, &shown(tool.name)))
}

fn help() -> String {
    let mut text = "Hackbook without a window, for the command line and for AI agents.\n\nUsage:\n  hackbook-cli <command> [--name value …] [--json]\n  hackbook-cli <command> --help\n  hackbook-cli mcp          Serves an AI agent over the Model Context Protocol\n\nCommands:\n".to_owned();
    for tool in here() {
        text += &format!("  {:<18}{}\n", shown(tool.name), tool.title);
    }
    if home().is_none() {
        text += "\nOnly on a hackintosh that is running, with the hackbook-cli in Hackbook.app there:\n";
        for tool in all().filter(|tool| tool.is_for_mac()) {
            text += &format!("  {:<18}{}\n", shown(tool.name), tool.title);
        }
    }
    text + "\nTo connect an AI agent, give the full path of this program:\n  Claude    claude mcp add --scope user hackbook -- hackbook-cli mcp\n  ChatGPT   codex mcp add hackbook -- hackbook-cli mcp\n  OpenCode  opencode mcp add hackbook --global -- hackbook-cli mcp\n"
}

fn help_of(tool: &Tool) -> String {
    let mut text = format!("{}\n\n{}\n", tool.title, tool.about);
    for field in tool.fields() {
        let form = match field.form {
            Form::Text => "text".to_owned(),
            Form::Whole => "number".into(),
            Form::Switch => "yes or no".into(),
            Form::Words => "a,b,c".into(),
            Form::OneOf(words) => words.join("|"),
            Form::Changes => "JSON, @file or - for the standard input".into(),
        };
        text += &format!("\n  --{} <{form}>{}\n      {}\n", shown(field.name), if field.needed { "  (needed)" } else { "" }, field.about);
    }
    if tool.fields().iter().any(|field| field.form == Form::Changes) {
        let kinds = tool.schema()["properties"]["changes"]["items"]["properties"]["do"]["description"].as_str().unwrap_or_default().replace(". ", ".\n  ");
        text += &format!("\nChanges, for example [{{\"do\": \"fix\", \"id\": \"scan\"}}]:\n  {kinds}\n");
    }
    commands(&text) + "\n  --json\n      The answer as JSON, for a script.\n"
}

fn given(form: Form, text: &str) -> Result<Value, String> {
    Ok(match form {
        Form::Text | Form::OneOf(_) => text.into(),
        Form::Whole => text.parse::<u64>().map_err(|_| "needs a whole number")?.into(),
        Form::Switch => match text {
            "yes" | "true" | "on" => true.into(),
            "no" | "false" | "off" => false.into(),
            _ => return Err("needs yes or no".into()),
        },
        Form::Words => text.split(',').map(str::trim).filter(|word| !word.is_empty()).collect::<Vec<_>>().into(),
        Form::Changes => {
            let text = match text.strip_prefix('@') {
                Some(file) => std::fs::read_to_string(file).map_err(|error| format!("could not read the file: {error}"))?,
                None if text == "-" => {
                    let mut all = String::new();
                    std::io::stdin().take(4 << 20).read_to_string(&mut all).map_err(|error| error.to_string())?;
                    all
                }
                None => text.to_owned(),
            };
            let value: Value = serde_json::from_str(&text).map_err(|error| format!("needs JSON: {error}"))?;
            if value.is_object() { vec![value].into() } else { value }
        }
    })
}

#[derive(Debug, PartialEq)]
enum Asked {
    Help(String),
    Run { tool: &'static str, given: Map<String, Value>, json: bool },
}

fn asked(words: &[String]) -> Result<Asked, String> {
    let Some((name, rest)) = words.split_first() else { return Ok(Asked::Help(help())) };
    if ["help", "--help", "-h"].contains(&name.as_str()) {
        return Ok(Asked::Help(help()));
    }
    if ["--version", "-V"].contains(&name.as_str()) {
        return Ok(Asked::Help(format!("hackbook-cli {}\n", env!("CARGO_PKG_VERSION"))));
    }
    let tool = tool(&name.replace('-', "_")).ok_or_else(|| format!("There is no command “{name}”. hackbook-cli --help lists them all."))?;
    let (mut map, mut json) = (Map::new(), false);
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--help" | "-h" => return Ok(Asked::Help(help_of(tool))),
            "--json" => json = true,
            _ => {
                let full = word.strip_prefix("--").ok_or_else(|| format!("“{word}” is not clear. Every value needs its name, such as --files current."))?;
                let (option, inside) = full.split_once('=').map_or((full, None), |(option, value)| (option, Some(value.to_owned())));
                let field = tool.fields().iter().find(|field| shown(field.name) == option).ok_or_else(|| format!("{name} has no “--{option}”. hackbook-cli {name} --help lists what it has."))?;
                let text = inside.or_else(|| rest.next().cloned()).ok_or_else(|| format!("--{option} needs a value."))?;
                map.insert(field.name.into(), given(field.form, &text).map_err(|why| format!("--{option} {why}."))?);
            }
        }
    }
    Ok(Asked::Run { tool: tool.name, given: map, json })
}

/// An answer for a person to read.
fn plain(value: &Value, indent: usize, out: &mut String) {
    let space = " ".repeat(indent);
    let word = |value: &Value| match value {
        Value::String(text) => text.replace('\n', &format!("\n{space}  ")),
        Value::Bool(yes) => if *yes { "yes" } else { "no" }.into(),
        other => other.to_string(),
    };
    match value {
        Value::Object(map) => {
            for (name, inner) in map {
                let name = name.replace('_', " ");
                if inner.is_object() || inner.is_array() {
                    out.push_str(&format!("{space}{name}:\n"));
                    plain(inner, indent + 2, out);
                } else {
                    out.push_str(&format!("{space}{name}: {}\n", word(inner)));
                }
            }
        }
        Value::Array(list) => {
            for inner in list {
                if inner.is_object() || inner.is_array() {
                    let mut text = String::new();
                    plain(inner, indent + 2, &mut text);
                    out.push_str(&format!("{space}- {}", text.trim_start()));
                } else {
                    out.push_str(&format!("{space}- {}\n", word(inner)));
                }
            }
        }
        other => out.push_str(&format!("{space}{}\n", word(other))),
    }
}

fn print(text: &str) {
    // Somebody may look only at the first lines and close the pipe.
    let _ = std::io::stdout().write_all(text.as_bytes());
}

pub fn run(words: &[String]) -> ExitCode {
    let (name, map, json) = match asked(words) {
        Ok(Asked::Help(text)) => {
            print(&text);
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Run { tool, given, json }) => (tool, given, json),
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let terminal = std::io::stderr().is_terminal();
    let show = move |part: f64, what: &str| {
        if terminal {
            eprint!("\r\x1b[K{:>3} %  {what}", (part * 100.0) as u32);
        }
    };
    let call = Call { stop: Stopper::default(), show: Arc::new(show), patience: None };
    let Some(tool) = tool(name) else { return ExitCode::FAILURE };
    let result = tool.call(&map, &call);
    if terminal {
        eprint!("\r\x1b[K");
    }
    match result {
        Ok(answer) if json => print(&format!("{}\n", serde_json::to_string_pretty(&answer).unwrap_or_default())),
        Ok(answer) => {
            let mut text = String::new();
            plain(&answer, 0, &mut text);
            print(&commands(&text));
        }
        Err(refused) => {
            eprintln!("{}\n{}", refused.title, commands(&refused.body));
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask(line: &str) -> Result<Asked, String> {
        asked(&line.split(' ').filter(|word| !word.is_empty()).map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn words_become_a_request() {
        let Ok(Asked::Run { tool, given, json }) = ask("build-files --release=sequoia --drive a --tries x,y --logs no --json") else { panic!() };
        assert_eq!((tool, json, Value::Object(given)), ("build_files", true, json!({ "release": "sequoia", "drive": "a", "tries": ["x", "y"], "logs": false })));
        let Ok(Asked::Run { given, .. }) = ask(r#"change_files --changes {"do":"fix","id":"scan"}"#) else { panic!() };
        assert_eq!(Value::Object(given), json!({ "changes": [{ "do": "fix", "id": "scan" }] }));
        for (line, why) in [("erase", "no command"), ("list-files x", "not clear"), ("list-files --x 1", "has no"), ("look-at-files --files", "needs a value"), ("read-start-logs --lines many", "whole number"), ("change-files --changes [", "needs JSON")] {
            assert!(ask(line).unwrap_err().contains(why), "{line}");
        }
    }

    #[test]
    fn everything_has_help() {
        let Ok(Asked::Help(all)) = ask("") else { panic!() };
        for tool in crate::tools::all() {
            assert!(all.contains(&shown(tool.name)));
            let Ok(Asked::Help(one)) = ask(&format!("{} --help", shown(tool.name))) else { panic!() };
            assert!(tool.fields().iter().all(|field| one.contains(&format!("--{} <", shown(field.name)))));
        }
    }

    #[test]
    fn an_answer_can_be_read() {
        let mut text = String::new();
        plain(&json!({ "a_b": true, "list": [{ "x": 1, "y": "two\nlines" }, "word"], "n": { "z": "q" } }), 0, &mut text);
        assert_eq!(text, "a b: yes\nlist:\n  - x: 1\n    y: two\n      lines\n  - word\nn:\n  z: q\n");
    }
}

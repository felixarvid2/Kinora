//! `docs/RASPBERRY_PI.md` lists every command and option the server has:
//! what `kinora-server --help` prints and the guide's reference must match.

use std::collections::BTreeSet;

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
}

fn options(text: &str) -> BTreeSet<String> {
    words(text)
        .filter(|w| w.starts_with("--") && w.len() > 2)
        .map(String::from)
        .collect()
}

/// The commands in the usage lines, `kinora-server COMMAND …`.
fn commands_in_help(help: &str) -> BTreeSet<String> {
    let usage = help.split("\n\n").next().unwrap();
    usage
        .lines()
        .filter_map(|l| l.trim().strip_prefix("kinora-server "))
        .filter_map(|l| words(l).find(|w| !w.is_empty()))
        .map(String::from)
        .collect()
}

/// The first column of the reference's tables: `` | `command …` | ``.
fn reference(doc: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let section = doc
        .split("\n## Every command and option\n")
        .nth(1)
        .expect("the guide has the section")
        .split("\n## ")
        .next()
        .unwrap();
    let mut commands = BTreeSet::new();
    let mut found = BTreeSet::new();
    for row in section.lines().filter_map(|l| l.strip_prefix("| `")) {
        let first = row.split('`').next().unwrap();
        found.extend(options(row));
        if !first.starts_with("--") {
            commands.extend(words(first).next().map(String::from));
        }
    }
    (commands, found)
}

#[test]
fn the_guide_has_every_command_and_option() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kinora-server"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n");
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/RASPBERRY_PI.md"
    ))
    .unwrap()
    .replace("\r\n", "\n");
    let commands = commands_in_help(&help);
    assert!(
        commands.contains("serve") && commands.len() >= 10,
        "{commands:?}"
    );
    let (documented, documented_options) = reference(&doc);
    assert_eq!(
        documented, commands,
        "commands: guide (left), --help (right)"
    );
    assert_eq!(
        documented_options,
        options(&help),
        "options: guide (left), --help (right)"
    );
}

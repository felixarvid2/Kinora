//! An item action plugin for the host's and the app's tests. Offers a link,
//! a message and actions that misbehave; a title of `many` gets 20 actions,
//! and shows get none.

wit_bindgen::generate!({
    path: "../../wit",
    world: "item-actions",
});

use exports::kinora::plugin::actions::{Action, Guest, Item, Outcome};

struct Plugin;

fn action(id: &str, label: &str) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
    }
}

fn imdb(item: &Item) -> Option<&str> {
    item.external_ids
        .iter()
        .find(|(source, _)| source == "imdb")
        .map(|(_, id)| id.as_str())
}

impl Guest for Plugin {
    fn actions(item: Item) -> Vec<Action> {
        if item.kind == "show" {
            return Vec::new();
        }
        if item.title == "many" {
            return (0..20).map(|n| action(&format!("n{n}"), &format!("Action {n}"))).collect();
        }
        vec![
            action("wiki", "Open on Example Wiki"),
            action("info", "Say what this is"),
            action("bad-link", "Bad link"),
            action("user-link", "Link with a user name"),
            action("fail", "Fail"),
            action("", "No id"),
            action("blank", "  "),
        ]
    }

    fn run(id: String, item: Item) -> Result<Outcome, String> {
        match id.as_str() {
            "wiki" => {
                let title: String = item
                    .title
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                Ok(Outcome::OpenUrl(format!(
                    "https://wiki.example.org/{title}?imdb={}",
                    imdb(&item).unwrap_or("none")
                )))
            }
            "info" => Ok(Outcome::Message(format!(
                "{} is a {} from {}\u{7}",
                item.title,
                item.kind,
                item.year.map(|y| y.to_string()).unwrap_or_else(|| "?".into())
            ))),
            "bad-link" => Ok(Outcome::OpenUrl("javascript:alert(1)".into())),
            "user-link" => Ok(Outcome::OpenUrl("https://wiki.example.org@evil.example/".into())),
            "fail" => Err("this action always fails".into()),
            other => Err(format!("unknown action {other}")),
        }
    }
}

export!(Plugin);

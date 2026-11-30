//! Keyboard shortcuts: every action, its default key, and the keys people
//! changed in Settings (stored in config.toml under `[keys]`).

use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Next,
    Previous,
    Search,
    Compose,
    Reply,
    ReplyAll,
    Forward,
    Unread,
    Flag,
    Archive,
    Delete,
    Move,
    Junk,
    Undo,
    CheckMail,
    Settings,
    Tour,
    NextAccount,
}

pub const ALL: &[Action] = &[
    Action::Next,
    Action::Previous,
    Action::Search,
    Action::Compose,
    Action::Reply,
    Action::ReplyAll,
    Action::Forward,
    Action::Unread,
    Action::Flag,
    Action::Archive,
    Action::Delete,
    Action::Move,
    Action::Junk,
    Action::Undo,
    Action::CheckMail,
    Action::Settings,
    Action::Tour,
    Action::NextAccount,
];

/// Keys that keep their usual meaning and can't be given to an action.
pub const RESERVED: &[&str] = &["Enter", "Escape", "Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Shift", "Control", "Alt", "Meta"];

impl Action {
    /// The name in config.toml.
    pub fn id(self) -> &'static str {
        match self {
            Action::Next => "next",
            Action::Previous => "previous",
            Action::Search => "search",
            Action::Compose => "compose",
            Action::Reply => "reply",
            Action::ReplyAll => "reply_all",
            Action::Forward => "forward",
            Action::Unread => "unread",
            Action::Flag => "flag",
            Action::Archive => "archive",
            Action::Delete => "delete",
            Action::Move => "move",
            Action::Junk => "junk",
            Action::Undo => "undo",
            Action::CheckMail => "check_mail",
            Action::Settings => "settings",
            Action::Tour => "tour",
            Action::NextAccount => "next_account",
        }
    }

    /// What it does, in the interface's language.
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            Action::Next => "Next message",
            Action::Previous => "Previous message",
            Action::Search => "Search",
            Action::Compose => "New message, or carry on with a draft",
            Action::Reply => "Reply",
            Action::ReplyAll => "Reply to all",
            Action::Forward => "Forward",
            Action::Unread => "Mark as unread or read",
            Action::Flag => "Flag or remove the flag",
            Action::Archive => "Archive",
            Action::Delete => "Move to Trash",
            Action::Move => "Move to a folder",
            Action::Junk => "Junk, or not junk",
            Action::Undo => "Undo the last move",
            Action::CheckMail => "Check for mail now",
            Action::Settings => "Open Settings",
            Action::Tour => "Show the tour",
            Action::NextAccount => "Next account (Ctrl+1 … Ctrl+9 go straight to one)",
        })
    }

    pub fn default_key(self) -> &'static str {
        match self {
            Action::Next => "j",
            Action::Previous => "k",
            Action::Search => "/",
            Action::Compose => "c",
            Action::Reply => "r",
            Action::ReplyAll => "a",
            Action::Forward => "f",
            Action::Unread => "u",
            Action::Flag => "s",
            Action::Archive => "e",
            Action::Delete => "#",
            Action::Move => "v",
            Action::Junk => "!",
            Action::Undo => "z",
            Action::CheckMail => "R",
            Action::Settings => ",",
            Action::Tour => "?",
            Action::NextAccount => "`",
        }
    }
}

/// Every action with its key: the saved one where there is one, else the default.
pub fn keymap(saved: &BTreeMap<String, String>) -> Vec<(Action, String)> {
    ALL.iter()
        .map(|a| (*a, saved.get(a.id()).filter(|k| !k.is_empty()).cloned().unwrap_or_else(|| a.default_key().to_string())))
        .collect()
}

pub fn key_of(map: &[(Action, String)], action: Action) -> String {
    map.iter().find(|(a, _)| *a == action).map(|(_, k)| k.clone()).unwrap_or_default()
}

/// The action a key press means. Arrows and Delete always work too.
pub fn action_for(map: &[(Action, String)], key: &str) -> Option<Action> {
    match key {
        "ArrowDown" => Some(Action::Next),
        "ArrowUp" => Some(Action::Previous),
        "Delete" => Some(Action::Delete),
        _ => map.iter().find(|(_, k)| k == key).map(|(a, _)| *a),
    }
}

/// Actions sharing a key with an earlier one (only the earlier one would run).
pub fn clashes(map: &[(Action, String)]) -> Vec<Action> {
    map.iter()
        .enumerate()
        .filter(|(i, (_, k))| map[..*i].iter().any(|(_, other)| other == k))
        .map(|(_, (a, _))| *a)
        .collect()
}

/// How a key is written on a key cap.
pub fn show(key: &str) -> String {
    match key {
        " " => crate::i18n::t("Space").into(),
        k if k.chars().count() == 1 => k.to_string(),
        k => k.to_string(),
    }
}

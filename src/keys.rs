//! Parse key combos like `"cmd+shift+t"` or `"return"`.

use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Cmd,
    Shift,
    Option,
    Control,
    Fn,
}

impl Modifier {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "cmd" | "command" | "super" | "meta" => Self::Cmd,
            "shift" => Self::Shift,
            "opt" | "option" | "alt" => Self::Option,
            "ctrl" | "control" => Self::Control,
            "fn" => Self::Fn,
            _ => return None,
        })
    }
}

/// A non-modifier key. Named keys use the canonical names below; any other single
/// character is a `Char` (letters are lower-cased).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Named(&'static str),
    Char(char),
}

const NAMED: &[(&str, &str)] = &[
    ("return", "return"),
    ("enter", "return"),
    ("tab", "tab"),
    ("space", "space"),
    ("delete", "delete"),
    ("backspace", "delete"),
    ("forwarddelete", "forwarddelete"),
    ("del", "forwarddelete"),
    ("escape", "escape"),
    ("esc", "escape"),
    ("left", "left"),
    ("right", "right"),
    ("up", "up"),
    ("down", "down"),
    ("home", "home"),
    ("end", "end"),
    ("pageup", "pageup"),
    ("pagedown", "pagedown"),
    ("f1", "f1"),
    ("f2", "f2"),
    ("f3", "f3"),
    ("f4", "f4"),
    ("f5", "f5"),
    ("f6", "f6"),
    ("f7", "f7"),
    ("f8", "f8"),
    ("f9", "f9"),
    ("f10", "f10"),
    ("f11", "f11"),
    ("f12", "f12"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCombo {
    pub modifiers: Vec<Modifier>,
    pub key: Key,
}

impl KeyCombo {
    pub fn parse(input: &str) -> Result<Self> {
        let lower = input.trim().to_lowercase();
        if lower.is_empty() {
            bail!("empty key combo");
        }
        // "cmd++" means cmd and the plus key.
        let (mods_part, key_part) = match lower.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None if lower == "+" => ("", "+"),
            None => match lower.rsplit_once('+') {
                Some((m, k)) => (m, k),
                None => ("", lower.as_str()),
            },
        };
        let mut modifiers = Vec::new();
        for m in mods_part.split('+').filter(|s| !s.is_empty()) {
            match Modifier::parse(m) {
                Some(m) if !modifiers.contains(&m) => modifiers.push(m),
                Some(_) => {}
                None => bail!("unknown modifier '{m}' in '{input}'"),
            }
        }
        let key = if let Some((_, canon)) = NAMED.iter().find(|(n, _)| *n == key_part) {
            Key::Named(canon)
        } else {
            let mut chars = key_part.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => bail!("unknown key '{key_part}' in '{input}'"),
            }
        };
        Ok(Self { modifiers, key })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combos() {
        let c = KeyCombo::parse("Cmd+Shift+T").unwrap();
        assert_eq!(c.modifiers, vec![Modifier::Cmd, Modifier::Shift]);
        assert_eq!(c.key, Key::Char('t'));
        assert_eq!(KeyCombo::parse("enter").unwrap().key, Key::Named("return"));
        assert_eq!(KeyCombo::parse("cmd++").unwrap().key, Key::Char('+'));
        assert_eq!(KeyCombo::parse("+").unwrap().key, Key::Char('+'));
        assert!(KeyCombo::parse("hyper+x").is_err());
        assert!(KeyCombo::parse("cmd+nope").is_err());
    }
}

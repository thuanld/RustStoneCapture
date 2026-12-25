//! Hotkey text such as "Ctrl+Shift+PrtSc" and its Win32 modifiers and virtual key.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32,
    pub vk: u32,
}

pub const ALT: u32 = 1;
pub const CTRL: u32 = 2;
pub const SHIFT: u32 = 4;
pub const WIN: u32 = 8;

const NAMED: [(&str, u32); 8] = [
    ("PrtSc", 0x2C),
    ("Pause", 0x13),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
];

impl Hotkey {
    /// `None` for empty or unreadable text, which means "no hotkey".
    pub fn parse(text: &str) -> Option<Self> {
        let (mut mods, mut vk) = (0, None);
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => mods |= CTRL,
                "alt" => mods |= ALT,
                "shift" => mods |= SHIFT,
                "win" => mods |= WIN,
                key => {
                    if vk.is_some() {
                        return None;
                    }
                    vk = Some(key_code(key)?);
                }
            }
        }
        let vk = vk?;
        // A bare letter or digit would swallow normal typing in every app.
        if (0x30..=0x5A).contains(&vk) && mods & (CTRL | ALT | WIN) == 0 {
            return None;
        }
        Some(Self { mods, vk })
    }
}

fn key_code(key: &str) -> Option<u32> {
    if let Some((_, vk)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(key)) {
        return Some(*vk);
    }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    match key.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(u32::from(c.to_ascii_uppercase())),
        _ => None,
    }
}

impl std::fmt::Display for Hotkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (bit, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+"), (WIN, "Win+")] {
            if self.mods & bit != 0 {
                f.write_str(name)?;
            }
        }
        if let Some((name, _)) = NAMED.iter().find(|(_, vk)| *vk == self.vk) {
            return f.write_str(name);
        }
        match self.vk {
            0x70..=0x87 => write!(f, "F{}", self.vk - 0x6F),
            vk => write!(f, "{}", char::from_u32(vk).unwrap_or('?')),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for t in ["PrtSc", "Ctrl+PrtSc", "Ctrl+Alt+Shift+Win+F12", "Alt+7", "Ctrl+Q"] {
            assert_eq!(Hotkey::parse(t).unwrap().to_string(), t);
        }
        assert_eq!(Hotkey::parse(" shift + prtsc "), Some(Hotkey { mods: SHIFT, vk: 0x2C }));
    }

    #[test]
    fn rejects_nonsense_and_plain_letters() {
        for t in ["", "Ctrl", "Ctrl+", "A", "Shift+A", "Ctrl+A+B", "F25", "Ctrl+Foo"] {
            assert_eq!(Hotkey::parse(t), None, "{t}");
        }
    }
}

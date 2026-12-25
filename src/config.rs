//! Settings kept in one small INI file, and file naming.

use crate::geom::Rect;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Clipboard,
    File,
    Both,
    Ask,
    /// Save, then open the file in `Settings::open_with`.
    App,
    /// Copy, then open the quick editor.
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpg,
    Bmp,
    Gif,
    Tif,
}

impl Output {
    pub const ALL: [(Self, &'static str); 6] =
        [(Self::Edit, "edit"), (Self::Clipboard, "clipboard"), (Self::File, "file"), (Self::Both, "both"), (Self::Ask, "ask"), (Self::App, "app")];
}

impl Format {
    pub const ALL: [(Self, &'static str); 5] =
        [(Self::Png, "png"), (Self::Jpg, "jpg"), (Self::Bmp, "bmp"), (Self::Gif, "gif"), (Self::Tif, "tif")];

    pub fn ext(self) -> &'static str {
        name_of(&Self::ALL, self)
    }

    pub fn from_ext(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "jpeg" => Some(Self::Jpg),
            "tiff" => Some(Self::Tif),
            s => value_of(&Self::ALL, s),
        }
    }
}

fn name_of<T: PartialEq + Copy>(all: &[(T, &'static str)], v: T) -> &'static str {
    all.iter().find(|(x, _)| *x == v).map_or("", |(_, n)| n)
}

fn value_of<T: Copy>(all: &[(T, &'static str)], s: &str) -> Option<T> {
    all.iter().find(|(_, n)| n.eq_ignore_ascii_case(s)).map(|(x, _)| *x)
}

/// Hotkey slots, in the order of `Settings::hotkeys`.
pub const HOTKEY_KEYS: [&str; 8] = [
    "hotkey_fullscreen",
    "hotkey_window",
    "hotkey_object",
    "hotkey_region",
    "hotkey_freehand",
    "hotkey_fixed",
    "hotkey_repeat",
    "hotkey_scroll",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub save_dir: PathBuf,
    pub name: String,
    pub format: Format,
    pub jpeg_quality: u32,
    pub output: Output,
    pub cursor: bool,
    pub all_monitors: bool,
    pub delay_s: u32,
    pub interval_s: u32,
    /// Size used by the fixed-size capture, and the sizes offered in the menu.
    pub fixed: (i32, i32),
    pub fixed_sizes: Vec<(i32, i32)>,
    /// Program for `Output::App`; empty lets Windows ask which one.
    pub open_with: String,
    /// Fold the panel away while it sits at the top edge of the screen.
    pub auto_hide: bool,
    pub hotkeys: [String; 8],
    pub panel: Option<(i32, i32)>,
    pub last: Option<Rect>,
    /// "vi", "en", or empty to follow Windows.
    pub language: String,
    /// Dark or light editor; none follows Windows.
    pub dark: Option<bool>,
}

impl Settings {
    pub fn new(save_dir: PathBuf) -> Self {
        Self {
            save_dir,
            name: "{YYYY}-{MM}-{DD}_{hh}{mm}{ss}".into(),
            format: Format::Png,
            jpeg_quality: 90,
            output: Output::Edit,
            cursor: false,
            all_monitors: false,
            delay_s: 0,
            interval_s: 10,
            fixed: (800, 600),
            fixed_sizes: vec![(640, 480), (800, 600), (1280, 720), (1920, 1080)],
            open_with: String::new(),
            auto_hide: true,
            hotkeys: ["PrtSc", "Alt+PrtSc", "Shift+PrtSc", "Ctrl+PrtSc", "Ctrl+Shift+PrtSc", "", "", "Ctrl+Alt+PrtSc"].map(String::from),
            panel: None,
            last: None,
            language: String::new(),
            dark: None,
        }
    }

    /// Reads known keys; anything missing or invalid keeps its default.
    pub fn parse(text: &str, save_dir: PathBuf) -> Self {
        Self::parse_checked(text, save_dir).0
    }

    /// Also returns the lines whose value could not be used.
    pub fn parse_checked(text: &str, save_dir: PathBuf) -> (Self, Vec<String>) {
        let mut s = Self::new(save_dir);
        let mut refused = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let num = |lo: u32, hi: u32| v.parse::<u32>().ok().filter(|n| (lo..=hi).contains(n));
            let ok = match k {
                "save_dir" => {
                    let p = PathBuf::from(expand(v.trim_matches('"'), |n| std::env::var(n).ok()));
                    set(&mut s.save_dir, p.is_absolute().then_some(p))
                }
                "name" => set(&mut s.name, (!v.is_empty()).then(|| v.into())),
                "format" => set(&mut s.format, Format::from_ext(v)),
                "jpeg_quality" => set(&mut s.jpeg_quality, num(1, 100)),
                "output" => set(&mut s.output, value_of(&Output::ALL, v)),
                "cursor" => set(&mut s.cursor, flag(v)),
                "all_monitors" => set(&mut s.all_monitors, flag(v)),
                "auto_hide" => set(&mut s.auto_hide, flag(v)),
                "delay_s" => set(&mut s.delay_s, num(0, 60)),
                "interval_s" => set(&mut s.interval_s, num(1, 3600)),
                "fixed" => set(&mut s.fixed, size(v)),
                "fixed_sizes" => set(&mut s.fixed_sizes, v.split(';').filter(|p| !p.trim().is_empty()).map(size).collect()),
                "open_with" => set(&mut s.open_with, Some(v.trim_matches('"').into())),
                "panel" => match ints(v)[..] {
                    [x, y] => set(&mut s.panel, Some(Some((x, y)))),
                    _ => false,
                },
                "last" => match ints(v)[..] {
                    // Bounded, so later arithmetic on it cannot overflow.
                    [x, y, w, h] if w > 0 && h > 0 && [x, y, w, h].iter().all(|n| n.unsigned_abs() < 1 << 20) => set(&mut s.last, Some(Some(Rect::new(x, y, w, h)))),
                    _ => false,
                },
                "language" => set(&mut s.language, Some(v.into())),
                "theme" => match v {
                    "auto" => set(&mut s.dark, Some(None)),
                    "light" | "dark" => set(&mut s.dark, Some(Some(v == "dark"))),
                    _ => false,
                },
                _ => {
                    if let Some(i) = HOTKEY_KEYS.iter().position(|n| *n == k) {
                        s.hotkeys[i] = v.into();
                    }
                    true
                }
            };
            if !ok {
                refused.push(line.trim().to_string());
            }
        }
        (s, refused)
    }

    pub fn to_ini(&self) -> String {
        let flag = |b: bool| if b { "1" } else { "0" };
        let pair = |p: &(i32, i32)| format!("{},{}", p.0, p.1);
        let mut o = format!(
            "save_dir={}\r\nname={}\r\nformat={}\r\njpeg_quality={}\r\noutput={}\r\ncursor={}\r\nall_monitors={}\r\ndelay_s={}\r\ninterval_s={}\r\nfixed={}\r\nfixed_sizes={}\r\nopen_with={}\r\nauto_hide={}\r\nlanguage={}\r\ntheme={}\r\n",
            self.save_dir.display(),
            self.name,
            self.format.ext(),
            self.jpeg_quality,
            name_of(&Output::ALL, self.output),
            flag(self.cursor),
            flag(self.all_monitors),
            self.delay_s,
            self.interval_s,
            pair(&self.fixed),
            self.fixed_sizes.iter().map(pair).collect::<Vec<_>>().join("; "),
            self.open_with,
            flag(self.auto_hide),
            self.language,
            self.dark.map_or("auto", |d| if d { "dark" } else { "light" })
        );
        for (k, v) in HOTKEY_KEYS.iter().zip(&self.hotkeys) {
            o += &format!("{k}={v}\r\n");
        }
        if let Some((x, y)) = self.panel {
            o += &format!("panel={x},{y}\r\n");
        }
        if let Some(r) = self.last {
            o += &format!("last={},{},{},{}\r\n", r.x, r.y, r.w, r.h);
        }
        o
    }
}

fn set<T>(to: &mut T, v: Option<T>) -> bool {
    let ok = v.is_some();
    if let Some(v) = v {
        *to = v;
    }
    ok
}

fn flag(v: &str) -> Option<bool> {
    match v {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

fn size(v: &str) -> Option<(i32, i32)> {
    match ints(v)[..] {
        [w, h] if (1..=20000).contains(&w) && (1..=20000).contains(&h) => Some((w, h)),
        _ => None,
    }
}

/// Replaces %NAME% with environment variables; unknown names stay as they are.
fn expand(v: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some((before, after)) = rest.split_once('%') {
        out += before;
        match after.split_once('%').and_then(|(name, tail)| Some((var(name)?, tail))) {
            Some((value, tail)) => {
                out += &value;
                rest = tail;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

fn ints(v: &str) -> Vec<i32> {
    v.split(',').map_while(|p| p.trim().parse().ok()).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// Fills the name template and drops characters Windows does not allow in file names.
pub fn render_name(template: &str, t: &Stamp) -> String {
    let mut s = template.replace("{YYYY}", &format!("{:04}", t.year));
    for (k, v) in [("{MM}", t.month), ("{DD}", t.day), ("{hh}", t.hour), ("{mm}", t.minute), ("{ss}", t.second)] {
        s = s.replace(k, &format!("{v:02}"));
    }
    s.retain(|c| !c.is_control() && !"<>:\"/\\|?*".contains(c));
    let s = s.trim_matches(|c| c == ' ' || c == '.');
    if s.is_empty() { "capture".into() } else { s.into() }
}

/// First free path among "name.ext", "name (2).ext", ...
pub fn unique_path(dir: &Path, name: &str, ext: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(format!("{name}.{ext}"));
    if !exists(&first) {
        return first;
    }
    (2u32..).map(|n| dir.join(format!("{name} ({n}).{ext}"))).find(|p| !exists(p)).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_round_trip() {
        let mut s = Settings::new("C:\\Ảnh chụp".into());
        s.output = Output::Both;
        s.format = Format::Jpg;
        s.fixed = (1280, 720);
        s.last = Some(Rect::new(-1920, -5, 300, 200));
        s.panel = Some((-40, 0));
        s.hotkeys[5] = "Ctrl+F9".into();
        s.fixed_sizes = vec![(10, 20), (30, 40)];
        s.open_with = "C:\\Program Files\\a.exe".into();
        s.auto_hide = false;
        assert_eq!(Settings::parse(&s.to_ini(), "D:\\x".into()), s);
    }

    #[test]
    fn bad_values_keep_defaults() {
        let d = Settings::new("C:\\p".into());
        let text = "\u{feff}junk\nsave_dir=relative\nformat=exe\njpeg_quality=900\ndelay_s=-3\nfixed=0,5\nlast=1,2,0,4\noutput=\nname=\n";
        let (s, refused) = Settings::parse_checked(text, "C:\\p".into());
        assert_eq!(s, d);
        assert_eq!(refused.len(), 8, "{refused:?}");
    }

    #[test]
    fn folders_may_be_quoted_or_use_variables() {
        std::env::set_var("RS_TEST_DIR", "C:\\Users\\A b");
        let dir = |v: &str| Settings::parse(&format!("save_dir={v}"), "C:\\p".into()).save_dir;
        assert_eq!(dir("\"D:\\Shots\""), Path::new("D:\\Shots"));
        assert_eq!(dir("%RS_TEST_DIR%\\Shots"), Path::new("C:\\Users\\A b\\Shots"));
        assert_eq!(dir("D:\\100% real"), Path::new("D:\\100% real"));
        assert_eq!(dir("D:\\%NOPE_X%\\a"), Path::new("D:\\%NOPE_X%\\a"));
    }

    #[test]
    fn long_extensions_are_known() {
        assert_eq!(Format::from_ext("JPEG"), Some(Format::Jpg));
        assert_eq!(Format::from_ext("tiff"), Some(Format::Tif));
        assert_eq!(Format::from_ext("webp"), None);
    }

    #[test]
    fn names_are_legal_and_unique() {
        let t = Stamp { year: 2026, month: 12, day: 25, hour: 9, minute: 5, second: 7 };
        assert_eq!(render_name("{YYYY}-{MM}-{DD}_{hh}{mm}{ss}", &t), "2026-12-25_090507");
        assert_eq!(render_name("a/b:c*?. ", &t), "abc");
        assert_eq!(render_name("???", &t), "capture");
        let dir = Path::new("C:\\d");
        let p = unique_path(dir, "a", "png", |p| p.ends_with("a.png") || p.ends_with("a (2).png"));
        assert_eq!(p, dir.join("a (3).png"));
    }
}

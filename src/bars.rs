//! The bars around the picture: which buttons there are, where they go and how they look.

use crate::capture::Image;
use crate::doc::{font_name, Align, End, Kind, Shape, Style};
use crate::geom::Rect;
use crate::look::{icon, plate, text_width, theme, ON_ACCENT};
use crate::shapes::{self, measure, text_font, Plus, View};
use crate::win::*;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// 6 across, 4 down.
pub const PALETTE: [u32; 24] = [
    0x171C22, 0x4A5058, 0x8F96A0, 0xCBD5E1, 0xF1F5F9, 0xFFFFFF, 0x9F1239, 0xE11D48, 0xFB7185, 0x5B21B6, 0x7C3AED, 0xA78BFA, 0x4D7C0F,
    0x84CC16, 0xD9F99D, 0x0D9488, 0x0284C7, 0x38BDF8, 0xEA580C, 0xF97316, 0xFACC15, 0xEC4899, 0x06B6D4, 0x6366F1,
];
const CORAL: u32 = 0xE11D48;
const INK: u32 = 0x171C22;
const WHITE: u32 = 0xFFFFFF;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Draw(Kind),
    Crop,
    /// Picks a part of the picture itself, to move, copy or clear.
    Area,
    /// Text that starts with a plate behind it.
    Plate,
    /// Corners that start as a closed shape.
    Polygon,
}

pub const TOOLS: [(Tool, VIRTUAL_KEY); 23] = [
    (Tool::Select, VK_V),
    (Tool::Area, VK_D),
    (Tool::Crop, VK_C),
    (Tool::Draw(Kind::Text), VK_T),
    (Tool::Plate, VK_X),
    (Tool::Draw(Kind::Callout), VK_K),
    (Tool::Draw(Kind::Step), VK_N),
    (Tool::Draw(Kind::Arrow), VK_A),
    (Tool::Draw(Kind::Line), VK_L),
    (Tool::Draw(Kind::Fancy), VK_W),
    (Tool::Draw(Kind::Poly), VK_Y),
    (Tool::Draw(Kind::Pen), VK_P),
    (Tool::Draw(Kind::Bracket), VK_J),
    (Tool::Draw(Kind::Box), VK_R),
    (Tool::Draw(Kind::Ellipse), VK_O),
    (Tool::Polygon, VK_U),
    (Tool::Draw(Kind::Highlight), VK_H),
    (Tool::Draw(Kind::Marker), VK_M),
    (Tool::Draw(Kind::Bucket), VK_F),
    (Tool::Draw(Kind::Blur), VK_B),
    (Tool::Draw(Kind::Spotlight), VK_S),
    (Tool::Draw(Kind::Magnify), VK_G),
    (Tool::Draw(Kind::Eraser), VK_E),
];

/// Name of a group on the left bar and how many of `TOOLS` it has. The last group is made of commands.
const GROUPS: [(&str, &str, usize); 7] =
    [("CHỌN", "PICK", 3), ("CHỮ", "TEXT", 4), ("VẼ", "DRAW", 6), ("HÌNH", "SHAPE", 3), ("TÔ", "PAINT", 3), ("CHE", "HIDE", 4), ("STICKER", "STICKER", 0)];
const STICKERS: [Cmd; 3] = [Cmd::Insert, Cmd::Cursor, Cmd::Emoji];

impl Tool {
    pub fn index(self) -> usize {
        TOOLS.iter().position(|t| t.0 == self).unwrap_or(0)
    }

    /// The kind of shape it makes.
    pub fn kind(self) -> Option<Kind> {
        match self {
            Self::Draw(k) => Some(k),
            Self::Plate => Some(Kind::Text),
            Self::Polygon => Some(Kind::Poly),
            Self::Select | Self::Crop | Self::Area => None,
        }
    }

    /// The tool that makes shapes like this one.
    pub fn of(kind: Kind, s: &Style) -> Self {
        match kind {
            Kind::Text if s.fill.is_some() => Self::Plate,
            Kind::Poly if s.closed => Self::Polygon,
            k => Self::Draw(k),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Select => tr("Chọn", "Select"),
            Self::Crop => tr("Cắt ảnh", "Crop"),
            Self::Area => tr("Vùng ảnh", "Area"),
            Self::Plate => tr("Khung chữ", "Text box"),
            Self::Polygon => tr("Đa giác", "Polygon"),
            Self::Draw(k) => match k {
                Kind::Arrow => tr("Mũi tên", "Arrow"),
                Kind::Line => tr("Đường kẻ", "Line"),
                Kind::Fancy => tr("Tên đậm dần", "Fading"),
                Kind::Poly => tr("Gấp khúc", "Polyline"),
                Kind::Box => tr("Chữ nhật", "Box"),
                Kind::Ellipse => tr("Elip", "Ellipse"),
                Kind::Pen => tr("Vẽ tay", "Pen"),
                Kind::Bracket => tr("Ngoặc", "Bracket"),
                Kind::Text => tr("Chữ", "Text"),
                Kind::Callout => tr("Bong bóng", "Callout"),
                Kind::Step => tr("Số bước", "Step"),
                Kind::Highlight => tr("Tô vùng", "Highlight"),
                Kind::Marker => tr("Bút dạ", "Marker"),
                Kind::Bucket => tr("Đổ màu", "Fill"),
                Kind::Blur => tr("Che mờ", "Blur"),
                Kind::Spotlight => tr("Đèn rọi", "Spotlight"),
                Kind::Magnify => tr("Kính lúp", "Magnifier"),
                Kind::Eraser => tr("Tẩy", "Eraser"),
                Kind::Picture => tr("Ảnh", "Picture"),
            },
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Select => icon::SELECT,
            Self::Crop => icon::CROP,
            Self::Area => icon::AREA,
            Self::Plate => icon::FRAME,
            Self::Polygon => icon::POLYGON,
            Self::Draw(k) => match k {
                Kind::Arrow => icon::ARROW,
                Kind::Line => icon::LINE,
                Kind::Fancy => icon::FANCY,
                Kind::Poly => icon::POLY,
                Kind::Box => icon::RECT,
                Kind::Ellipse => icon::ELLIPSE,
                Kind::Pen => icon::PEN,
                Kind::Bracket => icon::BRACKET,
                Kind::Text => icon::TEXT,
                Kind::Callout => icon::CALLOUT,
                Kind::Step => icon::STEP,
                Kind::Highlight => icon::HIGHLIGHT,
                Kind::Marker => icon::MARKER,
                Kind::Bucket => icon::BUCKET,
                Kind::Blur => icon::BLUR,
                Kind::Spotlight => icon::SPOTLIGHT,
                Kind::Magnify => icon::MAGNIFY,
                Kind::Eraser => icon::ERASER,
                Kind::Picture => icon::INSERT,
            },
        }
    }
}

/// One control on the property bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prop {
    Color,
    Fill,
    /// How much a fill covers.
    Cover,
    Width,
    Dash,
    Start,
    End,
    Round,
    Smooth,
    Closed,
    Font,
    Size,
    Bold,
    Italic,
    Underline,
    Align,
    Spacing,
    Halo,
    Letters,
    Amount,
    Oval,
    Opacity,
    Shadow,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Tool(Tool),
    /// A ready-made style.
    Preset(usize),
    Prop(Prop),
    /// Lists of what did not fit on the two bars.
    MoreTop,
    MoreProps,
    /// Proportions of the crop; zeros mean any.
    Ratio(i32, i32),
    RatioMenu,
    CropSize,
    CropKeep,
    CropDrop,
    ZoomOut,
    ZoomFit,
    ZoomIn,
    Undo,
    Redo,
    Delete,
    Insert,
    Cursor,
    Emoji,
    /// Menu of changes to the picture itself.
    Adjust,
    Copy,
    Save,
    SaveAs,
    Print,
    Done,
    // The strip of menus and tabs.
    Menu(usize),
    Tab(usize),
    CloseTab(usize),
    NewTab,
    TabList,
    // Below: keys and context menu only.
    OpenFile,
    FromClipboard,
    NextTab,
    LastTab,
    CloseThis,
    CloseOthers,
    ZoomFull,
    /// Light, dark, or as Windows has it.
    Theme(Option<bool>),
    Settings,
    Keys,
    License,
    About,
    Quit,
    Duplicate,
    Front,
    Back,
    EditText,
    SelectAll,
    Paste,
    Align(Align),
    Swap,
    Straighten,
    Cut,
    /// Needs a selected area.
    CropToArea,
    FillArea,
    /// Takes out the rows or columns of the selected area.
    Strip(bool),
    Picture(Work),
}

/// Entries of the picture menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Work {
    Resize,
    Right,
    Left,
    Around,
    Angle,
    FlipX,
    FlipY,
    Border,
    Shadow,
    Torn,
    Fade,
    Caption,
    Tone,
    Grow,
    Strip,
}

/// The menus on the strip of tabs.
pub const MENUS: [(&str, &str); 5] = [("Tệp", "File"), ("Sửa", "Edit"), ("Ảnh", "Picture"), ("Xem", "View"), ("Trợ giúp", "Help")];

/// The picture menu, with lines between its groups.
pub const WORKS: [&[Work]; 3] = [
    &[Work::Resize, Work::Right, Work::Left, Work::Around, Work::Angle, Work::FlipX, Work::FlipY],
    &[Work::Border, Work::Shadow, Work::Torn, Work::Fade],
    &[Work::Caption, Work::Tone, Work::Grow, Work::Strip],
];

/// What the property bar offers for a kind, the most used first: a narrow window hides the last ones.
pub fn props(kind: Kind) -> &'static [Prop] {
    use Prop::*;
    match kind {
        Kind::Arrow | Kind::Line => &[Color, Width, Dash, Start, End, Opacity, Shadow, Halo],
        Kind::Fancy => &[Color, Width, Opacity, Shadow],
        Kind::Poly => &[Color, Width, Dash, Fill, Cover, Smooth, Closed, Opacity, Shadow, Start, End],
        Kind::Bracket | Kind::Pen => &[Color, Width, Dash, Opacity, Shadow],
        Kind::Box => &[Color, Width, Dash, Fill, Cover, Round, Opacity, Shadow],
        Kind::Ellipse => &[Color, Width, Dash, Fill, Cover, Opacity, Shadow],
        Kind::Marker => &[Color, Width],
        Kind::Highlight => &[Color],
        Kind::Text | Kind::Callout => &[Font, Size, Bold, Italic, Underline, Align, Color, Fill, Halo, Shadow, Spacing, Round, Opacity],
        Kind::Step => &[Color, Size, Letters, Opacity, Shadow],
        Kind::Blur => &[Amount, Smooth],
        Kind::Spotlight => &[Amount, Oval],
        Kind::Magnify => &[Color, Width, Amount, Oval],
        Kind::Picture => &[Opacity],
        Kind::Eraser => &[Width],
        Kind::Bucket => &[Color, Amount],
    }
}

impl Prop {
    /// Words before the control and its width; no width means as wide as its label.
    fn control(self, kind: Kind) -> (&'static str, i32) {
        match self {
            Self::Color if matches!(kind, Kind::Text | Kind::Callout) => (tr("Chữ:", "Text:"), 44),
            Self::Color => (tr("Màu:", "Colour:"), 44),
            Self::Fill => (tr("Nền:", "Fill:"), 44),
            Self::Halo => (tr("Viền:", "Edge:"), 44),
            Self::Cover => (tr("Đậm nền:", "Cover:"), 62),
            Self::Width => (tr("Dày:", "Width:"), 60),
            Self::Dash => (tr("Nét:", "Line:"), 88),
            Self::Start => (tr("Đầu:", "Start:"), 52),
            Self::End => (tr("Cuối:", "End:"), 52),
            Self::Opacity => (tr("Mờ:", "Opacity:"), 62),
            Self::Round => (tr("Bo góc:", "Round:"), 60),
            Self::Spacing => (tr("Dòng:", "Lines:"), 62),
            Self::Amount => (tr("Mức:", "Level:"), 66),
            Self::Font => ("", 116),
            Self::Size => ("", 64),
            Self::Align => ("", 44),
            Self::Bold | Self::Italic | Self::Underline => ("", 26),
            Self::Smooth | Self::Closed | Self::Letters | Self::Oval | Self::Shadow => ("", 0),
        }
    }

    pub fn is_color(self) -> bool {
        matches!(self, Self::Color | Self::Fill | Self::Halo)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Color => tr("Màu", "Colour"),
            Self::Cover => tr("Độ đậm của nền", "Fill strength"),
            Self::Fill => tr("Nền", "Fill"),
            Self::Width => tr("Nét", "Line"),
            Self::Dash => tr("Kiểu nét", "Dashes"),
            Self::Start => tr("Đầu", "Start"),
            Self::End => tr("Cuối", "End"),
            Self::Round => tr("Bo", "Round"),
            Self::Smooth => tr("Mượt", "Smooth"),
            Self::Closed => tr("Khép kín", "Closed"),
            Self::Font => tr("Phông chữ", "Font"),
            Self::Size => tr("Cỡ", "Size"),
            Self::Bold => tr("Đậm", "Bold"),
            Self::Italic => tr("Nghiêng", "Italic"),
            Self::Underline => tr("Gạch chân", "Underline"),
            Self::Align => tr("Căn lề", "Align"),
            Self::Spacing => tr("Dòng", "Lines"),
            Self::Halo => tr("Viền", "Halo"),
            Self::Letters => "A B C",
            Self::Amount => tr("Mức", "Level"),
            Self::Oval => tr("Hình tròn", "Oval"),
            Self::Opacity => tr("Độ mờ", "Opacity"),
            Self::Shadow => tr("Bóng đổ", "Shadow"),
        }
    }

    /// Lowest, highest and step for numbers.
    pub fn range(self) -> Option<(i32, i32, i32)> {
        match self {
            Self::Width => Some((1, 60, 1)),
            Self::Round => Some((0, 60, 2)),
            Self::Size => Some((8, 200, 2)),
            Self::Spacing => Some((70, 250, 10)),
            Self::Opacity => Some((10, 100, 5)),
            Self::Cover => Some((5, 100, 5)),
            Self::Amount => Some((4, 800, 5)),
            _ => None,
        }
    }

    /// The range that makes sense for one kind.
    pub fn limits(self, kind: Option<Kind>) -> Option<(i32, i32, i32)> {
        match (self, kind) {
            (Self::Amount, Some(Kind::Blur)) => Some((4, 60, 2)),
            (Self::Amount, Some(Kind::Spotlight)) => Some((10, 95, 5)),
            (Self::Amount, Some(Kind::Magnify)) => Some((110, 800, 10)),
            (Self::Amount, Some(Kind::Bucket)) => Some((4, 200, 4)),
            _ => self.range(),
        }
    }

    pub fn is_switch(self) -> bool {
        matches!(self, Self::Smooth | Self::Closed | Self::Bold | Self::Italic | Self::Underline | Self::Letters | Self::Oval | Self::Shadow)
    }

    pub fn get(self, s: &Style) -> i32 {
        let color = |c: Option<u32>| c.map_or(-1, |c| c as i32);
        match self {
            Self::Color => s.rgb as i32,
            Self::Cover => s.cover,
            Self::Fill => color(s.fill),
            Self::Halo => color(s.halo),
            Self::Width => s.width,
            Self::Dash => s.dash.into(),
            Self::Start => ENDS.iter().position(|e| *e == s.ends.0).unwrap_or(0) as i32,
            Self::End => ENDS.iter().position(|e| *e == s.ends.1).unwrap_or(0) as i32,
            Self::Round => s.round,
            Self::Oval => (s.round > 0).into(),
            Self::Smooth => s.smooth.into(),
            Self::Closed => s.closed.into(),
            Self::Font => s.font.into(),
            Self::Size => s.text_px,
            Self::Bold => s.bold.into(),
            Self::Italic => s.italic.into(),
            Self::Underline => s.underline.into(),
            Self::Align => s.align.into(),
            Self::Spacing => s.spacing,
            Self::Letters => s.letters.into(),
            Self::Amount => s.amount,
            Self::Opacity => s.opacity,
            Self::Shadow => s.shadow.into(),
        }
    }

    pub fn set(self, s: &mut Style, v: i32) {
        let v = self.range().map_or(v, |(a, b, _)| v.clamp(a, b));
        let color = u32::try_from(v).ok().filter(|c| *c <= 0xFF_FFFF);
        let end = ENDS[(v.max(0) as usize).min(ENDS.len() - 1)];
        match self {
            Self::Color => s.rgb = color.unwrap_or(s.rgb),
            Self::Cover => s.cover = v,
            Self::Fill => s.fill = color,
            Self::Halo => s.halo = color,
            Self::Width => s.width = v,
            Self::Dash => s.dash = v.clamp(0, 3) as u8,
            Self::Start => s.ends.0 = end,
            Self::End => s.ends.1 = end,
            Self::Round | Self::Oval => s.round = v,
            Self::Smooth => s.smooth = v > 0,
            Self::Closed => s.closed = v > 0,
            Self::Font => s.font = v.max(0) as u16,
            Self::Size => s.text_px = v,
            Self::Bold => s.bold = v > 0,
            Self::Italic => s.italic = v > 0,
            Self::Underline => s.underline = v > 0,
            Self::Align => s.align = v.clamp(0, 2) as u8,
            Self::Spacing => s.spacing = v,
            Self::Letters => s.letters = v > 0,
            Self::Amount => s.amount = v,
            Self::Opacity => s.opacity = v,
            Self::Shadow => s.shadow = v > 0,
        }
    }

    /// Entries of the drop-down list.
    pub fn choices(self, kind: Kind) -> Vec<(String, i32)> {
        let named = |v: &[&str]| v.iter().enumerate().map(|(i, s)| (s.to_string(), i as i32)).collect();
        let numbers = |v: &[i32], unit: &str| v.iter().map(|n| (format!("{n}{unit}"), *n)).collect();
        match self {
            Self::Dash => named(&DASHES.map(|(vi, en)| tr(vi, en))),
            Self::Start | Self::End => named(&[tr("Không", "None"), tr("Mũi tên", "Arrow"), tr("Mũi tên hở", "Open arrow"), tr("Chấm tròn", "Dot"), tr("Gạch ngang", "Bar")]),
            Self::Align => named(&[tr("Trái", "Left"), tr("Giữa", "Centre"), tr("Phải", "Right")]),
            Self::Width => numbers(&[1, 2, 3, 4, 5, 7, 9, 12, 16, 24, 32], " px"),
            Self::Round => numbers(&[0, 4, 8, 12, 16, 24, 40], " px"),
            Self::Size => numbers(&[12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 60, 72, 96], " px"),
            Self::Spacing => numbers(&[80, 100, 120, 150, 200], "%"),
            Self::Opacity => numbers(&[100, 80, 60, 40, 20], "%"),
            Self::Cover => numbers(&[100, 75, 50, 25, 15], "%"),
            Self::Amount if kind == Kind::Blur => numbers(&[8, 14, 20, 30, 45], " px"),
            Self::Amount if kind == Kind::Spotlight => numbers(&[30, 45, 60, 75, 90], "%"),
            Self::Amount if kind == Kind::Bucket => numbers(&[4, 16, 32, 64, 120], ""),
            Self::Amount => numbers(&[150, 200, 300, 400, 600], "%"),
            _ => Vec::new(),
        }
    }

    fn value(self, s: &Style, kind: Option<Kind>) -> String {
        match self {
            Self::Font => font_name(s.font),
            Self::Width | Self::Round | Self::Size => format!("{} px", self.get(s)),
            Self::Amount if kind == Some(Kind::Blur) => format!("{} px", s.amount),
            Self::Amount if kind == Some(Kind::Bucket) => s.amount.to_string(),
            Self::Spacing | Self::Opacity | Self::Cover | Self::Amount => format!("{}%", self.get(s)),
            Self::Dash => {
                let (vi, en) = DASHES[s.dash.min(3) as usize];
                tr(vi, en).into()
            }
            Self::Bold => "B".into(),
            Self::Italic => "I".into(),
            Self::Underline => "U".into(),
            Self::Color | Self::Fill | Self::Halo | Self::Start | Self::End | Self::Align => String::new(),
            _ => self.label().into(),
        }
    }
}

const DASHES: [(&str, &str); 4] = [("Liền", "Solid"), ("Gạch", "Dashes"), ("Chấm", "Dots"), ("Gạch chấm", "Dash dot")];
const ENDS: [End; 5] = [End::None, End::Arrow, End::Open, End::Dot, End::Bar];
pub fn installed_fonts() -> Vec<String> {
    unsafe extern "system" fn add(f: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, list: LPARAM) -> i32 {
        // SAFETY: Windows passes a valid font; `list` is the vector below.
        let (f, list) = unsafe { (&*f, &mut *(list.0 as *mut Vec<String>)) };
        let n = f.lfFaceName.iter().position(|c| *c == 0).unwrap_or(32);
        let name = String::from_utf16_lossy(&f.lfFaceName[..n]);
        // Names with @ are for vertical writing.
        if !name.starts_with('@') {
            list.push(name);
        }
        1
    }
    let mut v: Vec<String> = Vec::new();
    let any = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
    // SAFETY: the vector outlives the call; the screen DC is released.
    unsafe {
        let dc = GetDC(None);
        EnumFontFamiliesExW(dc, &any, Some(add), LPARAM(&mut v as *mut _ as isize), 0);
        ReleaseDC(None, dc);
    }
    v.sort_unstable();
    v.dedup();
    v
}

impl Cmd {
    /// Shown in the status bar while the mouse is over it, and in menus.
    pub fn label(self) -> &'static str {
        match self {
            Self::Tool(Tool::Select) => tr("Chọn, dời, sửa (V)", "Select, move, change (V)"),
            Self::Tool(Tool::Draw(Kind::Arrow)) => tr("Mũi tên (A)", "Arrow (A)"),
            Self::Tool(Tool::Draw(Kind::Line)) => tr("Đường thẳng (L)", "Line (L)"),
            Self::Tool(Tool::Draw(Kind::Box)) => tr("Khung (R)", "Box (R)"),
            Self::Tool(Tool::Draw(Kind::Ellipse)) => tr("Elip (O)", "Ellipse (O)"),
            Self::Tool(Tool::Draw(Kind::Pen)) => tr("Bút vẽ (P)", "Pen (P)"),
            Self::Tool(Tool::Draw(Kind::Highlight)) => tr("Tô sáng (H)", "Highlighter (H)"),
            Self::Tool(Tool::Draw(Kind::Text)) => tr("Chữ (T)", "Text (T)"),
            Self::Tool(Tool::Draw(Kind::Callout)) => tr("Bong bóng chỉ: kéo từ chỗ cần chỉ ra chỗ đặt chữ (K)", "Callout: drag from the spot to where the text goes (K)"),
            Self::Tool(Tool::Draw(Kind::Step)) => tr("Số thứ tự (N)", "Step number (N)"),
            Self::Tool(Tool::Draw(Kind::Blur)) => tr("Che mờ (B)", "Blur (B)"),
            Self::Tool(Tool::Crop) => tr("Cắt ảnh (C)", "Crop (C)"),
            Self::Tool(Tool::Draw(Kind::Fancy)) => tr("Mũi tên đậm dần (W)", "Fading arrow (W)"),
            Self::Tool(Tool::Draw(Kind::Poly)) => tr("Gấp khúc, đường cong: bấm từng điểm, bấm đúp để xong (Y)", "Polyline or curve: click each corner, double-click to finish (Y)"),
            Self::Tool(Tool::Draw(Kind::Bracket)) => tr("Ngoặc (J)", "Bracket (J)"),
            Self::Tool(Tool::Draw(Kind::Marker)) => tr("Bút tô sáng (M)", "Freehand highlighter (M)"),
            Self::Tool(Tool::Draw(Kind::Spotlight)) => tr("Đèn rọi: làm tối phần còn lại (S)", "Spotlight: darkens the rest (S)"),
            Self::Tool(Tool::Draw(Kind::Magnify)) => tr("Kính lúp (G)", "Magnifier (G)"),
            Self::Tool(Tool::Draw(Kind::Picture)) => tr("Ảnh, sticker", "Picture, sticker"),
            Self::Tool(Tool::Draw(Kind::Eraser)) => tr("Tẩy: tô bằng màu nền xung quanh (E)", "Eraser: paints the background colour (E)"),
            Self::Tool(Tool::Draw(Kind::Bucket)) => tr("Tô màu loang (F)", "Fill an area of one colour (F)"),
            Self::Tool(Tool::Plate) => tr("Khung chữ có nền (X)", "Text on a plate (X)"),
            Self::Tool(Tool::Polygon) => tr("Đa giác: bấm từng điểm, bấm đúp để khép kín (U)", "Polygon: click each corner, double-click to close it (U)"),
            Self::Tool(Tool::Area) => tr("Chọn vùng ảnh để dời, chép, xóa (D)", "Pick part of the picture to move, copy, clear (D)"),
            Self::Emoji => tr("Chèn biểu tượng cảm xúc (I)", "Insert an emoji (I)"),
            Self::Adjust => tr("Đổi cỡ, xoay, viền, bóng, chỉnh màu...", "Resize, rotate, border, shadow, colours..."),
            Self::Cut => tr("Cắt ra clipboard\tCtrl+X", "Cut\tCtrl+X"),
            Self::CropToArea => tr("Cắt ảnh theo vùng này", "Crop to this area"),
            Self::FillArea => tr("Tô màu vùng này...", "Fill this area..."),
            Self::Strip(true) => tr("Bỏ dải ngang này, nối hai phần còn lại", "Take out these rows and join the rest"),
            Self::Strip(false) => tr("Bỏ dải dọc này, nối hai phần còn lại", "Take out these columns and join the rest"),
            Self::Picture(w) => match w {
                Work::Resize => tr("Đổi size ảnh...\tCtrl+R", "Resize...\tCtrl+R"),
                Work::Right => tr("Xoay phải 90°", "Rotate right"),
                Work::Left => tr("Xoay trái 90°", "Rotate left"),
                Work::Around => tr("Xoay 180°", "Rotate 180°"),
                Work::Angle => tr("Xoay góc bất kỳ...", "Rotate by an angle..."),
                Work::FlipX => tr("Lật gương ngang", "Mirror horizontally"),
                Work::FlipY => tr("Lật gương dọc", "Mirror vertically"),
                Work::Border => tr("Thêm viền...", "Border..."),
                Work::Shadow => tr("Đổ bóng...", "Shadow..."),
                Work::Torn => tr("Xé mép giấy...", "Torn edge..."),
                Work::Fade => tr("Làm mờ viền...", "Faded edge..."),
                Work::Caption => tr("Gắn caption...", "Caption..."),
                Work::Tone => tr("Chỉnh màu / Filter...", "Colours and sharpness..."),
                Work::Grow => tr("Nới khung...", "Add space around..."),
                Work::Strip => tr("Cắt khúc giữa...", "Take out a strip..."),
            },
            Self::Menu(_) => tr("Bấm để mở menu (F10)", "Click to open the menu (F10)"),
            Self::ZoomFull => tr("Cỡ thật 100% (Ctrl+1)", "Actual size (Ctrl+1)"),
            Self::Theme(None) => tr("Màu theo Windows", "Colours as in Windows"),
            Self::Theme(Some(false)) => tr("Giao diện sáng", "Light"),
            Self::Theme(Some(true)) => tr("Giao diện tối", "Dark"),
            Self::Settings => tr("Cài đặt...", "Settings..."),
            Self::Keys => tr("Phím tắt (F1)", "Shortcuts (F1)"),
            Self::License => tr("Giấy phép...", "Licence..."),
            Self::About => tr("Giới thiệu RustStone...", "About RustStone..."),
            Self::Quit => tr("Đóng cửa sổ (Alt+F4)", "Close the window (Alt+F4)"),
            Self::Tab(_) => tr("Bấm để xem ảnh này, chuột giữa để đóng, chuột phải để xem thêm", "Click to see this picture, middle click closes it, right-click for more"),
            Self::CloseTab(_) | Self::CloseThis => tr("Đóng tab (Ctrl+W)", "Close tab (Ctrl+W)"),
            Self::CloseOthers => tr("Đóng các tab khác", "Close the other tabs"),
            Self::NewTab => tr("Tab mới (Ctrl+T). Chuột phải để mở tệp hoặc lấy ảnh từ clipboard", "New tab (Ctrl+T). Right-click to open a file or take a picture from the clipboard"),
            Self::TabList => tr("Mọi tab đang mở (Ctrl+Tab để chuyển)", "All open tabs (Ctrl+Tab switches)"),
            Self::OpenFile => tr("Mở ảnh... (Ctrl+O)", "Open a picture... (Ctrl+O)"),
            Self::FromClipboard => tr("Ảnh từ clipboard (Ctrl+N)", "Picture from the clipboard (Ctrl+N)"),
            Self::NextTab => tr("Tab sau (Ctrl+Tab)", "Next tab (Ctrl+Tab)"),
            Self::LastTab => tr("Tab trước (Ctrl+Shift+Tab)", "Previous tab (Ctrl+Shift+Tab)"),
            Self::Preset(_) => tr("Vibe dựng sẵn: bấm để dùng", "Ready-made style: click to use it"),
            Self::MoreTop | Self::MoreProps => tr("Xem thêm", "More"),
            Self::Ratio(..) | Self::RatioMenu => tr("Giữ tỉ lệ khung cắt", "Keep the crop in these proportions"),
            Self::CropSize => tr("Bấm để gõ vị trí và cỡ khung", "Click to type place and size of the crop"),
            Self::CropKeep => tr("Chốt khung cắt (Enter)", "Keep this crop (Enter)"),
            Self::CropDrop => tr("Bỏ, quay lại khung cũ (Esc)", "Give up, back to the old crop (Esc)"),
            Self::ZoomOut => tr("Thu nhỏ (Ctrl+−)", "Zoom out (Ctrl+−)"),
            Self::ZoomIn => tr("Phóng to (Ctrl++)", "Zoom in (Ctrl++)"),
            Self::ZoomFit => tr("Đổi giữa vừa cửa sổ và 100% (Ctrl+0, Ctrl+1)", "Switch between fit and 100% (Ctrl+0, Ctrl+1)"),
            Self::Print => tr("In ảnh (Ctrl+P)", "Print (Ctrl+P)"),
            Self::Prop(p) if p.range().is_some() => tr("Bấm để chọn, hoặc lăn chuột trên nút để tăng giảm. Phím [ và ] đổi cỡ", "Click to choose, or turn the wheel over it. Keys [ and ] change the size"),
            Self::Prop(p) => p.label(),
            Self::Insert => tr("Chèn ảnh từ tệp. Ctrl+V để dán ảnh", "Insert a picture file. Ctrl+V pastes a picture"),
            Self::Cursor => tr("Chèn con trỏ chuột", "Insert a mouse pointer"),
            Self::Undo => tr("Quay xe: hoàn tác (Ctrl+Z)", "Undo (Ctrl+Z)"),
            Self::Redo => tr("Làm lại (Ctrl+Y)", "Redo (Ctrl+Y)"),
            Self::Delete => tr("Bay màu: xóa chú thích đang chọn (Delete)", "Delete the selected annotation (Delete)"),
            Self::Copy => tr("Chép lẹ vào clipboard (Ctrl+C)", "Copy picture (Ctrl+C)"),
            Self::Save => tr("Lưu vào thư mục ảnh (Ctrl+S)", "Save to the pictures folder (Ctrl+S)"),
            Self::SaveAs => tr("Lưu thành... (Ctrl+Shift+S)", "Save as... (Ctrl+Shift+S)"),
            Self::Done => tr("Chép rồi đóng tab này (Enter)", "Copy and close this tab (Enter)"),
            Self::Duplicate => tr("Nhân đôi\tCtrl+D", "Duplicate\tCtrl+D"),
            Self::Front => tr("Đưa lên trên\tPage Up", "Bring to front\tPage Up"),
            Self::Back => tr("Đưa xuống dưới\tPage Down", "Send to back\tPage Down"),
            Self::EditText => tr("Sửa chữ\tF2", "Edit text\tF2"),
            Self::SelectAll => tr("Chọn tất cả\tCtrl+A", "Select all\tCtrl+A"),
            Self::Paste => tr("Dán ảnh\tCtrl+V", "Paste picture\tCtrl+V"),
            Self::Swap => tr("Đảo hai đầu", "Swap ends"),
            Self::Straighten => tr("Làm thẳng", "Straighten"),
            Self::Align(a) => match a {
                Align::Left => tr("Căn mép trái", "Align left"),
                Align::Center => tr("Căn giữa theo chiều ngang", "Align centres"),
                Align::Right => tr("Căn mép phải", "Align right"),
                Align::Top => tr("Căn mép trên", "Align top"),
                Align::Middle => tr("Căn giữa theo chiều dọc", "Align middles"),
                Align::Bottom => tr("Căn mép dưới", "Align bottom"),
                Align::Size => tr("Cùng kích thước", "Same size"),
                Align::FlipX => tr("Lật ngang", "Flip horizontally"),
                Align::FlipY => tr("Lật dọc", "Flip vertically"),
            },
        }
    }
}

// ---- ready-made styles ----

pub const PRESETS: usize = 6;

fn has_presets(kind: Kind) -> bool {
    matches!(kind, Kind::Arrow | Kind::Line | Kind::Fancy | Kind::Box | Kind::Ellipse | Kind::Text | Kind::Callout | Kind::Step)
}

/// Ready-made looks. What they leave open, such as the font, stays as it is.
pub fn presets(kind: Kind, now: &Style) -> [Style; PRESETS] {
    let base = Style { font: now.font, text_px: now.text_px, amount: now.amount, letters: now.letters, align: now.align, spacing: now.spacing, ..Style::NEW };
    let line = |rgb, width, dash, end, halo, shadow| Style { rgb, width, dash, ends: (End::None, end), halo, shadow, ..base };
    let frame = |rgb, width, dash, round, fill, cover, shadow| Style { rgb, width, dash, round, fill, cover, shadow, ..base };
    let words = |rgb, fill, halo| Style { rgb, fill, halo, round: if fill.is_some() { 10 } else { 0 }, bold: fill.is_none(), shadow: true, ..base };
    match kind {
        Kind::Arrow | Kind::Line => {
            let (tip, open) = if kind == Kind::Arrow { (End::Arrow, End::Open) } else { (End::None, End::None) };
            [
                line(CORAL, 3, 0, tip, None, true), line(0x6D28D9, 4, 0, open, None, true), line(0x84CC16, 4, 0, tip, Some(INK), false),
                line(0x0284C7, 2, 0, tip, None, false), line(0x4A5058, 2, 1, tip, None, false), line(WHITE, 3, 0, tip, Some(INK), true),
            ]
        }
        Kind::Fancy => [(CORAL, 9), (0x6D28D9, 9), (0x84CC16, 9), (0x0284C7, 9), (0xF97316, 14), (INK, 6)].map(|(c, w)| line(c, w, 0, End::None, None, true)),
        Kind::Box | Kind::Ellipse => [
            frame(CORAL, 3, 0, 4, None, 100, true), frame(0x5B21B6, 2, 0, 6, None, 100, false), frame(0x84CC16, 3, 0, 4, Some(0x84CC16), 15, false),
            frame(0xFACC15, 3, 0, 4, Some(0xFACC15), 25, false), frame(0x524C6B, 2, 1, 4, None, 100, false), frame(WHITE, 3, 0, 6, None, 100, true),
        ],
        Kind::Step => [CORAL, 0x5B21B6, 0x4D7C0F, 0x0284C7, 0xEA580C, INK].map(|c| Style { bold: true, ..words(c, None, None) }),
        Kind::Text if now.fill.is_none() => [
            words(CORAL, None, Some(WHITE)), words(0x5B21B6, None, Some(WHITE)), words(0x84CC16, None, Some(INK)),
            words(0x0284C7, None, Some(WHITE)), words(INK, None, Some(WHITE)), words(WHITE, None, Some(INK)),
        ],
        _ => [
            words(0x171521, Some(WHITE), Some(CORAL)), words(WHITE, Some(0x5B21B6), None), words(0x1A2E05, Some(0xD9F99D), None),
            words(WHITE, Some(0x181622), None), words(0x0C4A6E, Some(0xE0F2FE), None), words(WHITE, Some(CORAL), None),
        ],
    }
}

// ---- layout ----

fn px(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
}

pub struct Bars {
    /// Height of the strip of tabs, part of `top`.
    pub tabs: i32,
    pub left: i32,
    pub top: i32,
    pub bottom: i32,
    /// Free space around the picture, so handles at its edge can be grabbed.
    pub gap: i32,
}

impl Bars {
    pub fn new(dpi: i32) -> Self {
        Self { tabs: px(dpi, 30), left: px(dpi, 80), top: px(dpi, 110), bottom: px(dpi, 26), gap: px(dpi, 14) }
    }
}

/// Smallest client size.
pub fn least(dpi: i32) -> (i32, i32) {
    (px(dpi, 784), px(dpi, 521))
}

/// Everything the bars show. Two equal ones look the same.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub dpi: i32,
    pub client: (i32, i32),
    pub dark: bool,
    pub tool: Tool,
    /// What the property bar is about: the tool, or the one that made the selected shape.
    pub about: Tool,
    pub style: Style,
    pub hot: Option<Cmd>,
    /// Whether undo, redo and delete have something to do.
    pub can: [bool; 3],
    pub hint: &'static str,
    pub crop: Rect,
    pub percent: i32,
    pub ratio: (i32, i32),
    /// How far the left bar is scrolled.
    pub column: i32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Button(Cmd),
    Label(&'static str),
    Group(&'static str),
    /// On which strip.
    Line(usize),
    Badge,
}

impl Part {
    fn strip(&self) -> usize {
        match self {
            Self::Button(c) => strip_of(*c),
            Self::Line(strip) => *strip,
            Self::Group(_) => 2,
            Self::Label(_) | Self::Badge => 1,
        }
    }
}

/// Where everything is, and what did not fit on the command bar and on the property bar.
#[derive(Default)]
struct Places {
    parts: Vec<(Part, Rect)>,
    top: Vec<Cmd>,
    props: Vec<Cmd>,
}

struct Slot {
    /// A line before it.
    line: bool,
    label: &'static str,
    cmd: Cmd,
    w: i32,
}

/// Icon, words and whether it opens a list.
fn face(c: Cmd) -> (Option<&'static str>, &'static str, bool) {
    match c {
        Cmd::Tool(t) => (Some(t.icon()), "", false),
        Cmd::Insert => (Some(icon::INSERT), "", false),
        Cmd::Cursor => (Some(icon::CURSOR), "", false),
        Cmd::Emoji => (Some(icon::EMOJI), "", false),
        Cmd::Adjust => (Some(icon::IMAGE), tr("Chỉnh ảnh", "Picture"), true),
        Cmd::Undo => (Some(icon::UNDO), "", false),
        Cmd::Redo => (Some(icon::REDO), "", false),
        Cmd::Delete => (Some(icon::DELETE), "", false),
        Cmd::Copy => (Some(icon::COPY), tr("Chép lẹ", "Copy"), false),
        Cmd::Save => (Some(icon::SAVE), tr("Lưu", "Save"), false),
        Cmd::SaveAs => (Some(icon::SAVEAS), tr("Lưu thành", "Save as"), false),
        Cmd::Print => (Some(icon::PRINT), "", false),
        Cmd::Done => (Some(icon::DONE), tr("Xong! Gửi luôn", "Done"), false),
        Cmd::MoreTop | Cmd::MoreProps => (Some(icon::MORE), "", false),
        Cmd::CropKeep => (None, tr("Chốt cắt (Enter)", "Crop (Enter)"), false),
        Cmd::CropDrop => (None, tr("Hủy (Esc)", "Cancel (Esc)"), false),
        Cmd::Ratio(16, _) => (None, "16:9", false),
        Cmd::Ratio(4, _) => (None, "4:5 IG", false),
        Cmd::Ratio(..) => (None, "1:1", false),
        Cmd::Prop(p) if p.is_switch() => (None, p.label(), false),
        _ => (None, "", false),
    }
}

/// Proportions with a button of their own, and all in the list.
const QUICK: [(i32, i32); 3] = [(16, 9), (4, 5), (1, 1)];
pub const RATIOS: [(i32, i32); 10] = [(0, 0), (16, 9), (4, 3), (3, 2), (21, 9), (1, 1), (4, 5), (3, 4), (2, 3), (9, 16)];

pub fn ratio_name(r: (i32, i32)) -> String {
    if r.0 == 0 { tr("Tự do", "Any").into() } else { format!("{}:{}", r.0, r.1) }
}

impl Look {
    fn px(&self, v: i32) -> i32 {
        px(self.dpi, v)
    }

    /// Command bar, property bar, tools, status bar.
    pub fn strips(&self) -> [Rect; 4] {
        let (b, (w, h)) = (Bars::new(self.dpi), self.client);
        let bar = (b.top - b.tabs) / 2;
        [Rect::new(0, b.tabs, w, bar), Rect::new(0, b.tabs + bar, w, b.top - b.tabs - bar), Rect::new(0, b.top, b.left, (h - b.top - b.bottom).max(0)), Rect::new(0, h - b.bottom, w, b.bottom)]
    }

    /// Only what matters for one strip, to see whether it has to be painted again.
    pub fn part(&self, strip: usize) -> Self {
        let mut l = *self;
        if self.hot.is_some_and(|c| strip_of(c) != strip) {
            l.hot = None;
        }
        if strip != 0 {
            l.can = [false; 3];
        }
        if strip != 1 {
            (l.about, l.style, l.ratio) = (Tool::Select, Style::NEW, (0, 0));
        }
        if strip != 2 {
            (l.column, l.client.1) = (0, if strip == 3 { l.client.1 } else { 0 });
        }
        if strip != 3 {
            (l.hint, l.percent) = ("", 0);
        }
        if strip == 0 || strip == 3 {
            l.tool = Tool::Select;
        }
        if !(strip == 3 || strip == 1 && self.tool == Tool::Crop) {
            l.crop = Rect::default();
        }
        l
    }

    /// Height of the left bar's contents.
    fn column_height(&self) -> i32 {
        self.column_parts().last().map_or(0, |(_, r)| r.bottom()) - Bars::new(self.dpi).top + self.column + self.px(6)
    }

    /// How far the left bar can be scrolled.
    pub fn column_room(&self) -> i32 {
        (self.column_height() - self.strips()[2].h).max(0)
    }

    fn column_parts(&self) -> Vec<(Part, Rect)> {
        let px = |v| self.px(v);
        let mut out = Vec::new();
        let mut y = Bars::new(self.dpi).top + px(3) - self.column;
        let mut from = 0;
        for (g, (vi, en, n)) in GROUPS.into_iter().enumerate() {
            let list: Vec<Cmd> = if n == 0 { STICKERS.to_vec() } else { TOOLS[from..from + n].iter().map(|t| Cmd::Tool(t.0)).collect() };
            from += n;
            if g > 0 {
                out.push((Part::Line(2), Rect::new(px(8), y, px(64), 1)));
                y += px(1);
            }
            out.push((Part::Group(tr(vi, en)), Rect::new(px(8), y, px(68), px(14))));
            y += px(15);
            let rows = list.len() as i32;
            for (i, c) in list.into_iter().enumerate() {
                let (col, row) = (i as i32 % 2, i as i32 / 2);
                out.push((Part::Button(c), Rect::new(px(7) + col * px(34), y + row * px(29), px(31), px(26))));
            }
            y += (rows + 1) / 2 * px(29);
        }
        out
    }

    fn places(&self) -> Places {
        let px = |v| self.px(v);
        let (thin, bold) = (font(px(12), 400, "Segoe UI"), font(px(12), 600, "Segoe UI"));
        // Bold words are the widest a button can have.
        let wide = |c: Cmd| {
            let (icon, words, list) = face(c);
            match (icon, words) {
                (Some(_), "") => px(30),
                _ => px(18) + icon.map_or(0, |_| px(23)) + text_width(&bold, words) + if list { px(14) } else { 0 },
            }
        };
        let mut p = Places { parts: self.column_parts(), ..Default::default() };
        let [top, prop, _, status] = self.strips();
        // The left end of a bar.
        let start = px(8);
        let row = |parts: &mut Vec<(Part, Rect)>, slots: Vec<Slot>, mut x: i32, bar: &Rect, h: i32, limit: i32, more: Cmd| -> Vec<Cmd> {
            let (gap, y) = (px(5), bar.y + (bar.h - h) / 2);
            let words: Vec<i32> = slots.iter().map(|s| if s.label.is_empty() { 0 } else { text_width(&thin, s.label) + px(5) }).collect();
            let width = |i: usize| if slots[i].line { px(12) } else { 0 } + words[i] + slots[i].w + gap;
            let total: i32 = (0..slots.len()).map(width).sum();
            let room = if x + total - gap <= limit { limit } else { limit - px(30) - gap };
            for (i, s) in slots.iter().enumerate() {
                if x + width(i) - gap > room {
                    parts.push((Part::Button(more), Rect::new(x, y, px(30), h)));
                    return slots[i..].iter().map(|s| s.cmd).collect();
                }
                if s.line {
                    parts.push((Part::Line(strip_of(s.cmd)), Rect::new(x + px(3), bar.y + px(10), 1, bar.h - px(20))));
                    x += px(12);
                }
                if words[i] > 0 {
                    parts.push((Part::Label(s.label), Rect::new(x, y, words[i], h)));
                    x += words[i];
                }
                parts.push((Part::Button(s.cmd), Rect::new(x, y, s.w, h)));
                x += s.w + gap;
            }
            Vec::new()
        };
        let done = wide(Cmd::Done);
        let right = top.w - px(10);
        p.parts.push((Part::Button(Cmd::Done), Rect::new(right - done, top.y + px(6), done, px(28))));
        let commands = [Cmd::Adjust, Cmd::Undo, Cmd::Redo, Cmd::Delete, Cmd::Copy, Cmd::Save, Cmd::SaveAs, Cmd::Print];
        let slots = commands.map(|c| Slot { line: matches!(c, Cmd::Undo | Cmd::Copy), label: "", cmd: c, w: wide(c) });
        p.top = row(&mut p.parts, slots.into(), start, &top, px(28), right - done - px(12), Cmd::MoreTop);

        // The same width for every tool, so the controls after it stay where they are.
        let badge = Rect::new(start, prop.y + (prop.h - px(24)) / 2, px(112), px(24));
        p.parts.push((Part::Badge, badge));
        let first = badge.right() + px(5);
        if self.tool == Tool::Crop {
            let (keep, drop) = (wide(Cmd::CropKeep), wide(Cmd::CropDrop));
            let y = prop.y + (prop.h - px(26)) / 2;
            p.parts.push((Part::Button(Cmd::CropDrop), Rect::new(right - drop, y, drop, px(26))));
            p.parts.push((Part::Button(Cmd::CropKeep), Rect::new(right - drop - px(6) - keep, y, keep, px(26))));
            let mut slots = vec![Slot { line: true, label: tr("Khung:", "Shape:"), cmd: Cmd::RatioMenu, w: px(68) }];
            slots.extend(QUICK.map(|(a, b)| Slot { line: false, label: "", cmd: Cmd::Ratio(a, b), w: wide(Cmd::Ratio(a, b)) }));
            slots.push(Slot { line: true, label: tr("Cỡ:", "Size:"), cmd: Cmd::CropSize, w: px(228) });
            p.props = row(&mut p.parts, slots, first, &prop, px(26), right - drop - keep - px(16), Cmd::MoreProps);
        } else if let Some(kind) = self.about.kind() {
            let mut slots = Vec::new();
            if has_presets(kind) {
                slots.extend((0..PRESETS).map(|i| Slot { line: i == 0, label: if i == 0 { "Vibe:" } else { "" }, cmd: Cmd::Preset(i), w: px(30) }));
            }
            slots.extend(props(kind).iter().enumerate().map(|(i, p)| {
                let ((label, w), cmd) = (p.control(kind), Cmd::Prop(*p));
                // The colours of a text follow after its letters.
                Slot { line: i == 0 || (*p == Prop::Color), label, cmd, w: if w > 0 { px(w) } else { wide(cmd) } }
            }));
            p.props = row(&mut p.parts, slots, first, &prop, px(26), right, Cmd::MoreProps);
        }

        let y = status.y + (status.h - px(18)) / 2;
        let mut x = status.w - px(10);
        for (c, w) in [(Cmd::ZoomIn, 18), (Cmd::ZoomFit, 46), (Cmd::ZoomOut, 18)] {
            x -= px(w);
            p.parts.push((Part::Button(c), Rect::new(x, y, px(w), px(18))));
        }
        p.parts.push((Part::Line(3), Rect::new(x - px(8), status.y + px(6), 1, status.h - px(12))));
        p
    }

    /// Every button with its place.
    pub fn buttons(&self) -> Vec<(Cmd, Rect)> {
        self.places().parts.into_iter().filter_map(|(p, r)| if let Part::Button(c) = p { Some((c, r)) } else { None }).collect()
    }

    /// Behind the "..." of the command bar and of the property bar.
    pub fn hidden(&self) -> (Vec<Cmd>, Vec<Cmd>) {
        let p = self.places();
        (p.top, p.props)
    }

    pub fn button_at(&self, x: i32, y: i32) -> Option<Cmd> {
        let strips = self.strips();
        // Most mouse moves are over the picture.
        let strip = strips.iter().position(|s| s.contains(x, y))?;
        self.buttons().into_iter().find(|(c, r)| strip_of(*c) == strip && r.contains(x, y)).map(|b| b.0)
    }
}

/// Buttons as they are for a tool with nothing selected.
pub fn layout(dpi: i32, client: (i32, i32), tool: Tool) -> Vec<(Cmd, Rect)> {
    start(dpi, client, tool).buttons()
}

fn start(dpi: i32, client: (i32, i32), tool: Tool) -> Look {
    Look {
        dpi, client, dark: false, tool, about: tool, style: Style::NEW, hot: None, can: [true; 3], hint: "", crop: Rect::new(0, 0, 1, 1), percent: 100, ratio: (0, 0), column: 0,
    }
}

fn strip_of(c: Cmd) -> usize {
    match c {
        Cmd::Tool(_) | Cmd::Insert | Cmd::Cursor | Cmd::Emoji => 2,
        Cmd::ZoomOut | Cmd::ZoomFit | Cmd::ZoomIn => 3,
        // Painted by `tabs::Strip`.
        Cmd::Menu(_) | Cmd::Tab(_) | Cmd::CloseTab(_) | Cmd::NewTab | Cmd::TabList => 4,
        Cmd::Prop(_) | Cmd::Preset(_) | Cmd::MoreProps | Cmd::Ratio(..) | Cmd::RatioMenu | Cmd::CropSize | Cmd::CropKeep | Cmd::CropDrop => 1,
        _ => 0,
    }
}

// ---- painting ----

struct Words {
    r: Rect,
    s: String,
    rgb: u32,
    /// Height and weight.
    font: (i32, i32),
    flags: DRAW_TEXT_FORMAT,
}

pub const CARET: &str = "*M5 8L15 8L10 13Z";
const NOTHING: &str = "M4 16L16 4";
const ALIGNED: [&str; 3] = ["M3 5L17 5|M3 10L11 10|M3 15L14 15", "M3 5L17 5|M6 10L14 10|M5 15L15 15", "M3 5L17 5|M9 10L17 10|M6 15L17 15"];

/// Paints one strip of a window-sized picture.
pub fn paint(out: &mut Image, l: &Look, strip: usize) {
    let t = theme();
    let area = l.strips()[strip];
    let px = |v| l.px(v);
    let dc = out.dc();
    // SAFETY: valid DC; the clip region is taken off below.
    unsafe {
        let clip = CreateRectRgn(area.x, area.y, area.right(), area.bottom());
        SelectClipRgn(dc, clip);
        let _ = DeleteObject(clip);
    }
    fill(dc, &area, if strip == 1 { t.surface } else { t.app });
    let edge = match strip {
        2 => Rect::new(area.right() - 1, area.y, 1, area.h),
        3 => Rect::new(area.x, area.y, area.w, 1),
        _ => Rect::new(area.x, area.bottom() - 1, area.w, 1),
    };
    fill(dc, &edge, t.line);
    let mut words: Vec<Words> = Vec::new();
    let mut samples: Vec<(Shape, Rect)> = Vec::new();
    let places = l.places();
    let g = Plus::on(dc);
    for (p, r) in places.parts.iter().filter(|(p, _)| p.strip() == strip) {
        let small = (px(12), 400);
        let mut say = |r: Rect, s: &str, rgb: u32, font: (i32, i32), flags: DRAW_TEXT_FORMAT| words.push(Words { r, s: s.into(), rgb, font, flags: flags | DT_VCENTER });
        let c = match p {
            Part::Line(_) => {
                fill(dc, r, t.line);
                continue;
            }
            Part::Label(s) => {
                say(*r, s, t.soft, small, DT_LEFT);
                continue;
            }
            Part::Group(s) => {
                say(*r, s, t.soft, (px(9), 700), DT_LEFT);
                continue;
            }
            Part::Badge => {
                plate(&g, r, px(4), Some(t.badge), Some((if t.dark { t.badge_ink } else { 0xA3D65C }, 1)));
                draw_icon(&g, l.about.icon(), (r.x + px(8), r.y + (r.h - px(15)) / 2), px(15), t.badge_ink);
                say(Rect::new(r.x + px(28), r.y, r.w - px(32), r.h), l.about.name(), t.badge_ink, (px(12), 700), DT_LEFT | DT_END_ELLIPSIS);
                continue;
            }
            Part::Button(c) => *c,
        };
        let hot = l.hot == Some(c);
        let usable = match c {
            Cmd::Undo => l.can[0],
            Cmd::Redo => l.can[1],
            Cmd::Delete => l.can[2],
            _ => true,
        };
        let on = match c {
            Cmd::Tool(tool) => tool == l.tool,
            Cmd::Prop(p) => p.is_switch() && p.get(&l.style) > 0,
            Cmd::Preset(i) => l.about.kind().is_some_and(|k| presets(k, &l.style)[i] == l.style),
            Cmd::Ratio(a, b) => l.ratio == (a, b),
            Cmd::RatioMenu => !QUICK.contains(&l.ratio),
            _ => false,
        };
        let main = matches!(c, Cmd::Done | Cmd::CropKeep);
        let ghost = matches!(c, Cmd::Tool(_) | Cmd::Insert | Cmd::Cursor | Cmd::Emoji | Cmd::Undo | Cmd::Redo | Cmd::Delete | Cmd::SaveAs | Cmd::Print | Cmd::ZoomFit | Cmd::CropSize);
        let (flat, round) = (r.offset(px(2), px(2)), px(4));
        if main {
            plate(&g, &flat, round, Some(t.drop), None);
            plate(&g, r, round, Some(if hot { 0x7C3AED } else { t.accent }), None);
        } else if on {
            if matches!(c, Cmd::Tool(_) | Cmd::Preset(_)) {
                plate(&g, &flat, round, Some(t.edge), None);
            }
            plate(&g, r, round, Some(t.active), Some((t.edge, 1)));
        } else if ghost {
            if hot && usable && c != Cmd::CropSize {
                plate(&g, r, round, Some(t.hover), None);
            }
        } else {
            plate(&g, r, round, Some(if hot { t.hover } else { t.surface }), Some((t.control, 1)));
        }
        let ink = if main { ON_ACCENT } else if !usable { t.off } else if on { t.accent_ink } else { t.ink };
        let caret = || draw_icon(&g, CARET, (r.right() - px(16), r.y + (r.h - px(9)) / 2), px(9), t.soft);
        let weight = if main || on { 600 } else { 400 };
        match c {
            Cmd::Preset(i) => {
                if let Some(k) = l.about.kind() {
                    let style = presets(k, &l.style)[i];
                    let luma = |c: u32| ((c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)) as i32 / 10;
                    // A white line on a white button, or a dark one on a dark button, needs another ground.
                    if style.halo.is_none() && style.fill.is_none() && (luma(style.rgb) - luma(t.surface)).abs() < 45 {
                        let inner = Rect::new(r.x + px(3), r.y + px(3), r.w - px(6), r.h - px(6));
                        plate(&g, &inner, px(3), Some(if t.dark { 0xC3BDDD } else { 0x524C6B }), None);
                    }
                    samples.push(sample(k, &style, i));
                    samples.last_mut().into_iter().for_each(|s| s.1 = *r);
                }
            }
            Cmd::Prop(p) if p.is_color() => {
                let side = px(14);
                let s = Rect::new(r.x + px(8), r.y + (r.h - side) / 2, side, side);
                let now = p.get(&l.style);
                plate(&g, &s, px(3), Some(if now < 0 { t.surface } else { now as u32 }), Some((t.off, 1)));
                if now < 0 {
                    draw_icon(&g, NOTHING, (s.x, s.y), side, CORAL);
                }
                caret();
            }
            Cmd::Prop(p @ (Prop::Start | Prop::End)) => {
                let end = if p == Prop::Start { l.style.ends.0 } else { l.style.ends.1 };
                let mut s = Shape::new(Kind::Line, (12, 26), Style { rgb: t.ink, width: 3, ends: if p == Prop::Start { (end, End::None) } else { (End::None, end) }, ..Style::NEW });
                s.b = (62, 26);
                samples.push((s, *r));
                caret();
            }
            Cmd::Prop(Prop::Align) => {
                draw_icon(&g, ALIGNED[l.style.align.min(2) as usize], (r.x + px(7), r.y + (r.h - px(15)) / 2), px(15), t.ink);
                caret();
            }
            Cmd::Prop(p) if !p.is_switch() => {
                say(Rect::new(r.x + px(8), r.y, r.w - px(24), r.h), &p.value(&l.style, l.about.kind()), ink, small, DT_LEFT | DT_END_ELLIPSIS);
                caret();
            }
            // Drawn below, with fonts of their own.
            Cmd::Prop(Prop::Bold | Prop::Italic | Prop::Underline) => {}
            Cmd::RatioMenu => {
                let name = ratio_name(if QUICK.contains(&l.ratio) { (0, 0) } else { l.ratio });
                say(Rect::new(r.x + px(8), r.y, r.w - px(20), r.h), &name, ink, (px(12), weight), DT_LEFT);
                caret();
            }
            Cmd::CropSize => {
                let w = (r.w - px(9)) / 4;
                for (i, (vi, en, v)) in [("X", "X", l.crop.x), ("Y", "Y", l.crop.y), ("R", "W", l.crop.w), ("C", "H", l.crop.h)].into_iter().enumerate() {
                    let f = Rect::new(r.x + i as i32 * (w + px(3)), r.y, w, r.h);
                    plate(&g, &f, px(3), Some(if hot { t.hover } else { t.app }), Some((t.control, 1)));
                    say(f, &format!("{}: {v}", tr(vi, en)), t.ink, (px(11), 400), DT_CENTER);
                }
            }
            Cmd::ZoomIn => say(*r, "+", ink, small, DT_CENTER),
            Cmd::ZoomOut => say(*r, "−", ink, small, DT_CENTER),
            Cmd::ZoomFit => say(*r, &format!("{}%", l.percent), ink, (px(11), 400), DT_CENTER),
            _ => {
                let (icon, s, list) = face(c);
                let mut x = r.x + px(9);
                if let Some(d) = icon {
                    let side = px(18);
                    draw_icon(&g, d, (if s.is_empty() { r.x + (r.w - side) / 2 } else { x }, r.y + (r.h - side) / 2), side, ink);
                    x += side + px(5);
                }
                if icon.is_none() {
                    say(*r, s, ink, (px(12), weight), DT_CENTER);
                } else if !s.is_empty() {
                    say(Rect::new(x, r.y, r.right() - x, r.h), s, ink, (px(12), weight), DT_LEFT);
                }
                if list {
                    caret();
                }
            }
        }
    }
    if strip == 2 && l.column_room() > 0 {
        let (all, high) = (l.column_height(), area.h);
        let thumb = Rect::new(area.right() - px(6), area.y + l.column * high / all, px(4), high * high / all);
        plate(&g, &thumb, px(2), Some(t.control), None);
    }
    if strip == 3 {
        let dot = px(6);
        g.panel(&Rect::new(px(10), area.y + (area.h - dot) / 2, dot, dot), None, Some(t.accent), None);
        let small = (px(11), 400);
        let line = Rect::new(px(22), area.y, area.w - px(22 + 118), area.h);
        words.push(Words { r: line, s: format!("{} × {} px", l.crop.w, l.crop.h), rgb: t.soft, font: small, flags: DT_RIGHT | DT_VCENTER });
        words.push(Words { r: Rect::new(line.x, line.y, line.w - px(110), line.h), s: l.hint.into(), rgb: t.soft, font: small, flags: DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS });
    }
    // GDI+ is done before GDI writes on the same surface.
    drop(g);
    let mut fonts: Vec<((i32, i32), Gdi)> = Vec::new();
    for w in &words {
        if !fonts.iter().any(|f| f.0 == w.font) {
            fonts.push((w.font, font(w.font.0, w.font.1, "Segoe UI")));
        }
        if let Some((_, f)) = fonts.iter().find(|f| f.0 == w.font) {
            text(dc, f, w.rgb, &w.r, w.flags, &w.s);
        }
    }
    for (p, r) in places.parts.iter().filter(|_| strip == 1) {
        let Part::Button(Cmd::Prop(p @ (Prop::Bold | Prop::Italic | Prop::Underline))) = p else { continue };
        let f = text_font(px(14), &Style { bold: *p == Prop::Bold, italic: *p == Prop::Italic, underline: *p == Prop::Underline, ..Style::NEW });
        text(dc, &f, if p.get(&l.style) > 0 { t.accent_ink } else { t.ink }, r, DT_CENTER | DT_VCENTER, &p.value(&l.style, None));
    }
    // Drawn at double size and halved, so thin lines and heads keep their proportions.
    let k = l.dpi as f64 / 96.0 / 2.0;
    for (s, r) in &samples {
        shapes::draw(out, s, 1, &View { shift: (r.x, r.y), scale: k, limit: area }, &area);
    }
    // SAFETY: valid DC.
    unsafe { SelectClipRgn(out.dc(), None) };
}

pub fn draw_icon(g: &Plus, data: &str, at: (i32, i32), side: i32, rgb: u32) {
    // GDI+ counts from the middle of a pixel.
    g.icon(data, (at.0 as f32 - 0.5, at.1 as f32 - 0.5), side as f32 / 20.0, rgb);
}

/// A small example of a style, in a field of 60 by 52.
fn sample(kind: Kind, style: &Style, i: usize) -> (Shape, Rect) {
    let style = Style { shadow: false, text_px: 30, font: 0, ..*style };
    let mut s = Shape::new(kind, (12, 40), Style { width: style.width.min(9), ..style });
    s.b = (48, 12);
    match kind {
        Kind::Box | Kind::Ellipse => (s.a, s.b) = ((12, 13), (48, 39)),
        Kind::Step => (s.a, s.style.text_px, s.text) = ((30, 26), 24, i.to_string()),
        Kind::Text | Kind::Callout => {
            (s.kind, s.text) = (Kind::Text, "A".into());
            s.style.text_px = if style.fill.is_some() { 26 } else { 34 };
            s.extent = measure(&s.text, &s.style);
            s.a = ((60 - s.extent.0) / 2, (52 - s.extent.1) / 2);
        }
        _ => {}
    }
    (s, Rect::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_do_not_overlap_and_stay_inside() {
        for dpi in [96, 120, 144, 192] {
            for size in [least(dpi), (px(dpi, 1160), px(dpi, 690)), (px(dpi, 1900), px(dpi, 1000))] {
                for t in TOOLS {
                    let l = start(dpi, size, t.0);
                    let (all, strips) = (l.buttons(), l.strips());
                    for (i, (c, a)) in all.iter().enumerate() {
                        let s = strips[strip_of(*c)];
                        let inside = a.x >= s.x && a.right() <= s.right() && a.y >= s.y && (a.bottom() <= s.bottom() || strip_of(*c) == 2);
                        assert!(!a.is_empty() && inside, "{c:?} of {:?} at {dpi} in {size:?}: {a:?}", t.0);
                        let next = |o: &(Cmd, Rect)| strip_of(o.0) == strip_of(*c) && !a.intersect(&o.1).is_empty();
                        assert!(!all[i + 1..].iter().any(next), "{c:?} at {dpi}");
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_is_lost_in_a_small_window() {
        for t in TOOLS {
            let l = start(96, least(96), t.0);
            let (top, props_left) = l.hidden();
            let shown = l.buttons();
            let has = |c: Cmd| shown.iter().any(|b| b.0 == c) || top.contains(&c) || props_left.contains(&c);
            assert!([Cmd::Undo, Cmd::Save, Cmd::SaveAs, Cmd::Print, Cmd::Done].into_iter().all(has));
            if let Some(k) = t.0.kind() {
                assert!(props(k).iter().all(|p| has(Cmd::Prop(*p))), "{:?}", t.0);
            }
            assert_eq!(props_left.is_empty(), !shown.iter().any(|b| b.0 == Cmd::MoreProps));
            // The last button of the left bar can be reached.
            let end = Look { column: l.column_room(), ..l };
            assert!(end.buttons().iter().filter(|b| strip_of(b.0) == 2).all(|b| b.1.bottom() <= end.strips()[2].bottom()));
        }
    }

    #[test]
    fn every_tool_has_a_place_and_its_own_key() {
        assert_eq!(GROUPS.iter().map(|g| g.2).sum::<usize>(), TOOLS.len());
        for (i, t) in TOOLS.iter().enumerate() {
            assert!(TOOLS[i + 1..].iter().all(|o| o.1 != t.1));
        }
    }

    /// The picture of a strip may only be kept if nothing it shows has changed.
    #[test]
    fn a_strip_is_painted_again_when_it_must() {
        let a = start(96, (1200, 700), Tool::Draw(Kind::Arrow));
        let same = |b: &Look| [0, 1, 2, 3].map(|i| a.part(i) == b.part(i));
        assert_eq!(same(&a), [true; 4]);
        assert_eq!(same(&Look { hint: "x", ..a }), [true, true, true, false]);
        assert_eq!(same(&Look { can: [false; 3], ..a }), [false, true, true, true]);
        assert_eq!(same(&Look { hot: Some(Cmd::Emoji), ..a }), [true, true, false, true]);
        assert_eq!(same(&Look { style: Style { width: 9, ..a.style }, ..a }), [true, false, true, true]);
        assert_eq!(same(&Look { dark: true, ..a }), [false; 4]);
        assert_eq!(same(&Look { tool: Tool::Crop, about: Tool::Crop, ..a }), [true, false, false, true]);
        assert_eq!(same(&Look { client: (1200, 800), ..a }), [true, true, false, false]);
    }
}

//! Sends a finished picture where the settings say. Used by the resident process and by the scrolling child.

use crate::capture::Image;
use crate::clip;
use crate::config::{render_name, Output, Settings};
use crate::saver::{self, Mode, OwnedProcess};
use crate::tabs;
use crate::win::{now, tr};
use windows::core::Result;
use windows::Win32::Foundation::HWND;

/// Clipboard and file are independent: one failing never costs the other.
pub fn deliver(owner: HWND, img: &Image, s: &Settings, notice: &dyn Fn(&str, &str)) {
    // The editor also starts with a copy on the clipboard, so closing it never loses the capture.
    if matches!(s.output, Output::Clipboard | Output::Both | Output::Edit) {
        if let Err(e) = clip::copy(owner, img) {
            notice(
                tr("Không chép được vào clipboard", "Could not copy to the clipboard"),
                &format!("{}\n{}", tr("Chương trình khác đang giữ clipboard.", "Another program is holding the clipboard."), e.message()),
            );
        }
    }
    let started = match s.output {
        Output::Clipboard => return,
        Output::Edit => {
            let number = tabs::number();
            // Short, because this may be the resident process. The child asks again and has more patience.
            if tabs::offer(img.section, img.w, img.h, number, 700) {
                return;
            }
            saver::start(&["--edit", &(img.section.0 as usize).to_string(), &img.w.to_string(), &img.h.to_string(), &number.to_string()], true)
        }
        Output::Ask => save(img, s, Mode::Ask),
        Output::App => save(img, s, Mode::Open),
        Output::File | Output::Both => save(img, s, Mode::Auto),
    };
    if let Err(e) = started {
        notice(tr("Không lưu được ảnh", "Could not save the image"), &e.message());
    }
}

pub fn save(img: &Image, s: &Settings, mode: Mode) -> Result<OwnedProcess> {
    let name = render_name(&s.name, &now());
    saver::spawn(img, &saver::Job { dir: &s.save_dir, name: &name, format: s.format, quality: s.jpeg_quality, mode, language: &s.language, program: &s.open_with })
}

//! Saving to disk in a short-lived child, so image codecs and file dialogs never stay in the resident process.

use crate::capture::Image;
use crate::config::{unique_path, Format};
use crate::win::{tr, wide};
use std::path::{Path, PathBuf};
use windows::core::{w, Error, Interface, Result, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    /// Show the Save As dialog.
    Ask,
    /// Save, then open the picture in a program.
    Open,
    /// Report failure only through the exit code.
    Quiet,
}

impl Mode {
    const ALL: [(Self, &'static str); 4] = [(Self::Auto, "auto"), (Self::Ask, "ask"), (Self::Open, "open"), (Self::Quiet, "quiet")];
}

pub struct Job<'a> {
    pub dir: &'a Path,
    pub name: &'a str,
    pub format: Format,
    pub quality: u32,
    pub mode: Mode,
    pub language: &'a str,
    /// Program for `Mode::Open`; empty lets Windows ask.
    pub program: &'a str,
}

/// Starts the child and returns its process handle. The image must stay alive until this returns.
pub fn spawn(img: &Image, job: &Job) -> Result<OwnedProcess> {
    let mode = Mode::ALL.iter().find(|m| m.0 == job.mode).map_or("auto", |m| m.1);
    start(
        &[
            "--save",
            &(img.section.0 as usize).to_string(),
            &img.w.to_string(),
            &img.h.to_string(),
            job.format.ext(),
            &job.quality.to_string(),
            mode,
            &job.dir.join(job.name).display().to_string(),
            job.language,
            job.program,
        ],
        true,
    )
}

/// Runs this exe again with the given arguments.
pub fn start(args: &[&str], inherit: bool) -> Result<OwnedProcess> {
    let exe = std::env::current_exe().map_err(io)?;
    let mut line = quote(&exe.display().to_string());
    for a in args {
        line.push(' ');
        line += &quote(a);
    }
    let mut line = wide(&line);
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: `line` is a mutable null-terminated buffer; the child inherits only handles marked inheritable.
    unsafe {
        CreateProcessW(None, PWSTR(line.as_mut_ptr()), None, None, inherit, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi)?;
        let _ = CloseHandle(pi.hThread);
        // Lets the child's dialog or the program it opens come to the front.
        let _ = AllowSetForegroundWindow(pi.dwProcessId);
    }
    Ok(OwnedProcess(pi.hProcess))
}

/// Quotes one argument by the rules Windows programs use to split a command line.
fn quote(a: &str) -> String {
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// Child that opens a file, folder or settings page, so shell extensions never load into the resident process.
pub fn open(target: &str) -> i32 {
    i32::from(!shell_open(w!("open"), target, None))
}

fn shell_open(verb: PCWSTR, file: &str, args: Option<&str>) -> bool {
    let (file, args) = (wide(file), args.map(wide));
    let args = args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
    // SAFETY: all strings are null-terminated and outlive the call.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, verb, PCWSTR(file.as_ptr()), args, None, SW_SHOWNORMAL).0 as usize > 32
    }
}

pub struct OwnedProcess(HANDLE);

impl OwnedProcess {
    /// Exit code, or `None` if it is still running after `ms`.
    pub fn wait(&self, ms: u32) -> Option<u32> {
        // SAFETY: owned process handle.
        unsafe {
            if WaitForSingleObject(self.0, ms) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0;
            GetExitCodeProcess(self.0, &mut code).ok().map(|()| code)
        }
    }
}

impl Drop for OwnedProcess {
    fn drop(&mut self) {
        // SAFETY: owned handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Entry point of the child process. Returns the exit code.
pub fn child(args: &[String]) -> i32 {
    crate::win::set_language(args.get(7).map_or("", String::as_str));
    match run(args) {
        Ok(true) => 0,
        Ok(false) => CANCELLED,
        Err(e) => {
            let msg = wide(&format!("{}\n\n{}", tr("Không lưu được ảnh.", "Could not save the image."), e.message()));
            // A test run must not stop at a dialog.
            if args.get(5).is_none_or(|m| m != "quiet") && std::env::var_os("RUSTSTONE_QUIET").is_none() {
                // SAFETY: `msg` is null-terminated.
                unsafe { MessageBoxW(None, PCWSTR(msg.as_ptr()), w!("RustStone"), MB_ICONERROR | MB_SETFOREGROUND) };
            }
            1
        }
    }
}

/// Exit code when the user closed the Save As dialog.
pub const CANCELLED: i32 = 3;

/// `false` when the user cancelled.
fn run(args: &[String]) -> Result<bool> {
    let bad = || Error::new(E_INVALIDARG, "bad arguments");
    let [handle, w, h, format, quality, mode, target, _, program] = args else { return Err(bad()) };
    let num = |s: &String| s.parse::<u32>().map_err(|_| bad());
    let (w, h, quality) = (num(w)?, num(h)?, num(quality)?);
    let section = HANDLE(handle.parse::<usize>().map_err(|_| bad())? as *mut _);
    let mut format = Format::from_ext(format).ok_or_else(bad)?;
    let mode = Mode::ALL.iter().find(|m| m.1 == mode).ok_or_else(bad)?.0;
    let target = PathBuf::from(target);
    let (dir, name) = (target.parent().ok_or_else(bad)?, target.file_name().ok_or_else(bad)?.to_string_lossy());

    let mut reserved = true;
    let path = if mode == Mode::Ask {
        let Some((typed, kind)) = ask_path(dir, &name, format)? else { return Ok(false) };
        if let Some(f) = known_format(&typed) {
            format = f;
            reserved = false;
            typed
        } else {
            // The dialog asked about overwriting the typed name, not the one with our extension added.
            format = kind;
            let name = typed.file_name().ok_or_else(bad)?.to_string_lossy().into_owned();
            reserve(typed.parent().ok_or_else(bad)?, &name, format)?
        }
    } else {
        std::fs::create_dir_all(dir).map_err(io)?;
        reserve(dir, &name, format)?
    };

    // Written beside the target first, so a failure never leaves a broken picture under the final name.
    let tmp = path.with_extension(format!("{}.ruststone-tmp", std::process::id()));
    // SAFETY: the view covers w*h*4 bytes (mapping fails otherwise) and is unmapped after encoding.
    let done = unsafe {
        let bytes = w as usize * h as usize * 4;
        let view = MapViewOfFile(section, FILE_MAP_READ, 0, 0, bytes);
        if view.Value.is_null() {
            Err(Error::from_win32())
        } else {
            let r = encode(std::slice::from_raw_parts(view.Value.cast(), bytes), w, h, format, quality, &tmp);
            let _ = UnmapViewOfFile(view);
            r
        }
    };
    let done = done.and_then(|()| std::fs::rename(&tmp, &path).map_err(io));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
        if reserved {
            // Only the empty placeholder made by `reserve` can be here.
            let _ = std::fs::remove_file(&path);
        }
    }
    done?;
    if mode == Mode::Open {
        let file = path.display().to_string();
        let opened = if program.is_empty() { shell_open(w!("openas"), &file, None) } else { shell_open(w!("open"), program, Some(&quote(&file))) };
        if !opened {
            return Err(Error::new(E_FAIL, format!("{} {program}", tr("Ảnh đã lưu nhưng không mở được bằng", "The picture was saved but could not be opened with"))));
        }
    }
    Ok(true)
}

fn known_format(p: &Path) -> Option<Format> {
    Format::from_ext(&p.extension()?.to_string_lossy())
}

/// Creates an empty file under a free name, so two saves in the same second can never pick the same one.
fn reserve(dir: &Path, name: &str, format: Format) -> Result<PathBuf> {
    loop {
        let path = unique_path(dir, name, format.ext(), Path::exists);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io(e)),
        }
    }
}

fn io(e: std::io::Error) -> Error {
    e.raw_os_error().map_or_else(|| Error::new(E_FAIL, e.to_string()), |c| Error::from_hresult(WIN32_ERROR(c as u32).to_hresult()))
}

/// Shows Save As. Returns the path exactly as confirmed, and the format chosen in the type list.
fn ask_path(dir: &Path, name: &str, format: Format) -> Result<Option<(PathBuf, Format)>> {
    let mut buf = vec![0u16; 32768];
    for (d, s) in buf.iter_mut().zip(name.encode_utf16().take(200)) {
        *d = s;
    }
    let filter: Vec<u16> = "PNG\0*.png\0JPEG\0*.jpg;*.jpeg\0BMP\0*.bmp\0GIF\0*.gif\0TIFF\0*.tif;*.tiff\0\0".encode_utf16().collect();
    let start = wide(&dir.display().to_string());
    let ext = wide(format.ext());
    let index = Format::ALL.iter().position(|(f, _)| *f == format).unwrap_or(0);
    // An always-on-top owner keeps the dialog visible even when Windows does not give this process the focus.
    let (x, y) = crate::win::cursor_pos();
    let work = crate::win::monitor_at(x, y).1;
    // SAFETY: a hidden helper window; it goes away with this short-lived process.
    let owner = unsafe {
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("STATIC"), w!("RustStone"), WS_POPUP, work.x + work.w / 4, work.y + work.h / 4, 1, 1, None, None, crate::win::instance(), None)
    }
    .unwrap_or_default();
    let mut o = OPENFILENAMEW {
        hwndOwner: owner,
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: index as u32 + 1,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: PCWSTR(start.as_ptr()),
        lpstrDefExt: PCWSTR(ext.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY,
        ..Default::default()
    };
    // SAFETY: all buffers outlive the call and are null-terminated.
    unsafe {
        let _ = SetForegroundWindow(owner);
        if !GetSaveFileNameW(&mut o).as_bool() {
            // Zero means the user cancelled.
            return match CommDlgExtendedError().0 {
                0 => Ok(None),
                n => Err(Error::new(E_FAIL, format!("Save dialog error {n:#x}"))),
            };
        }
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
    let kind = Format::ALL.get((o.nFilterIndex as usize).wrapping_sub(1)).map_or(format, |(f, _)| *f);
    Ok(Some((PathBuf::from(String::from_utf16_lossy(&buf[..len])), kind)))
}

/// Encodes 32-bit BGRX pixels with the codecs built into Windows.
pub fn encode(bits: &[u8], w: u32, h: u32, format: Format, quality: u32, path: &Path) -> Result<()> {
    let container: GUID = match format {
        Format::Png => GUID_ContainerFormatPng,
        Format::Jpg => GUID_ContainerFormatJpeg,
        Format::Bmp => GUID_ContainerFormatBmp,
        Format::Gif => GUID_ContainerFormatGif,
        Format::Tif => GUID_ContainerFormatTiff,
    };
    // SAFETY: plain COM calls; every buffer outlives the call that uses it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = f.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(&container, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut bag) = (None, None);
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(|| Error::from(E_FAIL))?;
        if let (Format::Jpg, Some(bag)) = (format, &bag) {
            let mut name = wide("ImageQuality");
            let opt = StructuredStorage::PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
            bag.Write(1, &opt, &windows::core::VARIANT::from(quality as f32 / 100.0))?;
        }
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(w, h)?;
        let src: IWICBitmapSource = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, w * 4, bits)?.cast()?;
        let mut want = if format == Format::Gif { GUID_WICPixelFormat8bppIndexed } else { GUID_WICPixelFormat24bppBGR };
        frame.SetPixelFormat(&mut want)?;
        if format == Format::Gif {
            let pal = f.CreatePalette()?;
            pal.InitializeFromBitmap(&src, 256, false)?;
            let conv = f.CreateFormatConverter()?;
            conv.Initialize(&src, &want, WICBitmapDitherTypeErrorDiffusion, &pal, 0.0, WICBitmapPaletteTypeCustom)?;
            frame.SetPalette(&pal)?;
            frame.WriteSource(&conv, std::ptr::null())?;
        } else {
            frame.WriteSource(&src, std::ptr::null())?;
        }
        frame.Commit()?;
        enc.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn arguments_survive_quoting() {
        assert_eq!(quote("C:\\a b\\"), "\"C:\\a b\\\\\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote(""), "\"\"");
    }
}

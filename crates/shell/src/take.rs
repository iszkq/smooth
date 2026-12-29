//! Dragging something from the stash into another program. Windows runs such a drag in a loop of its
//! own until the button is let go. That happens on another thread, so that ours goes on living and
//! can move the picture: Windows itself draws one only over programs that ask for it.
use crate::jobs::{Link, Msg};
use smooth_platform::util::{cursor, thread};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_MBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

/// What is being dragged.
pub enum Load {
    Files(Vec<String>),
    Text(String),
    Shot(crate::jobs::ShotPayload),
}

/// One of ours is under way, so our own windows do not want it.
pub static OURS: AtomicBool = AtomicBool::new(false);

#[implement(IDropSource)]
struct Source;
impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, esc: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        // With the buttons swapped, these are swapped too.
        if esc.as_bool() || keys.contains(MK_RBUTTON) || keys.contains(MK_MBUTTON) {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Begin, while the button is down. The answer is `Msg::Taken`; `false` if there will be none.
pub fn start(link: &Link, load: Load) -> bool {
    let link = link.clone();
    let ui = unsafe { GetCurrentThreadId() };
    OURS.store(true, Relaxed);
    let eyes = link.clone();
    let run = move || unsafe {
        let ole = OleInitialize(None);
        let me = GetCurrentThreadId();
        // The button went down in one of our windows. Sharing the state of the input with that
        // thread lets this one take over the pointer.
        let shared = AttachThreadInput(me, ui, true).as_bool();
        let done = drag(&load);
        if shared {
            let _ = AttachThreadInput(me, ui, false);
        }
        OURS.store(false, Relaxed);
        link.send(Msg::Taken(done.unwrap_or(false)));
        if ole.is_ok() {
            OleUninitialize();
        }
    };
    let ok = std::thread::Builder::new().name("drag".into()).spawn(run).is_ok();
    if ok {
        thread("pointer", move || watch(&eyes));
    } else {
        OURS.store(false, Relaxed);
    }
    ok
}

/// Tell about the pointer once in every picture on the screen, for as long as something is dragged.
/// The loop of Windows speaks up only over programs that take such things.
fn watch(link: &Link) {
    let mut was = None;
    while OURS.load(Relaxed) {
        if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(Duration::from_millis(8));
        }
        let at = Some(cursor());
        if at != was {
            was = at;
            link.send(Msg::Dragged);
        }
    }
}

unsafe fn drag(load: &Load) -> Result<bool> {
    unsafe {
        let data = match load {
            Load::Files(f) => files(f)?,
            Load::Text(t) => text(t)?,
            Load::Shot(shot) => match shot.preferred_file() {
                Some(p) => files(&[p])?,
                None => {
                    let b = match &shot.png {
                        Some(b) => b.clone(),
                        None => std::sync::Arc::from(smooth_platform::image::encode_png(&shot.pixels)?),
                    };
                    png_file(&shot.name, &b)?
                }
            },
        };
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        if GetAsyncKeyState(button.0 as i32) >= 0 {
            return Ok(false);
        }
        let source: IDropSource = Source.into();
        let mut effect = DROPEFFECT_NONE;
        // Only ever a copy: the picture belongs to the stash, and what was copied stays where it is.
        let r = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        Ok(r == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE)
    }
}

/// The same object Explorer would drag, so that every program knows what to do with it.
unsafe fn files(f: &[String]) -> Result<IDataObject> {
    unsafe {
        // The shell takes no path with slashes the other way round.
        let id = |p: &String| ILCreateFromPathW(&HSTRING::from(p.replace('/', "\\"))) as *const Common::ITEMIDLIST;
        let ids: Vec<_> = f.iter().map(id).filter(|p| !p.is_null()).collect();
        if ids.is_empty() {
            return Err(E_FAIL.into());
        }
        let all = SHCreateShellItemArrayFromIDLists(&ids);
        ids.iter().for_each(|p| ILFree(Some(*p)));
        all?.BindToHandler(None, &BHID_DataObject)
    }
}
unsafe fn text(t: &str) -> Result<IDataObject> {
    unsafe {
        let data: IDataObject = SHCreateDataObject(None, None, None)?;
        let b: Vec<_> = t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        set_bytes(&data, CF_UNICODETEXT.0, -1, &b)?;
        Ok(data)
    }
}

/// Offer an in-memory virtual PNG. Explorer can materialize it at the drop destination;
/// canceling or dropping on an unsupported target never creates a staging file.
unsafe fn png_file(name: &str, png: &[u8]) -> Result<IDataObject> {
    unsafe {
        use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
        let data: IDataObject = SHCreateDataObject(None, None, None)?;
        let mut name_utf16 = [0; 260];
        for (out, c) in name_utf16[..259].iter_mut().zip(name.encode_utf16()) {
            *out = c;
        }
        let size = png.len() as u64;
        let descriptor = FILEGROUPDESCRIPTORW {
            cItems: 1,
            fgd: [FILEDESCRIPTORW { dwFlags: (FD_FILESIZE.0 | FD_UNICODE.0) as u32, nFileSizeHigh: (size >> 32) as u32, nFileSizeLow: size as u32, cFileName: name_utf16, ..Default::default() }],
        };
        let metadata = std::slice::from_raw_parts((&descriptor as *const FILEGROUPDESCRIPTORW).cast(), size_of::<FILEGROUPDESCRIPTORW>());
        set_bytes(&data, RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW) as u16, -1, metadata)?;
        set_bytes(&data, RegisterClipboardFormatW(CFSTR_FILECONTENTS) as u16, 0, png)?;
        set_bytes(&data, RegisterClipboardFormatW(w!("PNG")) as u16, -1, png)?;
        Ok(data)
    }
}

unsafe fn set_bytes(data: &IDataObject, cf: u16, index: i32, b: &[u8]) -> Result<()> {
    unsafe {
        if cf == 0 || b.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return Err(E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(g);
        let format = FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: TYMED_HGLOBAL.0 as u32 };
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: g }, ..Default::default() };
        // The object owns the memory from here on, unless it refuses.
        data.SetData(&format, &medium, true).inspect_err(|_| {
            let _ = GlobalFree(Some(g));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;

    #[test]
    fn virtual_png_has_indexed_contents_without_a_disk_file() {
        unsafe {
            OleInitialize(None).unwrap();
            let bytes = b"test image bytes";
            let data = png_file("Screenshot.png", bytes).unwrap();
            let get = |cf: PCWSTR, lindex| {
                let fmt = FORMATETC { cfFormat: RegisterClipboardFormatW(cf) as u16, dwAspect: DVASPECT_CONTENT.0, lindex, tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
                data.GetData(&fmt).unwrap()
            };
            let mut contents = get(CFSTR_FILECONTENTS, 0);
            let mem = contents.u.hGlobal;
            let p = GlobalLock(mem) as *const u8;
            assert!(!p.is_null());
            assert_eq!(std::slice::from_raw_parts(p, bytes.len()), bytes);
            let _ = GlobalUnlock(mem);
            ReleaseStgMedium(&mut contents);
            let mut descriptor = get(CFSTR_FILEDESCRIPTORW, -1);
            let mem = descriptor.u.hGlobal;
            let p = GlobalLock(mem) as *const FILEGROUPDESCRIPTORW;
            assert!(!p.is_null());
            let d = p.read_unaligned();
            let count = d.cItems;
            let size = d.fgd[0].nFileSizeLow;
            let name = d.fgd[0].cFileName;
            assert_eq!(count, 1);
            assert_eq!(size as usize, bytes.len());
            assert_eq!(String::from_utf16_lossy(&name[.."Screenshot.png".len()]), "Screenshot.png");
            let _ = GlobalUnlock(mem);
            ReleaseStgMedium(&mut descriptor);
            drop(data);
            OleUninitialize();
        }
    }
}

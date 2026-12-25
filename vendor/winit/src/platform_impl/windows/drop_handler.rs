use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::core::{IUnknown, GUID, HRESULT};
use windows_sys::Win32::Foundation::{DV_E_FORMATETC, E_NOINTERFACE, HWND, POINTL, S_OK};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
use windows_sys::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{
    ReleaseStgMedium, CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows_sys::Win32::UI::Shell::DROPFILES;

use tracing::debug;

use crate::platform_impl::platform::definitions::{
    IDataObjectVtbl, IDropTarget, IDropTargetVtbl, IUnknownVtbl,
};
use crate::platform_impl::platform::WindowId;

use crate::event::Event;
use crate::window::WindowId as RootWindowId;

#[repr(C)]
pub struct FileDropHandlerData {
    pub interface: IDropTarget,
    refcount: AtomicUsize,
    window: HWND,
    send_event: Box<dyn Fn(Event<()>)>,
    cursor_effect: u32,
    hovered_is_valid: bool, /* If the currently hovered item is not valid there must not be any
                             * `HoveredFileCancelled` emitted */
}

pub struct FileDropHandler {
    pub data: *mut FileDropHandlerData,
}

#[allow(non_snake_case)]
impl FileDropHandler {
    pub fn new(window: HWND, send_event: Box<dyn Fn(Event<()>)>) -> FileDropHandler {
        let data = Box::new(FileDropHandlerData {
            interface: IDropTarget { lpVtbl: &DROP_TARGET_VTBL as *const IDropTargetVtbl },
            refcount: AtomicUsize::new(1),
            window,
            send_event,
            cursor_effect: DROPEFFECT_NONE,
            hovered_is_valid: false,
        });
        FileDropHandler { data: Box::into_raw(data) }
    }

    // Implement IUnknown
    pub unsafe extern "system" fn QueryInterface(
        _this: *mut IUnknown,
        _riid: *const GUID,
        ppvObject: *mut *mut c_void,
    ) -> HRESULT {
        // This function doesn't appear to be required for an `IDropTarget`.
        // An implementation would be nice however.
        // NTMapp: the panic that stood here cannot unwind into Windows and closed the app.
        unsafe {
            *ppvObject = ptr::null_mut();
        }
        E_NOINTERFACE
    }

    pub unsafe extern "system" fn AddRef(this: *mut IUnknown) -> u32 {
        let drop_handler_data = unsafe { Self::from_interface(this) };
        let count = drop_handler_data.refcount.fetch_add(1, Ordering::Release) + 1;
        count as u32
    }

    pub unsafe extern "system" fn Release(this: *mut IUnknown) -> u32 {
        let drop_handler = unsafe { Self::from_interface(this) };
        let count = drop_handler.refcount.fetch_sub(1, Ordering::Release) - 1;
        if count == 0 {
            // Destroy the underlying data
            drop(unsafe { Box::from_raw(drop_handler as *mut FileDropHandlerData) });
        }
        count as u32
    }

    pub unsafe extern "system" fn DragEnter(
        this: *mut IDropTarget,
        pDataObj: *const IDataObject,
        _grfKeyState: u32,
        _pt: *const POINTL,
        pdwEffect: *mut u32,
    ) -> HRESULT {
        use crate::event::WindowEvent::HoveredFile;
        let drop_handler = unsafe { Self::from_interface(this) };
        // NTMapp: valid with at least one file in it; an empty list was valid as well.
        drop_handler.hovered_is_valid = unsafe {
            Self::iterate_filenames(pDataObj, |filename| {
                drop_handler.send_event(Event::WindowEvent {
                    window_id: RootWindowId(WindowId(drop_handler.window)),
                    event: HoveredFile(filename),
                });
            })
        };
        drop_handler.cursor_effect =
            if drop_handler.hovered_is_valid { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        unsafe {
            *pdwEffect = drop_handler.cursor_effect;
        }

        S_OK
    }

    pub unsafe extern "system" fn DragOver(
        this: *mut IDropTarget,
        _grfKeyState: u32,
        _pt: *const POINTL,
        pdwEffect: *mut u32,
    ) -> HRESULT {
        let drop_handler = unsafe { Self::from_interface(this) };
        unsafe {
            *pdwEffect = drop_handler.cursor_effect;
        }

        S_OK
    }

    pub unsafe extern "system" fn DragLeave(this: *mut IDropTarget) -> HRESULT {
        use crate::event::WindowEvent::HoveredFileCancelled;
        let drop_handler = unsafe { Self::from_interface(this) };
        if drop_handler.hovered_is_valid {
            drop_handler.send_event(Event::WindowEvent {
                window_id: RootWindowId(WindowId(drop_handler.window)),
                event: HoveredFileCancelled,
            });
        }

        S_OK
    }

    pub unsafe extern "system" fn Drop(
        this: *mut IDropTarget,
        pDataObj: *const IDataObject,
        _grfKeyState: u32,
        _pt: *const POINTL,
        pdwEffect: *mut u32,
    ) -> HRESULT {
        use crate::event::WindowEvent::{DroppedFile, HoveredFileCancelled};
        let drop_handler = unsafe { Self::from_interface(this) };
        let dropped = unsafe {
            Self::iterate_filenames(pDataObj, |filename| {
                drop_handler.send_event(Event::WindowEvent {
                    window_id: RootWindowId(WindowId(drop_handler.window)),
                    event: DroppedFile(filename),
                });
            })
        };
        // NTMapp: no `DragLeave` follows a drop, so a hover ends here when its files are gone.
        if drop_handler.hovered_is_valid && !dropped {
            drop_handler.send_event(Event::WindowEvent {
                window_id: RootWindowId(WindowId(drop_handler.window)),
                event: HoveredFileCancelled,
            });
        }
        // NTMapp: the value that comes in is all the source allows, and a source that finds "move"
        // in the answer deletes its files.
        unsafe {
            *pdwEffect = if dropped { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }

        S_OK
    }

    unsafe fn from_interface<'a, InterfaceT>(this: *mut InterfaceT) -> &'a mut FileDropHandlerData {
        unsafe { &mut *(this as *mut _) }
    }

    /// Calls `callback` for every file of `data_obj`, and returns whether there was one.
    unsafe fn iterate_filenames<F>(data_obj: *const IDataObject, callback: F) -> bool
    where
        F: Fn(PathBuf),
    {
        let drop_format = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };

        let mut medium = unsafe { std::mem::zeroed() };
        let get_data_fn = unsafe { (*(*data_obj).cast::<IDataObjectVtbl>()).GetData };
        let get_data_result = unsafe { get_data_fn(data_obj as *mut _, &drop_format, &mut medium) };
        if get_data_result >= 0 {
            // NTMapp: the medium goes back to its owner in this statement, before the first event.
            let filenames = StgMedium(medium).filenames();
            for filename in &filenames {
                callback(filename.into());
            }

            !filenames.is_empty()
        } else if get_data_result == DV_E_FORMATETC {
            // If the dropped item is not a file this error will occur.
            // In this case it is OK to return without taking further action.
            debug!("Error occurred while processing dropped/hovered item: item is not a file.");
            false
        } else {
            debug!("Unexpected error occurred while processing dropped/hovered item.");
            false
        }
    }
}

// NTMapp: after the type of this name in rust-windowing/winit #4571. The memory can belong to the
// program the files come from, which gets it back through `pUnkForRelease`; `DragFinish` freed it
// under that program and closed the app.
/// A medium from `IDataObject::GetData`, released when it goes out of scope.
struct StgMedium(STGMEDIUM);

impl StgMedium {
    /// The files listed in the medium, none if it holds no list that can be read.
    fn filenames(&self) -> Vec<OsString> {
        if self.0.tymed != TYMED_HGLOBAL as u32 {
            return Vec::new();
        }

        // SAFETY: `tymed` names the field that is set. The lock fails for a handle that is not
        // valid, and otherwise keeps `GlobalSize` bytes in place until it is undone.
        unsafe {
            let hglobal = self.0.u.hGlobal;
            let block = GlobalLock(hglobal);
            if block.is_null() {
                return Vec::new();
            }
            let filenames =
                read_drop_files(std::slice::from_raw_parts(block.cast(), GlobalSize(hglobal)));
            GlobalUnlock(hglobal);
            filenames
        }
    }
}

impl Drop for StgMedium {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

// NTMapp: in place of `DragQueryFileW`, which trusts the block to say where the names are and to
// end them. Nothing past the end of the block is read here.
/// The names in a `CF_HDROP` block: a [`DROPFILES`] header, then names that each end in a zero,
/// then one more zero.
fn read_drop_files(block: &[u8]) -> Vec<OsString> {
    if block.len() < std::mem::size_of::<DROPFILES>() {
        return Vec::new();
    }
    // SAFETY: the block is long enough, and every value is valid for the numbers in the header.
    let header = unsafe { ptr::read_unaligned(block.as_ptr().cast::<DROPFILES>()) };
    let Some(names) = block.get(header.pFiles as usize..) else {
        return Vec::new();
    };

    if header.fWide != 0 {
        let units: Vec<u16> =
            names.chunks_exact(2).map(|unit| u16::from_ne_bytes([unit[0], unit[1]])).collect();
        units
            .split(|unit| *unit == 0)
            .take_while(|name| !name.is_empty())
            .map(OsString::from_wide)
            .collect()
    } else {
        names
            .split(|byte| *byte == 0)
            .take_while(|name| !name.is_empty())
            .map(from_system_code_page)
            .collect()
    }
}

fn from_system_code_page(name: &[u8]) -> OsString {
    // A name has at most as many UTF-16 units as it has bytes.
    let mut units = vec![0; name.len()];
    let len = name.len() as i32;
    let written =
        unsafe { MultiByteToWideChar(CP_ACP, 0, name.as_ptr(), len, units.as_mut_ptr(), len) };
    units.truncate(written as usize);
    OsString::from_wide(&units)
}

impl FileDropHandlerData {
    fn send_event(&self, event: Event<()>) {
        (self.send_event)(event);
    }
}

impl Drop for FileDropHandler {
    fn drop(&mut self) {
        unsafe {
            FileDropHandler::Release(self.data as *mut IUnknown);
        }
    }
}

static DROP_TARGET_VTBL: IDropTargetVtbl = IDropTargetVtbl {
    parent: IUnknownVtbl {
        QueryInterface: FileDropHandler::QueryInterface,
        AddRef: FileDropHandler::AddRef,
        Release: FileDropHandler::Release,
    },
    DragEnter: FileDropHandler::DragEnter,
    DragOver: FileDropHandler::DragOver,
    DragLeave: FileDropHandler::DragLeave,
    Drop: FileDropHandler::Drop,
};

// NTMapp: ours, for the changes above. `cargo test -p winit --lib drop_handler` runs them on Windows.
#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::mem::{size_of, transmute};
    use std::rc::Rc;

    use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL, POINT};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GMEM_MOVEABLE};
    use windows_sys::Win32::System::Ole::{DROPEFFECT_LINK, DROPEFFECT_MOVE};

    use super::*;
    use crate::event::WindowEvent;

    /// What a drag from another program is to the handler: an object that lends the memory of its
    /// list, wants it back through `pUnkForRelease`, and frees it itself.
    #[repr(C)]
    struct Source {
        vtbl: &'static SourceVtbl,
        hglobal: Cell<HGLOBAL>,
        lent: Cell<usize>,
        returned: Cell<usize>,
    }

    /// The start of an `IDataObjectVtbl`, as far as the handler and `ReleaseStgMedium` use it.
    #[repr(C)]
    struct SourceVtbl {
        parent: IUnknownVtbl,
        get_data: unsafe extern "system" fn(
            *mut IDataObject,
            *const FORMATETC,
            *mut STGMEDIUM,
        ) -> HRESULT,
    }

    static SOURCE_VTBL: SourceVtbl = SourceVtbl {
        parent: IUnknownVtbl {
            QueryInterface: FileDropHandler::QueryInterface,
            AddRef: Source::add_ref,
            Release: Source::release,
        },
        get_data: Source::get_data,
    };

    impl Source {
        fn new(block: &[u8]) -> Self {
            Self {
                vtbl: &SOURCE_VTBL,
                hglobal: Cell::new(hglobal(block)),
                lent: Cell::new(0),
                returned: Cell::new(0),
            }
        }

        fn as_data_object(&self) -> *const IDataObject {
            (self as *const Self).cast()
        }

        /// Puts another list on a drag that is under way.
        fn replace(&self, block: &[u8]) {
            assert!(unsafe { GlobalFree(self.hglobal.replace(hglobal(block))) }.is_null());
        }

        /// Everything lent has come back, and the memory still holds `block`.
        fn assert_intact(&self, block: &[u8]) {
            assert!(self.lent.get() > 0, "the handler never asked for the files");
            assert_eq!(self.returned.get(), self.lent.get(), "a medium was not released");
            unsafe {
                assert!(GlobalSize(self.hglobal.get()) >= block.len(), "the memory was freed");
                let start = GlobalLock(self.hglobal.get()).cast::<u8>();
                assert_eq!(std::slice::from_raw_parts(start, block.len()), block);
                GlobalUnlock(self.hglobal.get());
            }
        }

        unsafe extern "system" fn add_ref(_this: *mut IUnknown) -> u32 {
            1
        }

        unsafe extern "system" fn release(this: *mut IUnknown) -> u32 {
            let source = unsafe { &*this.cast::<Self>() };
            source.returned.set(source.returned.get() + 1);
            1
        }

        unsafe extern "system" fn get_data(
            this: *mut IDataObject,
            format: *const FORMATETC,
            medium: *mut STGMEDIUM,
        ) -> HRESULT {
            let source = unsafe { &*this.cast::<Self>() };
            unsafe {
                if (*format).cfFormat != CF_HDROP {
                    return DV_E_FORMATETC;
                }
                (*medium).tymed = TYMED_HGLOBAL as u32;
                (*medium).u.hGlobal = source.hglobal.get();
                (*medium).pUnkForRelease = this.cast();
            }
            source.lent.set(source.lent.get() + 1);
            S_OK
        }
    }

    impl Drop for Source {
        fn drop(&mut self) {
            unsafe { GlobalFree(self.hglobal.get()) };
        }
    }

    fn hglobal(block: &[u8]) -> HGLOBAL {
        unsafe {
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, block.len());
            let start = GlobalLock(hglobal).cast::<u8>();
            assert!(!start.is_null());
            ptr::copy_nonoverlapping(block.as_ptr(), start, block.len());
            GlobalUnlock(hglobal);
            hglobal
        }
    }

    /// A `CF_HDROP` block whose names start `offset` bytes from its start.
    fn block(offset: usize, wide: bool, names: &[u8]) -> Vec<u8> {
        let header = DROPFILES {
            pFiles: offset as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: wide.into(),
        };
        let mut block =
            unsafe { transmute::<DROPFILES, [u8; size_of::<DROPFILES>()]>(header) }.to_vec();
        block.extend_from_slice(names);
        block
    }

    fn wide(names: &str) -> Vec<u8> {
        let units: Vec<u8> = names.encode_utf16().flat_map(u16::to_ne_bytes).collect();
        block(size_of::<DROPFILES>(), true, &units)
    }

    /// A handler, and what it sent.
    fn handler() -> (FileDropHandler, Rc<RefCell<Vec<WindowEvent>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let events = sent.clone();
        let handler = FileDropHandler::new(
            0,
            Box::new(move |event| {
                if let Event::WindowEvent { event, .. } = event {
                    events.borrow_mut().push(event);
                }
            }),
        );
        (handler, sent)
    }

    /// The effects the handler answers with when `source` is dragged in and then dropped, after
    /// `between`. The source allows every effect.
    fn drag_and_drop(
        handler: &FileDropHandler,
        source: &Source,
        between: impl FnOnce(),
    ) -> (u32, u32) {
        let target: *mut IDropTarget = handler.data.cast();
        let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        let (mut hover, mut drop) = (allowed, allowed);
        unsafe {
            let data = source.as_data_object();
            assert_eq!(FileDropHandler::DragEnter(target, data, 0, ptr::null(), &mut hover), S_OK);
            between();
            assert_eq!(FileDropHandler::Drop(target, data, 0, ptr::null(), &mut drop), S_OK);
        }
        (hover, drop)
    }

    #[test]
    fn a_drop_leaves_the_memory_and_the_files_to_the_program_they_come_from() {
        let block = wide("D:\\Ảnh cưới\\cô dâu.jpg\0D:\\b.png\0\0");
        let source = Source::new(&block);
        let (handler, sent) = handler();

        let effects = drag_and_drop(&handler, &source, || source.assert_intact(&block));

        source.assert_intact(&block);
        assert_eq!(effects, (DROPEFFECT_COPY, DROPEFFECT_COPY));
        let files = ["D:\\Ảnh cưới\\cô dâu.jpg", "D:\\b.png"].map(PathBuf::from);
        let expected: Vec<_> = (files.iter().cloned().map(WindowEvent::HoveredFile))
            .chain(files.iter().cloned().map(WindowEvent::DroppedFile))
            .collect();
        assert_eq!(*sent.borrow(), expected);
    }

    #[test]
    fn a_list_without_files_is_neither_hovered_nor_dropped() {
        let empty = wide("\0\0");
        let cut = &empty[..6];
        for block in [&empty[..], cut] {
            let source = Source::new(block);
            let (handler, sent) = handler();

            let effects = drag_and_drop(&handler, &source, || ());

            source.assert_intact(block);
            assert_eq!(effects, (DROPEFFECT_NONE, DROPEFFECT_NONE));
            assert_eq!(sent.borrow().len(), 0);
        }
    }

    #[test]
    fn a_hover_whose_files_are_gone_at_the_drop_is_cancelled() {
        let source = Source::new(&wide("C:\\a.png\0\0"));
        let (handler, sent) = handler();

        let effects = drag_and_drop(&handler, &source, || source.replace(&wide("\0\0")));

        assert_eq!(effects, (DROPEFFECT_COPY, DROPEFFECT_NONE));
        let hovered = WindowEvent::HoveredFile("C:\\a.png".into());
        assert_eq!(*sent.borrow(), [hovered, WindowEvent::HoveredFileCancelled]);
    }

    #[test]
    fn an_interface_the_handler_does_not_have_is_refused() {
        let (handler, _) = handler();
        let mut found = ptr::NonNull::dangling().as_ptr();
        let iid = GUID::from_u128(0);

        let result =
            unsafe { FileDropHandler::QueryInterface(handler.data.cast(), &iid, &mut found) };

        assert_eq!(result, E_NOINTERFACE);
        assert!(found.is_null());
    }

    #[test]
    fn names_are_read_up_to_the_end_of_the_block() {
        let header = size_of::<DROPFILES>();
        let (a, b) = ("C:\\a.png", "C:\\b.png");
        for (block, names) in [
            (wide("C:\\a.png\0C:\\b.png\0\0left over"), vec![a, b]),
            (block(header, false, b"C:\\a.png\0C:\\b.png\0\0"), vec![a, b]),
            (block(header + 2, true, b"..C\0:\0\0\0\0"), vec!["C:"]),
            // without an end
            (wide("C:\\a.png\0C:\\b.png"), vec![a, b]),
            (block(header, false, b"C:\\a.png"), vec![a]),
            // without a list
            (Vec::new(), vec![]),
            (wide("")[..header - 1].to_vec(), vec![]),
            (wide(""), vec![]),
            (block(header + 1, true, &[]), vec![]),
            (block(u32::MAX as usize, true, b"C\0:\0\0\0"), vec![]),
        ] {
            assert_eq!(read_drop_files(&block), names, "{block:?}");
        }
    }
}

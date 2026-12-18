//! Apply Writer's CharacterCompressionType to one imported model.
//! The pinned Windows kit exports the view lookup. UNO handles dispatch.

use super::{Document, Library, Lok};
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::{addr_of_mut, null_mut},
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;

type Ptr = *mut c_void;
type Release = unsafe extern "C" fn(Ptr);
type Result<T> = std::result::Result<T, String>;

// typelib_TypeClass from the UNO C ABI.
const SHORT: i32 = 4;
const INTERFACE: i32 = 22;
const GET_MODEL: &[u8] = concat!(
    "?GetCurrentDocument@SfxViewShell@@UEBA?AV?$Reference@",
    "VXModel@frame@star@sun@com@@@uno@star@sun@com@@XZ"
)
.as_bytes();

#[repr(C)]
struct XInterfaceVtable {
    query: Ptr,
    acquire: Release,
    release: Release,
}

/// An owned UNO reference and its matching release function.
struct Owned(Ptr, Release);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) }
    }
}

#[repr(C)]
struct Mapping {
    acquire: Release,
    release: Release,
    map: unsafe extern "C" fn(Ptr, *mut Ptr, Ptr, Ptr),
}

/// Binary UNO's uno_Interface, not a C++ vtable.
#[repr(C)]
struct Interface {
    acquire: Release,
    release: Release,
    dispatch: unsafe extern "C" fn(Ptr, Ptr, Ptr, *mut Ptr, *mut *mut Any),
}

#[repr(C)]
#[derive(Default)]
struct Any {
    ty: Ptr,
    data: Ptr,
    reserved: Ptr,
}

struct Uno {
    string: unsafe extern "C" fn(*mut Ptr, *const c_char),
    free: Release,
    describe: unsafe extern "C" fn(*mut Ptr, Ptr),
    release: Release,
    reference: unsafe extern "C" fn(*mut Ptr, i32, *const c_char),
    unref: Release,
    clear: unsafe extern "C" fn(*mut Any, Option<Release>),
    mapping: unsafe extern "C" fn(*mut Ptr, Ptr, Ptr, Ptr),
}

impl Uno {
    fn bind() -> Result<Self> {
        let loaded = |name: &CStr| {
            let handle = unsafe { GetModuleHandleA(name.as_ptr().cast()) };
            if handle.is_null() {
                return Err(format!("missing {name:?}"));
            }
            Ok(Library {
                handle: handle as isize,
            })
        };
        let sal = loaded(c"sal3.dll")?;
        let cppu = loaded(c"cppu3.dll")?;
        // The loaded kit keeps these UNO runtime libraries alive.
        unsafe {
            Ok(Self {
                string: sal.symbol(b"rtl_uString_newFromAscii")?,
                free: sal.symbol(b"rtl_uString_release")?,
                describe: cppu.symbol(b"typelib_typedescription_getByName")?,
                release: cppu.symbol(b"typelib_typedescription_release")?,
                reference: cppu.symbol(b"typelib_typedescriptionreference_newByAsciiName")?,
                unref: cppu.symbol(b"typelib_typedescriptionreference_release")?,
                clear: cppu.symbol(b"uno_any_destruct")?,
                mapping: cppu.symbol(b"uno_getMappingByName")?,
            })
        }
    }

    fn text(&self, name: &CStr) -> Owned {
        let mut out = null_mut();
        unsafe { (self.string)(&mut out, name.as_ptr()) };
        Owned(out, self.free)
    }

    fn description(&self, name: &CStr) -> Result<Owned> {
        let mut out = null_mut();
        unsafe { (self.describe)(&mut out, self.text(name).0) };
        if out.is_null() {
            return Err(format!("unknown UNO member {name:?}"));
        }
        Ok(Owned(out, self.release))
    }

    fn ty(&self, class: i32, name: &CStr) -> Owned {
        let mut out = null_mut();
        unsafe { (self.reference)(&mut out, class, name.as_ptr()) };
        Owned(out, self.unref)
    }

    unsafe fn interface(ptr: Ptr) -> Result<Owned> {
        if ptr.is_null() {
            return Err("missing UNO interface".into());
        }
        Ok(Owned(ptr, unsafe { (*ptr.cast::<Interface>()).release }))
    }

    fn model(&self, lib: &Library, id: i32) -> Result<Owned> {
        type View = unsafe extern "C" fn(i32) -> Ptr;
        type Model = unsafe extern "C" fn(Ptr, *mut Ptr) -> Ptr;
        let ty = self.description(c"com.sun.star.frame.XModel")?;
        let mut mapping = null_mut();
        // Microsoft C++ to binary UNO. The bridge catches UNO exceptions.
        unsafe {
            let view: View = lib.symbol(b"?getViewOfId@SfxLokHelper@@SAPEAVSfxViewShell@@H@Z")?;
            let model: Model = lib.symbol(GET_MODEL)?;
            let shell = view(id);
            if shell.is_null() {
                return Err("no Writer view".into());
            }
            (self.mapping)(
                &mut mapping,
                self.text(c"mscx").0,
                self.text(c"uno").0,
                null_mut(),
            );
            if mapping.is_null() {
                return Err("no UNO bridge".into());
            }
            let bridge = &*mapping.cast::<Mapping>();
            let _mapping = Owned(mapping, bridge.release);
            // MSVC x64 returns Reference<XModel> through caller-owned storage.
            let mut cpp = null_mut();
            model(shell, &mut cpp);
            if cpp.is_null() {
                return Err("no Writer model".into());
            }
            // XInterface's third virtual method releases the reference.
            let vtable = *cpp.cast::<*const XInterfaceVtable>();
            let cpp = Owned(cpp, (*vtable).release);
            let mut out = null_mut();
            (bridge.map)(mapping, &mut out, cpp.0, ty.0);
            Self::interface(out)
        }
    }

    unsafe fn call(
        &self,
        object: &Owned,
        member: &CStr,
        result: Ptr,
        args: &mut [Ptr],
    ) -> Result<()> {
        let method = self.description(member)?;
        let mut exception = Any::default();
        let mut error = &mut exception as *mut Any;
        unsafe {
            ((*object.0.cast::<Interface>()).dispatch)(
                object.0,
                method.0,
                result,
                args.as_mut_ptr(),
                &mut error,
            );
            if !error.is_null() {
                (self.clear)(error, None);
                return Err(format!("UNO rejected {member:?}"));
            }
        }
        Ok(())
    }

    fn query(&self, object: &Owned, name: &CStr) -> Result<Owned> {
        let mut ty = self.ty(INTERFACE, name);
        let mut answer = Any::default();
        unsafe {
            self.call(
                object,
                c"com.sun.star.uno.XInterface::queryInterface",
                addr_of_mut!(answer).cast(),
                &mut [addr_of_mut!(ty.0).cast()],
            )?;
            // A successful query returns an acquired interface in an Any.
            let mut result = null_mut();
            if answer.ty == ty.0 && !answer.data.is_null() {
                result = *answer.data.cast::<Ptr>();
                if !result.is_null() {
                    ((*result.cast::<Interface>()).acquire)(result)
                }
            }
            (self.clear)(&mut answer, None);
            Self::interface(result)
        }
    }

    fn modified(&self, model: &Owned) -> Result<bool> {
        let mut modified = 0u8;
        unsafe {
            self.call(
                model,
                c"com.sun.star.util.XModifiable::isModified",
                addr_of_mut!(modified).cast(),
                &mut [],
            )?;
        }
        Ok(modified != 0)
    }
}

impl Lok {
    pub(crate) fn docx_compression(&self, doc: &Document, mut mode: i16) -> Result<()> {
        let uno = Uno::bind()?;
        let model = uno.model(&self._lib, doc.view)?;
        let factory = uno.query(&model, c"com.sun.star.lang.XMultiServiceFactory")?;
        let mut service = uno.text(c"com.sun.star.document.Settings");
        let mut out: Ptr = null_mut();
        unsafe {
            uno.call(
                &factory,
                c"com.sun.star.lang.XMultiServiceFactory::createInstance",
                addr_of_mut!(out).cast(),
                &mut [addr_of_mut!(service.0).cast()],
            )?;
            let settings = Uno::interface(out)?;
            let properties = uno.query(&settings, c"com.sun.star.beans.XPropertySet")?;
            let state = uno.query(&model, c"com.sun.star.util.XModifiable")?;
            let was_modified = uno.modified(&state)?;
            let mut name = uno.text(c"CharacterCompressionType");
            let short = uno.ty(SHORT, c"short");
            let mut value = Any {
                ty: short.0,
                data: addr_of_mut!(mode).cast(),
                reserved: null_mut(),
            };
            uno.call(
                &properties,
                c"com.sun.star.beans.XPropertySet::setPropertyValue",
                null_mut(),
                &mut [addr_of_mut!(name.0).cast(), addr_of_mut!(value).cast()],
            )?;
            // Import runs before the view accepts edits.
            if !was_modified && uno.modified(&state)? {
                let mut clean = 0u8;
                uno.call(
                    &state,
                    c"com.sun.star.util.XModifiable::setModified",
                    null_mut(),
                    &mut [addr_of_mut!(clean).cast()],
                )?;
            }
            Ok(())
        }
    }
}

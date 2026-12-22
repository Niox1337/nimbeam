use super::{CredentialError as Error, DEEPSEEK_VARIABLE, KEY_SERVICE, KeyAction};
use libloading::Library;
use std::{
    ffi::{CString, c_char, c_int, c_void},
    ptr::null_mut,
    sync::OnceLock,
};

type Ptr = *mut c_void;
type Text = *const c_char;
type Release = unsafe extern "C" fn(Ptr);
type Failure = *mut *mut GError;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: Text,
}

#[repr(C)]
struct List {
    data: Ptr,
    next: *mut List,
    prev: *mut List,
}

struct Api {
    schema_new: unsafe extern "C" fn(Text, c_int, ...) -> Ptr,
    schema_unref: Release,
    attributes_build: unsafe extern "C" fn(Ptr, ...) -> Ptr,
    hash_table_unref: Release,
    value_new: unsafe extern "C" fn(Text, isize, Text) -> Ptr,
    value_unref: Release,
    value_get: unsafe extern "C" fn(Ptr, *mut usize) -> Text,
    store: unsafe extern "C" fn(Ptr, Ptr, Ptr, Text, Text, Ptr, Ptr, Failure) -> c_int,
    search: unsafe extern "C" fn(Ptr, Ptr, Ptr, c_int, Ptr, Failure) -> *mut List,
    locked: unsafe extern "C" fn(Ptr) -> c_int,
    delete: unsafe extern "C" fn(Ptr, Ptr, Failure) -> c_int,
    secret: unsafe extern "C" fn(Ptr) -> Ptr,
    quark: unsafe extern "C" fn() -> u32,
    error_free: unsafe extern "C" fn(*mut GError),
    list_free: unsafe extern "C" fn(*mut List, Release),
    object_unref: Release,
    _library: Library,
}

impl Api {
    fn load() -> Option<Self> {
        // SAFETY: Each signature follows the libsecret and GLib ABI and the library stays loaded.
        unsafe {
            let lib = Library::new("libsecret-1.so.0").ok()?;
            Some(Self {
                schema_new: *lib.get(b"secret_schema_new").ok()?,
                schema_unref: *lib.get(b"secret_schema_unref").ok()?,
                attributes_build: *lib.get(b"secret_attributes_build").ok()?,
                hash_table_unref: *lib.get(b"g_hash_table_unref").ok()?,
                value_new: *lib.get(b"secret_value_new").ok()?,
                value_unref: *lib.get(b"secret_value_unref").ok()?,
                value_get: *lib.get(b"secret_value_get").ok()?,
                store: *lib.get(b"secret_service_store_sync").ok()?,
                search: *lib.get(b"secret_service_search_sync").ok()?,
                locked: *lib.get(b"secret_item_get_locked").ok()?,
                delete: *lib.get(b"secret_item_delete_sync").ok()?,
                secret: *lib.get(b"secret_item_get_secret").ok()?,
                quark: *lib.get(b"secret_error_get_quark").ok()?,
                error_free: *lib.get(b"g_error_free").ok()?,
                list_free: *lib.get(b"g_list_free_full").ok()?,
                object_unref: *lib.get(b"g_object_unref").ok()?,
                _library: lib,
            })
        }
    }

    fn read_or_delete(
        &self,
        schema: Ptr,
        attrs: Ptr,
        remove: bool,
        error: Failure,
    ) -> Result<Vec<u8>, Error> {
        const SEARCH_UNLOCK: i32 = 4;
        const SEARCH_LOAD_SECRETS: i32 = 8;
        let flags = SEARCH_UNLOCK | if remove { 0 } else { SEARCH_LOAD_SECRETS };
        // SAFETY: The search borrows the schema and attributes and returns an owned list of items.
        let items = unsafe { (self.search)(null_mut(), schema, attrs, flags, null_mut(), error) };
        if items.is_null() {
            return Err(Error::NotFound);
        }
        // SAFETY: The first item stays alive until the list and its references are released.
        let result = unsafe {
            let item = (*items).data;
            if (self.locked)(item) != 0 {
                Err(Error::AccessDenied)
            } else if !remove {
                self.read(item)
            } else if (self.delete)(item, null_mut(), error) != 0 {
                Ok(Vec::new())
            } else {
                Err(Error::AccessDenied)
            }
        };
        // SAFETY: The list owns one reference per item.
        unsafe { (self.list_free)(items, self.object_unref) }
        result
    }

    fn read(&self, item: Ptr) -> Result<Vec<u8>, Error> {
        // SAFETY: The item is live for the call and the returned secret has its own reference.
        let value = unsafe { (self.secret)(item) };
        if value.is_null() {
            return Err(Error::Failed);
        }
        let mut size = 0;
        // SAFETY: The byte range returned by libsecret remains valid until value_unref.
        unsafe {
            let bytes = (self.value_get)(value, &mut size);
            let result = if bytes.is_null() || size == 0 || size > 4096 {
                Err(Error::InvalidSecret)
            } else {
                Ok(std::slice::from_raw_parts(bytes.cast(), size).to_vec())
            };
            (self.value_unref)(value);
            result
        }
    }

    fn save(
        &self,
        schema: Ptr,
        attrs: Ptr,
        name: Text,
        bytes: &[u8],
        error: Failure,
    ) -> Result<Vec<u8>, Error> {
        // SAFETY: The explicit length covers the validated token and libsecret copies the bytes.
        let value = unsafe {
            (self.value_new)(
                bytes.as_ptr().cast(),
                bytes.len() as isize,
                c"text/plain".as_ptr(),
            )
        };
        if value.is_null() {
            return Err(Error::Failed);
        }
        // SAFETY: The synchronous store borrows all arguments before the secret is released.
        let status = unsafe {
            let ok = (self.store)(
                null_mut(),
                schema,
                attrs,
                c"default".as_ptr(),
                name,
                value,
                null_mut(),
                error,
            );
            (self.value_unref)(value);
            ok
        };
        if status != 0 {
            Ok(Vec::new())
        } else {
            Err(Error::AccessDenied)
        }
    }
}

pub(super) fn native_access(action: KeyAction, bytes: &[u8]) -> Result<Vec<u8>, Error> {
    static LIB: OnceLock<Option<Api>> = OnceLock::new();
    let api = LIB
        .get_or_init(Api::load)
        .as_ref()
        .ok_or(Error::Unsupported)?;
    let service = CString::new(KEY_SERVICE).map_err(|_| Error::InvalidKey)?;
    let account = CString::new(DEEPSEEK_VARIABLE).map_err(|_| Error::InvalidKey)?;
    let field = c"account".as_ptr();
    let mut error = null_mut();
    // SAFETY: Both variadic argument lists end in null and the attribute type is string.
    let (schema, attrs) = unsafe {
        let schema = (api.schema_new)(
            service.as_ptr(),
            0,
            field,
            0_i32,
            std::ptr::null::<c_char>(),
        );
        if schema.is_null() {
            return Err(Error::Failed);
        }
        (
            schema,
            (api.attributes_build)(schema, field, account.as_ptr(), std::ptr::null::<c_char>()),
        )
    };
    let result = if attrs.is_null() {
        Err(Error::Failed)
    } else if action == KeyAction::Save {
        api.save(schema, attrs, account.as_ptr(), bytes, &mut error)
    } else {
        api.read_or_delete(schema, attrs, action == KeyAction::Delete, &mut error)
    };
    // SAFETY: All references are owned here and the optional error comes from the synchronous call.
    unsafe {
        if !attrs.is_null() {
            (api.hash_table_unref)(attrs);
        }
        (api.schema_unref)(schema);
        if !error.is_null() {
            let locked = (*error).domain == (api.quark)() && (*error).code == 2;
            (api.error_free)(error);
            return Err(if locked {
                Error::AccessDenied
            } else {
                Error::Failed
            });
        }
    }
    result
}

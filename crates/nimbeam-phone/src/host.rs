//! What the app needs from the system of the phone.

type Photos = Vec<(Vec<u8>, Vec<u8>)>;

#[cfg(any(target_os = "ios", target_os = "android"))]
mod picker {
    use std::sync::Mutex;
    static RESULTS: Mutex<(Option<cpui::Waker>, super::Photos)> = Mutex::new((None, Vec::new()));
    pub fn begin(waker: cpui::Waker) {
        *RESULTS.lock().unwrap() = (Some(waker), Vec::new());
    }
    pub fn add(photo: (Vec<u8>, Vec<u8>)) {
        RESULTS.lock().unwrap().1.push(photo)
    }
    pub fn finish() {
        if let Some(w) = RESULTS.lock().unwrap().0.take() {
            w.wake()
        }
    }
    pub fn take() -> Option<super::Photos> {
        let mut results = RESULTS.lock().unwrap();
        results.0.is_none().then(|| std::mem::take(&mut results.1))
    }
}
pub trait Host {
    fn picker(&self) -> bool {
        false
    }
    fn pick(&self, _count: usize, _waker: cpui::Waker) -> bool {
        false
    }
    fn photos(&self) -> Option<Photos> {
        None
    }
    #[cfg(not(target_os = "ios"))]
    fn reduced(&self) -> bool {
        false
    }
    fn name(&self) -> String;
    fn kind(&self) -> &'static str;
    /// Opens an address of the web in the browser.
    fn open(&self, address: &str);
    /// The link that opened the app, once.
    fn link(&self) -> Option<String>;
    /// Whether the back gesture has a page to go back to.
    fn deep(&self, on: bool);
}

#[cfg(target_os = "android")]
pub use android::Android;
#[cfg(target_os = "android")]
mod android {
    use jni::{
        Env, JValue, JavaVM, jni_sig, jni_str,
        objects::{JObject, JString},
    };

    pub struct Android(cpui::AndroidApp);

    impl Android {
        pub fn new(app: &cpui::AndroidApp) -> Self {
            Self(app.clone())
        }

        /// Runs `f` with the activity. A Java exception ends it and is cleared.
        fn with<R>(
            &self,
            f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<R>,
        ) -> Option<R> {
            // SAFETY: The machine lives as long as the process.
            let vm = unsafe { JavaVM::from_raw(self.0.vm_as_ptr().cast()) };
            let run = |env: &mut Env<'_>| {
                // SAFETY: The reference is global and the app keeps it.
                let activity = unsafe { JObject::from_raw(env, self.0.activity_as_ptr().cast()) };
                let done = f(env, &activity);
                if done.is_err() {
                    env.exception_clear()
                }
                let _ = activity.into_raw();
                done
            };
            vm.attach_current_thread(run).ok()
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_nimbeam_phone_MainActivity_photo<'a>(
        mut env: jni::EnvUnowned<'a>,
        _this: JObject<'a>,
        jpg: jni::objects::JByteArray<'a>,
        png: jni::objects::JByteArray<'a>,
    ) {
        if jpg.is_null() {
            super::picker::finish();
            return;
        }
        env.with_env(|env| -> jni::errors::Result<()> {
            super::picker::add((env.convert_byte_array(jpg)?, env.convert_byte_array(png)?));
            Ok(())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
    }

    impl super::Host for Android {
        fn picker(&self) -> bool {
            true
        }
        fn reduced(&self) -> bool {
            self.with(|env, _| {
                env.call_static_method(
                    jni_str!("android/animation/ValueAnimator"),
                    jni_str!("areAnimatorsEnabled"),
                    jni_sig!("()Z"),
                    &[],
                )?
                .z()
            }) == Some(false)
        }
        fn pick(&self, count: usize, waker: cpui::Waker) -> bool {
            super::picker::begin(waker);
            self.with(|env, activity| {
                env.call_method(
                    activity,
                    jni_str!("pick"),
                    jni_sig!("(I)V"),
                    &[JValue::Int(count as i32)],
                )?;
                Ok(())
            })
            .is_some()
        }
        fn photos(&self) -> Option<super::Photos> {
            super::picker::take()
        }
        fn name(&self) -> String {
            let mut name = [0u8; libc::PROP_VALUE_MAX as usize];
            // SAFETY: The buffer has the size that the call may fill.
            let n = unsafe {
                libc::__system_property_get(c"ro.product.model".as_ptr(), name.as_mut_ptr().cast())
            };
            match n {
                1.. => String::from_utf8_lossy(&name[..n as usize]).into_owned(),
                _ => "Android".into(),
            }
        }

        fn kind(&self) -> &'static str {
            "android"
        }

        fn open(&self, address: &str) {
            self.with(|env, activity| {
                let address = JObject::from(env.new_string(address)?);
                let (name, form) = (jni_str!("open"), jni_sig!("(Ljava/lang/String;)V"));
                env.call_method(activity, name, form, &[JValue::Object(&address)])?;
                Ok(())
            });
        }

        fn link(&self) -> Option<String> {
            self.with(|env, activity| {
                let (name, form) = (jni_str!("takeLink"), jni_sig!("()Ljava/lang/String;"));
                let link = env.call_method(activity, name, form, &[])?.l()?;
                if link.is_null() {
                    return Ok(None);
                }
                let link = env.cast_local::<JString>(link)?;
                Ok(Some(link.try_to_string(env)?))
            })?
        }

        fn deep(&self, on: bool) {
            self.with(|env, activity| {
                let on = [JValue::Bool(on)];
                env.call_method(activity, jni_str!("setDeep"), jni_sig!("(Z)V"), &on)?;
                Ok(())
            });
        }
    }
}

#[cfg(target_os = "ios")]
pub use apple::Apple;
#[cfg(target_os = "ios")]
pub mod apple {
    use std::{
        ffi::{CStr, CString, c_char, c_void},
        io,
        path::Path,
        sync::OnceLock,
    };

    #[repr(C)]
    pub struct Display {
        pub keyboard: f32,
        pub height: f32,
        scale: f32,
        dark: bool,
        reduce_motion: bool,
        pub resumed: bool,
        pub swipe: bool,
    }

    static WAKER: OnceLock<cpui::Waker> = OnceLock::new();

    #[unsafe(no_mangle)]
    extern "C" fn nimbeam_wake() {
        if let Some(waker) = WAKER.get() {
            waker.wake()
        }
    }

    pub fn display(ui: &mut cpui::Ui<'_>, colors: &nimbeam_link::Colors) -> Display {
        WAKER.get_or_init(|| ui.waker());
        // SAFETY: UIKit is used on the interface thread.
        let mut display = unsafe {
            nimbeam_dress(match colors.always_dark {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            });
            nimbeam_display()
        };
        display.keyboard /= ui.zoom();
        display.height /= ui.zoom();
        let mut theme = crate::view::theme(display.dark, colors);
        if display.reduce_motion {
            theme.motion = 0.;
        }
        ui.set_theme(theme);
        ui.set_text_scale(cpui::TextScale::Fixed(display.scale));
        display
    }

    pub fn save(file: &Path, data: &[u8]) -> io::Result<()> {
        let file = CString::new(file.as_os_str().as_encoded_bytes())?;
        // SAFETY: The path and bytes live until the synchronous write returns.
        if unsafe { nimbeam_save(file.as_ptr(), data.as_ptr(), data.len()) } {
            Ok(())
        } else {
            Err(io::Error::other("Could not save the computer"))
        }
    }

    unsafe extern "C" {
        fn nimbeam_display() -> Display;
        /// Follows the system with 0, is light with 1 and dark with 2.
        fn nimbeam_dress(style: isize);
        fn nimbeam_pick(count: usize);
        fn nimbeam_deep(on: bool);
        fn nimbeam_pad() -> bool;
        fn nimbeam_save(path: *const c_char, data: *const u8, length: usize) -> bool;
        fn nimbeam_open(address: *const c_char);
        /// Returns the link, which the caller frees, or null.
        fn nimbeam_link() -> *mut c_char;
        fn free(text: *mut c_void);
    }

    pub struct Apple;

    #[unsafe(no_mangle)]
    extern "C" fn nimbeam_photo(jpg: *const u8, n: usize, png: *const u8, m: usize) {
        if jpg.is_null() {
            return super::picker::finish();
        }
        // SAFETY: Both NSData objects live until the callback returns.
        unsafe {
            super::picker::add((
                std::slice::from_raw_parts(jpg, n).to_vec(),
                std::slice::from_raw_parts(png, m).to_vec(),
            ))
        }
    }
    impl super::Host for Apple {
        fn picker(&self) -> bool {
            true
        }
        fn pick(&self, count: usize, waker: cpui::Waker) -> bool {
            super::picker::begin(waker);
            // SAFETY: UIKit presents the picker on the interface thread.
            unsafe { nimbeam_pick(count) }
            true
        }
        fn photos(&self) -> Option<super::Photos> {
            super::picker::take()
        }
        fn name(&self) -> String {
            // SAFETY: The connection starts on the interface thread.
            if unsafe { nimbeam_pad() } {
                "iPad"
            } else {
                "iPhone"
            }
            .into()
        }

        fn kind(&self) -> &'static str {
            "ios"
        }

        fn open(&self, address: &str) {
            if let Ok(address) = CString::new(address) {
                // SAFETY: The text ends with a zero and is copied by the call.
                unsafe { nimbeam_open(address.as_ptr()) }
            }
        }

        fn link(&self) -> Option<String> {
            // SAFETY: The text is read before it is freed, and freed once.
            unsafe {
                let text = nimbeam_link();
                if text.is_null() {
                    return None;
                }
                let link = CStr::from_ptr(text).to_str().ok().map(String::from);
                free(text.cast());
                link
            }
        }

        fn deep(&self, on: bool) {
            // SAFETY: The gesture is updated on the interface thread.
            unsafe { nimbeam_deep(on) }
        }
    }
}

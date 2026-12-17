use al_suraa_core::Media;
use jni::{
    errors::Result,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::jobject,
    JavaVM,
};
use std::sync::Arc;

const INSTANT: &str = "com.mm3.alsuraa.rust.InstantShare";
#[derive(Clone)]
pub struct Android(Arc<Parts>);
struct Parts {
    vm: JavaVM,
    activity: GlobalRef,
}

impl Android {
    pub fn new(app: &slint::android::AndroidApp) -> Result<Self> {
        // The AndroidApp owns these references. Retain the Activity using a JNI GlobalRef.
        let (vm, activity) = unsafe {
            (
                JavaVM::from_raw(app.vm_as_ptr().cast())?,
                JObject::from_raw(app.activity_as_ptr() as jobject),
            )
        };
        let global = vm.attach_current_thread()?.new_global_ref(activity)?;
        Ok(Self(Arc::new(Parts {
            vm,
            activity: global,
        })))
    }

    pub fn incoming(&self) -> Result<(String, bool)> {
        let mut env = self.0.vm.attach_current_thread()?;
        let activity = self.0.activity.as_obj();
        let intent = env
            .call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?
            .l()?;
        if intent.is_null() {
            return Ok((String::new(), false));
        }
        let comp = env
            .call_method(
                &intent,
                "getComponent",
                "()Landroid/content/ComponentName;",
                &[],
            )?
            .l()?;
        let instant = !comp.is_null() && {
            let class = env
                .call_method(&comp, "getClassName", "()Ljava/lang/String;", &[])?
                .l()?;
            let class = JString::from(class);
            let s: String = env.get_string(&class)?.into();
            s == INSTANT
        };
        let name = env.new_string("android.intent.extra.TEXT")?;
        let cs = env
            .call_method(
                &intent,
                "getCharSequenceExtra",
                "(Ljava/lang/String;)Ljava/lang/CharSequence;",
                &[JValue::Object(name.as_ref())],
            )?
            .l()?;
        let mut text = String::new();
        if !cs.is_null() {
            let content = env
                .call_method(&cs, "toString", "()Ljava/lang/String;", &[])?
                .l()?;
            let string = JString::from(content);
            text = env.get_string(&string)?.into();
        }
        let clip = env
            .call_method(&intent, "getClipData", "()Landroid/content/ClipData;", &[])?
            .l()?;
        if !clip.is_null() {
            let n = env
                .call_method(&clip, "getItemCount", "()I", &[])?
                .i()?
                .clamp(0, 20);
            for i in 0..n {
                let item = env
                    .call_method(
                        &clip,
                        "getItemAt",
                        "(I)Landroid/content/ClipData$Item;",
                        &[JValue::Int(i)],
                    )?
                    .l()?;
                let cs = env
                    .call_method(&item, "getText", "()Ljava/lang/CharSequence;", &[])?
                    .l()?;
                if cs.is_null() {
                    continue;
                }
                let jstr = JString::from(
                    env.call_method(&cs, "toString", "()Ljava/lang/String;", &[])?
                        .l()?,
                );
                let value: String = env.get_string(&jstr)?.into();
                text.push('\n');
                text.push_str(&value);
            }
        }
        if text.trim().is_empty() && !instant {
            let key = env.new_string("android.intent.extra.STREAM")?;
            let stream_uri = env
                .call_method(
                    &intent,
                    "getParcelableExtra",
                    "(Ljava/lang/String;)Landroid/os/Parcelable;",
                    &[JValue::Object(key.as_ref())],
                )?
                .l()?;
            if !stream_uri.is_null() && env.is_instance_of(&stream_uri, "android/net/Uri")? {
                let scheme = JString::from(
                    env.call_method(&stream_uri, "getScheme", "()Ljava/lang/String;", &[])?
                        .l()?,
                );
                if !scheme.is_null() && String::from(env.get_string(&scheme)?) == "content" {
                    let resolver = env
                        .call_method(
                            activity,
                            "getContentResolver",
                            "()Landroid/content/ContentResolver;",
                            &[],
                        )?
                        .l()?;
                    let stream = env
                        .call_method(
                            &resolver,
                            "openInputStream",
                            "(Landroid/net/Uri;)Ljava/io/InputStream;",
                            &[JValue::Object(&stream_uri)],
                        )?
                        .l()?;
                    if !stream.is_null() {
                        let array = env.new_byte_array(8192)?;
                        let mut bytes = Vec::new();
                        let mut data = [0i8; 8192];
                        loop {
                            let len = env
                                .call_method(
                                    &stream,
                                    "read",
                                    "([B)I",
                                    &[JValue::Object(array.as_ref())],
                                )?
                                .i()?;
                            if len <= 0 {
                                break;
                            }
                            env.get_byte_array_region(&array, 0, &mut data[..len as usize])?;
                            bytes.extend(data[..len as usize].iter().map(|v| *v as u8));
                            if bytes.len() > 1_000_000 {
                                bytes.clear();
                                break;
                            }
                        }
                        env.call_method(&stream, "close", "()V", &[])?;
                        if let Ok(file) = String::from_utf8(bytes) {
                            if !al_suraa_core::session::Session::from_netscape(&file).is_empty() {
                                text = file;
                            }
                        }
                    }
                }
            }
        }
        Ok((text, instant))
    }

    fn with_component<T>(
        &self,
        f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>, &JObject<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut env = self.0.vm.attach_current_thread()?;
        let activity = self.0.activity.as_obj();
        let mgr = env
            .call_method(
                activity,
                "getPackageManager",
                "()Landroid/content/pm/PackageManager;",
                &[],
            )?
            .l()?;
        let name = env.new_string(INSTANT)?;
        let comp = env.new_object(
            "android/content/ComponentName",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(activity), JValue::Object(name.as_ref())],
        )?;
        f(&mut env, &mgr, &comp)
    }

    pub fn set_instant(&self, enabled: bool) -> Result<()> {
        self.with_component(|env, mgr, component| {
            // COMPONENT_ENABLED_STATE_ENABLED / DISABLED + DONT_KILL_APP
            env.call_method(
                mgr,
                "setComponentEnabledSetting",
                "(Landroid/content/ComponentName;II)V",
                &[
                    JValue::Object(component),
                    JValue::Int(if enabled { 1 } else { 2 }),
                    JValue::Int(1),
                ],
            )?;
            Ok(())
        })
    }

    pub fn instant_enabled(&self) -> Result<bool> {
        self.with_component(|env, mgr, component| {
            Ok(env
                .call_method(
                    mgr,
                    "getComponentEnabledSetting",
                    "(Landroid/content/ComponentName;)I",
                    &[JValue::Object(component)],
                )?
                .i()?
                == 1)
        })
    }

    pub fn enqueue(&self, media: &Media) -> Result<i64> {
        let mut env = self.0.vm.attach_current_thread()?;
        let activity = self.0.activity.as_obj();
        let service = env.new_string("download")?;
        let manager = env
            .call_method(
                activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(service.as_ref())],
            )?
            .l()?;
        let url = env.new_string(media.url.as_str())?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(url.as_ref())],
            )?
            .l()?;
        let request = env.new_object(
            "android/app/DownloadManager$Request",
            "(Landroid/net/Uri;)V",
            &[JValue::Object(&uri)],
        )?;
        let raw = media
            .url
            .path_segments()
            .and_then(|mut s| s.next_back())
            .unwrap_or("media");
        let title: String = raw
            .split('.')
            .next()
            .unwrap_or("media")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(40)
            .collect();
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let file = env.new_string(format!(
            "{}-{}.{}",
            if title.is_empty() { "media" } else { &title },
            n,
            media.extension
        ))?;
        let directory = env.new_string("Download")?;
        const REQUEST: &str = "Landroid/app/DownloadManager$Request;";
        env.call_method(
            &request,
            "setTitle",
            &format!("(Ljava/lang/CharSequence;){REQUEST}"),
            &[JValue::Object(file.as_ref())],
        )?;
        env.call_method(
            &request,
            "setDestinationInExternalPublicDir",
            &format!("(Ljava/lang/String;Ljava/lang/String;){REQUEST}"),
            &[
                JValue::Object(directory.as_ref()),
                JValue::Object(file.as_ref()),
            ],
        )?;
        env.call_method(
            &request,
            "setNotificationVisibility",
            &format!("(I){REQUEST}"),
            &[JValue::Int(1)],
        )?;
        env.call_method(
            manager,
            "enqueue",
            &format!("({REQUEST})J"),
            &[JValue::Object(&request)],
        )?
        .j()
    }

    /// Android 10+ MediaStore download item, visible only after the Rust stream completes.
    pub fn save_media(
        &self,
        ext: &str,
        mime: &str,
        mut input: impl std::io::Read,
    ) -> std::result::Result<(), ()> {
        let mut env = self.0.vm.attach_current_thread().map_err(|_| ())?;
        let activity = self.0.activity.as_obj();
        let resolver = env
            .call_method(
                activity,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|_| ())?;
        let values = env
            .new_object("android/content/ContentValues", "()V", &[])
            .map_err(|_| ())?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for (name, v) in [
            ("_display_name", format!("Al-Suraa-{now}.{ext}")),
            ("mime_type", mime.to_owned()),
            ("relative_path", "Download/Al-Suraa/".into()),
        ] {
            let k = env.new_string(name).map_err(|_| ())?;
            let v = env.new_string(v).map_err(|_| ())?;
            env.call_method(
                &values,
                "put",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(k.as_ref()), JValue::Object(v.as_ref())],
            )
            .map_err(|_| ())?;
        }
        let pending = env.new_string("is_pending").map_err(|_| ())?;
        let one = env
            .new_object("java/lang/Integer", "(I)V", &[JValue::Int(1)])
            .map_err(|_| ())?;
        env.call_method(
            &values,
            "put",
            "(Ljava/lang/String;Ljava/lang/Integer;)V",
            &[JValue::Object(pending.as_ref()), JValue::Object(&one)],
        )
        .map_err(|_| ())?;
        let volume = env.new_string("external_primary").map_err(|_| ())?;
        let base = env
            .call_static_method(
                "android/provider/MediaStore$Downloads",
                "getContentUri",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(volume.as_ref())],
            )
            .and_then(|v| v.l())
            .map_err(|_| ())?;
        let uri = env
            .call_method(
                &resolver,
                "insert",
                "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
                &[JValue::Object(&base), JValue::Object(&values)],
            )
            .and_then(|v| v.l())
            .map_err(|_| ())?;
        if uri.is_null() {
            return Err(());
        }
        let result = (|| -> std::result::Result<(), ()> {
            let stream = env
                .call_method(
                    &resolver,
                    "openOutputStream",
                    "(Landroid/net/Uri;)Ljava/io/OutputStream;",
                    &[JValue::Object(&uri)],
                )
                .and_then(|v| v.l())
                .map_err(|_| ())?;
            if stream.is_null() {
                return Err(());
            }
            const SIZE: usize = 65_536;
            let array = env.new_byte_array(SIZE as i32).map_err(|_| ())?;
            let mut buffer = [0u8; SIZE];
            let mut java_bytes = [0i8; SIZE];
            let mut total = 0u64;
            let written = (|| -> std::result::Result<(), ()> {
                loop {
                    let n = input.read(&mut buffer).map_err(|_| ())?;
                    if n == 0 {
                        break;
                    }
                    total += n as u64;
                    if total > 2_000_000_000 {
                        return Err(());
                    }
                    for (to, from) in java_bytes[..n].iter_mut().zip(buffer[..n].iter()) {
                        *to = *from as i8;
                    }
                    env.set_byte_array_region(&array, 0, &java_bytes[..n])
                        .map_err(|_| ())?;
                    env.call_method(
                        &stream,
                        "write",
                        "([BII)V",
                        &[
                            JValue::Object(array.as_ref()),
                            JValue::Int(0),
                            JValue::Int(n as i32),
                        ],
                    )
                    .map_err(|_| ())?;
                }
                if total == 0 {
                    return Err(());
                }
                Ok(())
            })();
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            let close = env
                .call_method(&stream, "close", "()V", &[])
                .map_err(|_| ());
            written?;
            close?;
            env.call_method(&values, "clear", "()V", &[])
                .map_err(|_| ())?;
            let zero = env
                .new_object("java/lang/Integer", "(I)V", &[JValue::Int(0)])
                .map_err(|_| ())?;
            env.call_method(
                &values,
                "put",
                "(Ljava/lang/String;Ljava/lang/Integer;)V",
                &[JValue::Object(pending.as_ref()), JValue::Object(&zero)],
            )
            .map_err(|_| ())?;
            let none = JObject::null();
            let count = env.call_method(&resolver,"update","(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I",
                &[JValue::Object(&uri),JValue::Object(&values),JValue::Object(&none),JValue::Object(&none)])
                .and_then(|v| v.i()).map_err(|_| ())?;
            if count != 1 {
                return Err(());
            }
            Ok(())
        })();
        if result.is_err() {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            let none = JObject::null();
            let _ = env.call_method(
                &resolver,
                "delete",
                "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I",
                &[
                    JValue::Object(&uri),
                    JValue::Object(&none),
                    JValue::Object(&none),
                ],
            );
        }
        result
    }

    pub fn clear_exception(&self) {
        if let Ok(env) = self.0.vm.attach_current_thread() {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
        }
    }

    pub fn finish(&self) -> Result<()> {
        let mut env = self.0.vm.attach_current_thread()?;
        env.call_method(self.0.activity.as_obj(), "finish", "()V", &[])?;
        Ok(())
    }
}

pub fn startup_log(message: &str) {
    use std::ffi::{c_char, c_int, CString};
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    if let Ok(text) = CString::new(message) {
        // Only fixed startup markers are logged, not URLs, file contents or session values.
        unsafe {
            __android_log_write(4, c"AlSuraaRust".as_ptr(), text.as_ptr());
        }
    }
}

//! Thin JNI platform access. No business logic.
//!
//! App classes are resolved through the app ClassLoader (not `find_class` on a
//! native thread, which on Android only sees the system class loader).
//!
//! Nothing here logs secrets. No Kotlin logic; Kotlin glue is called by name.

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{JavaVM, JNIEnv};
use std::sync::OnceLock;

static VM: OnceLock<JavaVM> = OnceLock::new();

/// Capture the JavaVM (call once from the main thread at startup).
pub fn init_vm() {
    let ctx = ndk_context::android_context();
    let vm_ptr = ctx.vm() as *mut jni::sys::JavaVM;
    if !vm_ptr.is_null() {
        if let Ok(vm) = unsafe { JavaVM::from_raw(vm_ptr) } {
            let _ = VM.set(vm);
        }
    }
}

fn vm() -> Option<&'static JavaVM> {
    VM.get()
}

/// Raw application context jobject (NOT owned; do not destroy).
fn context_raw() -> Option<jni::sys::jobject> {
    let ctx = ndk_context::android_context();
    let p = ctx.context();
    if p.is_null() {
        None
    } else {
        Some(p as jni::sys::jobject)
    }
}

/// Run `f` with an attached JNIEnv and the app context. Returns None on any
/// JNI error (and clears pending exceptions).
pub fn with_env<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Option<R> {
    let vm = vm()?;
    let raw = context_raw()?;
    let mut guard = vm.attach_current_thread().ok()?;
    let env: &mut JNIEnv = &mut guard;
    let ctx_obj = unsafe { JObject::from_raw(raw) };

    // Prefer application context if available.
    let app_ctx = match env.call_method(&ctx_obj, "getApplicationContext", "()Landroid/content/Context;", &[]) {
        Ok(v) => v.l().unwrap_or_else(|_| unsafe { JObject::from_raw(raw) }),
        Err(_) => {
            let _ = env.exception_clear();
            unsafe { JObject::from_raw(raw) }
        }
    };

    let result = f(env, &app_ctx);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        return None;
    }
    match result {
        Ok(v) => Some(v),
        Err(_) => {
            let _ = env.exception_clear();
            None
        }
    }
}

/// Load an app class by binary name (dots) via the app ClassLoader.
pub fn app_class<'a>(env: &mut JNIEnv<'a>, binary_name: &str) -> jni::errors::Result<JClass<'a>> {
    let ctx = context_raw().unwrap_or(std::ptr::null_mut());
    let ctx_obj = unsafe { JObject::from_raw(ctx) };
    let cl = env
        .call_method(&ctx_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    let name = env.new_string(binary_name)?;
    let cls_obj = env
        .call_method(&cl, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?
        .l()?;
    Ok(JClass::from(cls_obj))
}

// --- cached globals (optional) ---
static BRIDGE: OnceLock<GlobalRef> = OnceLock::new();

pub fn shizuku_bridge_class() -> Option<&'static GlobalRef> {
    BRIDGE.get()
}

/// Cache `com.shizukurelay.ShizukuBridge` global ref on the main thread.
pub fn cache_shizuku_bridge() {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.ShizukuBridge")?;
        let g = env.new_global_ref(cls)?;
        let _ = BRIDGE.set(g);
        Ok(())
    });
}

// --- small JNI helpers ---

pub fn jstring_out(env: &mut JNIEnv, s: JString) -> Option<String> {
    env.get_string(&s).ok().map(|s| s.into())
}

/// ANDROID_ID (stable device id). Empty string if unavailable.
pub fn android_id() -> String {
    // Prefer thin Kotlin helper in MainActivity.
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.MainActivity")?;
        let v = env.call_static_method(cls, "androidId", "()Ljava/lang/String;", &[])?.l()?;
        let s = env.get_string(&JString::from(v))?.into();
        Ok(s)
    })
    .unwrap_or_default()
}

/// Default device name (Build.MODEL). Empty if unavailable.
pub fn device_model() -> String {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.MainActivity")?;
        let v = env.call_static_method(cls, "deviceModel", "()Ljava/lang/String;", &[])?.l()?;
        let s = env.get_string(&JString::from(v))?.into();
        Ok(s)
    })
    .unwrap_or_default()
}

/// Start foreground service via thin Kotlin shell.
pub fn start_foreground_service() {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.RelayForegroundService")?;
        let app_ctx = match env.call_method(_ctx, "getApplicationContext", "()Landroid/content/Context;", &[]) {
            Ok(v) => v.l().unwrap_or_else(|_| unsafe { JObject::from_raw(_ctx.as_raw()) }),
            Err(_) => unsafe { JObject::from_raw(_ctx.as_raw()) },
        };
        env.call_static_method(cls, "start", "(Landroid/content/Context;)V", &[JValue::Object(&app_ctx)])?;
        Ok(())
    });
}

/// Stop foreground service via thin Kotlin shell.
pub fn stop_foreground_service() {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.RelayForegroundService")?;
        let app_ctx = match env.call_method(_ctx, "getApplicationContext", "()Landroid/content/Context;", &[]) {
            Ok(v) => v.l().unwrap_or_else(|_| unsafe { JObject::from_raw(_ctx.as_raw()) }),
            Err(_) => unsafe { JObject::from_raw(_ctx.as_raw()) },
        };
        env.call_static_method(cls, "stop", "(Landroid/content/Context;)V", &[JValue::Object(&app_ctx)])?;
        Ok(())
    });
}

/// Push status text to the persistent notification (thin shell).
pub fn update_service_status(text: &str) {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.RelayForegroundService")?;
        let app_ctx = match env.call_method(_ctx, "getApplicationContext", "()Landroid/content/Context;", &[]) {
            Ok(v) => v.l().unwrap_or_else(|_| unsafe { JObject::from_raw(_ctx.as_raw()) }),
            Err(_) => unsafe { JObject::from_raw(_ctx.as_raw()) },
        };
        let jt = env.new_string(text)?;
        env.call_static_method(
            cls,
            "updateStatus",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(&app_ctx), JValue::Object(&jt)],
        )?;
        Ok(())
    });
}

// --- device info for register (raw facts, no policy) ---

fn static_string(method: &str) -> String {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.MainActivity")?;
        let v = env.call_static_method(cls, method, "()Ljava/lang/String;", &[])?.l()?;
        let s: String = env.get_string(&JString::from(v))?.into();
        Ok(s)
    })
    .unwrap_or_default()
}

pub fn android_version() -> String {
    static_string("androidVersion")
}

pub fn manufacturer() -> String {
    static_string("manufacturer")
}

pub fn abi() -> String {
    static_string("abi")
}

pub fn sdk_int() -> i32 {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.MainActivity")?;
        let v = env.call_static_method(cls, "sdkInt", "()I", &[])?.i()?;
        Ok(v)
    })
    .unwrap_or(0)
}

pub fn uptime_ms() -> i64 {
    with_env(|env, _ctx| {
        let cls = app_class(env, "com.shizukurelay.MainActivity")?;
        let v = env.call_static_method(cls, "uptimeMs", "()J", &[])?.j()?;
        Ok(v)
    })
    .unwrap_or(0)
}

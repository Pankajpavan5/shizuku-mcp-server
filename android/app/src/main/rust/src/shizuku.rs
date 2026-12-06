//! Shizuku bridge. All decisions in Rust; Kotlin `ShizukuBridge` is a thin
//! JNI-callable wrapper. We only read raw facts back.
//!
//! Execution via rikka.shizuku.Shizuku.newProcess (dev.rikka.shizuku 13.1.5).

use crate::platform;
use jni::objects::JValue;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShizukuState {
    #[default]
    Unknown,
    /// Binder not reachable / Shizuku not running.
    Unavailable,
    /// Reachable but permission not granted.
    Denied,
    /// Reachable + permission granted.
    Granted,
}

impl ShizukuState {
    pub fn label(self) -> &'static str {
        match self {
            ShizukuState::Unknown => "unknown",
            ShizukuState::Unavailable => "unavailable",
            ShizukuState::Denied => "denied",
            ShizukuState::Granted => "granted",
        }
    }
}

pub const REQUEST_PERMISSION_CODE: i32 = 1;

pub fn is_available() -> bool {
    platform::with_env(|env, _ctx| {
        let cls = platform::app_class(env, "com.shizukurelay.ShizukuBridge")?;
        let v = env.call_static_method(cls, "isAvailable", "()Z", &[])?.z()?;
        Ok(v)
    })
    .unwrap_or(false)
}

pub fn has_permission() -> bool {
    platform::with_env(|env, _ctx| {
        let cls = platform::app_class(env, "com.shizukurelay.ShizukuBridge")?;
        let v = env.call_static_method(cls, "hasPermission", "()Z", &[])?.z()?;
        Ok(v)
    })
    .unwrap_or(false)
}

pub fn request_permission() {
    platform::with_env(|env, _ctx| {
        let cls = platform::app_class(env, "com.shizukurelay.ShizukuBridge")?;
        env.call_static_method(
            cls,
            "requestPermission",
            "(I)V",
            &[JValue::Int(REQUEST_PERMISSION_CODE)],
        )?;
        Ok(())
    });
}

pub fn state() -> ShizukuState {
    if !is_available() {
        ShizukuState::Unavailable
    } else if has_permission() {
        ShizukuState::Granted
    } else {
        ShizukuState::Denied
    }
}

/// Raw facts returned by Kotlin `ShizukuBridge.execJson`. No policy.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawExec {
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub stdout_b64: String,
    #[serde(default)]
    pub stderr_b64: String,
    #[serde(default = "neg_one")]
    pub exit_code: i64,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub error: Option<String>,
}

fn neg_one() -> i64 {
    -1
}

/// Spawn `cmd` (argv array) via Shizuku.newProcess. `env` flattened k,v pairs.
/// `dir` empty => null. Returns raw facts; Kotlin applies no truncation policy.
pub fn exec_json(
    cmd: &[String],
    env: &[(String, String)],
    dir: &str,
    timeout_ms: u64,
    stdout_cap: usize,
    stderr_cap: usize,
) -> RawExec {
    let result = platform::with_env(|jni_env, _ctx| {
        let cls = platform::app_class(jni_env, "com.shizukurelay.ShizukuBridge")?;

        // cmd: Array<String>
        let string_cls = jni_env.find_class("java/lang/String")?;
        let cmd_arr = jni_env.new_object_array(cmd.len() as i32, &string_cls, jni::objects::JObject::null())?;
        for (i, s) in cmd.iter().enumerate() {
            let js = jni_env.new_string(s)?;
            jni_env.set_object_array_element(&cmd_arr, i as i32, js)?;
        }

        // env: Array<String> flattened [k,v,...]
        let mut flat: Vec<String> = Vec::with_capacity(env.len() * 2);
        for (k, v) in env {
            flat.push(k.clone());
            flat.push(v.clone());
        }
        let env_arr = jni_env.new_object_array(flat.len() as i32, &string_cls, jni::objects::JObject::null())?;
        for (i, s) in flat.iter().enumerate() {
            let js = jni_env.new_string(s)?;
            jni_env.set_object_array_element(&env_arr, i as i32, js)?;
        }

        let cmd_arr_obj: jni::objects::JObject = cmd_arr.into();
        let env_arr_obj: jni::objects::JObject = env_arr.into();

        let jdir = jni_env.new_string(dir)?;

        let v = jni_env.call_static_method(
            cls,
            "execJson",
            "([Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;JII)Ljava/lang/String;",
            &[
                JValue::Object(&cmd_arr_obj),
                JValue::Object(&env_arr_obj),
                JValue::Object(&jdir),
                JValue::Long(timeout_ms as i64),
                JValue::Int(stdout_cap as i32),
                JValue::Int(stderr_cap as i32),
            ],
        )?;

        let out: String = jni_env.get_string(&jni::objects::JString::from(v.l()?))?.into();
        Ok(out)
    });

    match result {
        Some(json) => serde_json::from_str::<RawExec>(&json).unwrap_or(RawExec {
            started: false,
            error: Some("bad bridge json".into()),
            ..Default::default()
        }),
        None => RawExec {
            started: false,
            error: Some("jni error".into()),
            ..Default::default()
        },
    }
}

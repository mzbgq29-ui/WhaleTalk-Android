//! Android-independent kernels, exposed through a deliberately small JNI surface.

mod archive;
mod files;
mod image;
mod logs;

use jni::objects::JClass;
use jni::sys::{jint, jlong};
use jni::JNIEnv;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static TASKS: OnceLock<Mutex<HashMap<i64, Arc<AtomicBool>>>> = OnceLock::new();
static NEXT_TASK: AtomicI64 = AtomicI64::new(1);

fn tasks() -> &'static Mutex<HashMap<i64, Arc<AtomicBool>>> {
    TASKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// IDs, rather than exposed pointers, keep cancellation safe against release races.
pub(crate) fn cancellation(id: i64) -> Result<Arc<AtomicBool>, String> {
    tasks()
        .lock()
        .map_err(|_| "native task registry unavailable".to_string())?
        .get(&id)
        .cloned()
        .ok_or_else(|| "native task is no longer registered".to_string())
}

pub(crate) fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        Err("native operation cancelled".to_string())
    } else {
        Ok(())
    }
}

pub(crate) trait JniFailureValue {
    fn failure_value() -> Self;
}

impl JniFailureValue for () {
    fn failure_value() {}
}

impl JniFailureValue for jlong {
    fn failure_value() -> Self {
        0
    }
}

impl<T> JniFailureValue for *mut T {
    fn failure_value() -> Self {
        std::ptr::null_mut()
    }
}

/// No Rust panic or second exception may cross an existing Java exception.
pub(crate) fn jni_call<'local, T: JniFailureValue>(
    env: &mut JNIEnv<'local>,
    operation: impl FnOnce(&mut JNIEnv<'local>) -> Result<T, String>,
) -> T {
    let outcome = catch_unwind(AssertUnwindSafe(|| operation(env)));
    match outcome {
        Ok(Ok(value)) => value,
        failure => {
            let message = match failure {
                Ok(Err(message)) => message,
                _ => "native operation failed unexpectedly".to_string(),
            };
            if !env.exception_check().unwrap_or(true) {
                let _ = env.throw_new("java/io/IOException", message);
            }
            T::failure_value()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeCore_abiVersion(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    1
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeCore_createTask(
    mut env: JNIEnv,
    _class: JClass,
) -> jlong {
    jni_call(&mut env, |_| {
        let id = NEXT_TASK.fetch_add(1, Ordering::Relaxed);
        if id <= 0 {
            return Err("native task identifiers exhausted".to_string());
        }
        tasks()
            .lock()
            .map_err(|_| "native task registry unavailable".to_string())?
            .insert(id, Arc::new(AtomicBool::new(false)));
        Ok(id)
    })
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeCore_cancelTask(
    _env: JNIEnv,
    _class: JClass,
    id: jlong,
) {
    // A late cancellation after completion is harmless.
    if let Ok(task) = cancellation(id) {
        task.store(true, Ordering::Release);
    }
}

#[no_mangle]
pub extern "system" fn Java_io_astrbot_android_core_NativeCore_releaseTask(
    _env: JNIEnv,
    _class: JClass,
    id: jlong,
) {
    if let Ok(mut registry) = tasks().lock() {
        registry.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_task_survives_registry_removal_and_observes_cancellation() {
        let id = NEXT_TASK.fetch_add(1, Ordering::Relaxed);
        tasks()
            .lock()
            .unwrap()
            .insert(id, Arc::new(AtomicBool::new(false)));
        let task = cancellation(id).unwrap();
        assert!(check_cancelled(&task).is_ok());
        cancellation(id).unwrap().store(true, Ordering::Release);
        tasks().lock().unwrap().remove(&id);
        assert!(cancellation(id).is_err());
        assert!(check_cancelled(&task).is_err());
    }
}

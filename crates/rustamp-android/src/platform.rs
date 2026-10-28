//! The two things the player cannot do without calling into Java.
//!
//! Everything else in the spike reaches Android through the NDK, which Rust
//! can call directly. These two have no NDK equivalent:
//!
//! * asking the user for `READ_MEDIA_AUDIO`, which is an `Activity` method;
//! * finding the Music directory, which is an `Environment` static.
//!
//! `NativeActivity` does not forward `onRequestPermissionsResult` to native
//! code, so there is no callback to wait on. The answer is read by asking
//! `checkSelfPermission` again on later frames - see [`permission_state`].

use std::path::PathBuf;
use std::sync::Mutex;

use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::jint;
use jni::{JNIEnv, JavaVM};
use winit::platform::android::activity::AndroidApp;

/// The service class, by its dotted name - it has to be loaded through the
/// activity's class loader, so the slash form is never used.
const SERVICE_CLASS: &str = "com.rustamp.spike.PlayerService";

/// Android 13 split storage permissions by media type; before that, audio came
/// under the single read-everything permission.
pub fn audio_permission_name() -> &'static str {
    if AndroidApp::sdk_version() >= 33 {
        "android.permission.READ_MEDIA_AUDIO"
    } else {
        "android.permission.READ_EXTERNAL_STORAGE"
    }
}

/// Posting a notification became a runtime permission in Android 13. Before
/// that it was granted by manifest alone, so there is nothing to ask for.
pub fn notification_permission_name() -> Option<&'static str> {
    (AndroidApp::sdk_version() >= 33).then_some("android.permission.POST_NOTIFICATIONS")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Permission {
    Granted,
    Denied,
    /// The JNI call itself failed, so nothing is known.
    Unknown,
}

/// Run `f` with an attached JNI environment and the activity object.
///
/// The activity pointer stays valid for the life of the process, so it is
/// rebuilt per call rather than held as a global reference.
fn with_env<T>(
    app: &AndroidApp,
    f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>,
) -> Option<T> {
    let vm = match unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) } {
        Ok(vm) => vm,
        Err(e) => {
            log::error!("could not reach the JVM: {e}");
            return None;
        }
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(e) => {
            log::error!("could not attach this thread to the JVM: {e}");
            return None;
        }
    };
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };

    let result = f(&mut env, &activity);

    // A pending Java exception poisons every later JNI call on this thread,
    // so it has to be cleared whether or not this call reported an error.
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    match result {
        Ok(v) => Some(v),
        Err(e) => {
            log::error!("JNI call failed: {e}");
            None
        }
    }
}

/// Load one of *our* classes.
///
/// `FindClass` on a thread attached from native code searches the system class
/// loader, which cannot see classes from the APK - it fails with
/// ClassNotFoundException for anything in `com.rustamp.spike`. Going through
/// the activity's own class loader is what makes app classes reachable from
/// the `android_main` thread.
fn app_class<'a>(
    env: &mut JNIEnv<'a>,
    activity: &JObject,
    dotted_name: &str,
) -> jni::errors::Result<JClass<'a>> {
    let loader = env
        .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    let name = env.new_string(dotted_name)?;
    let class = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?;
    Ok(JClass::from(class))
}

/// Whether a permission is currently granted.
pub fn permission_state(app: &AndroidApp, name: &str) -> Permission {
    let granted = with_env(app, |env, activity| {
        let perm = env.new_string(name)?;
        let result = env
            .call_method(
                activity,
                "checkSelfPermission",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&perm)],
            )?
            .i()?;
        // android.content.pm.PackageManager.PERMISSION_GRANTED
        Ok(result == 0)
    });
    match granted {
        Some(true) => Permission::Granted,
        Some(false) => Permission::Denied,
        None => Permission::Unknown,
    }
}

/// Show the system permission dialog.
///
/// This returns as soon as the request is posted; it does not wait for the
/// user. Poll [`permission_state`] afterwards to find out what they chose.
pub fn request_permission(app: &AndroidApp, name: &str) {
    let posted = with_env(app, |env, activity| {
        let perm = env.new_string(name)?;
        let array: JObjectArray =
            env.new_object_array(1, "java/lang/String", JObject::null())?;
        env.set_object_array_element(&array, 0, &perm)?;
        env.call_method(
            activity,
            "requestPermissions",
            "([Ljava/lang/String;I)V",
            &[JValue::Object(array.as_ref()), JValue::Int(1)],
        )?;
        Ok(())
    });
    if posted.is_some() {
        log::info!("asked the user for {name}");
    }
}

/// The shared Music directory, via `Environment`.
///
/// Falls back to the conventional path when the call fails, because a wrong
/// guess that probably works beats refusing to show the user anything.
pub fn music_dir(app: &AndroidApp) -> PathBuf {
    let found = with_env(app, |env, _activity| {
        let class = env.find_class("android/os/Environment")?;
        let kind = env
            .get_static_field(&class, "DIRECTORY_MUSIC", "Ljava/lang/String;")?
            .l()?;
        let file = env
            .call_static_method(
                &class,
                "getExternalStoragePublicDirectory",
                "(Ljava/lang/String;)Ljava/io/File;",
                &[JValue::Object(&kind)],
            )?
            .l()?;
        let path = env
            .call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[])?
            .l()?;
        let path: String = env.get_string(&JString::from(path))?.into();
        Ok(PathBuf::from(path))
    });

    match found {
        Some(p) => {
            log::info!("Music directory: {}", p.display());
            p
        }
        None => {
            let fallback = PathBuf::from("/storage/emulated/0/Music");
            log::warn!("falling back to {}", fallback.display());
            fallback
        }
    }
}

// --------------------------------------------------------- playback service

/// A transport command from outside the app's own window: the notification's
/// buttons, the lock screen, a headset, or a car head unit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Play,
    Pause,
    Stop,
    Next,
    Prev,
}

/// Actions arrive on whichever thread Java calls us from, so they are queued
/// here and drained by the event loop rather than touching the engine from a
/// foreign thread.
static ACTIONS: Mutex<Vec<Action>> = Mutex::new(Vec::new());

/// Called by `PlayerService.nativeTransport`. The name is the JNI mangling of
/// `com.rustamp.spike.PlayerService.nativeTransport`, so it must stay in step
/// with the Java package and class.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeTransport(
    _env: JNIEnv,
    _class: JClass,
    action: jint,
) {
    // These numbers are the constants on PlayerService.
    let action = match action {
        1 => Action::Play,
        2 => Action::Pause,
        3 => Action::Stop,
        4 => Action::Next,
        5 => Action::Prev,
        other => {
            log::warn!("unknown transport action {other}");
            return;
        }
    };
    log::info!("transport from the system: {action:?}");
    // A panicking lock must not unwind into Java, so a poisoned mutex is
    // recovered rather than unwrapped.
    ACTIONS.lock().unwrap_or_else(|e| e.into_inner()).push(action);
}

/// Take everything the system has asked for since the last frame.
pub fn take_actions() -> Vec<Action> {
    let mut queue = ACTIONS.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *queue)
}

/// Start the foreground service, so audio survives leaving the app.
pub fn start_service(app: &AndroidApp) {
    let started = with_env(app, |env, activity| {
        let class = app_class(env, activity, SERVICE_CLASS)?;
        env.call_static_method(
            &class,
            "start",
            "(Landroid/content/Context;)V",
            &[JValue::Object(activity)],
        )?;
        Ok(())
    });
    if started.is_some() {
        log::info!("foreground service started");
    }
}

pub fn stop_service(app: &AndroidApp) {
    with_env(app, |env, activity| {
        let class = app_class(env, activity, SERVICE_CLASS)?;
        env.call_static_method(
            &class,
            "stop",
            "(Landroid/content/Context;)V",
            &[JValue::Object(activity)],
        )?;
        Ok(())
    });
}

/// Push the transport state into the MediaSession and the notification.
///
/// Every call re-posts the notification, so the caller should do this when
/// something actually changes rather than once a frame.
pub fn update_state(app: &AndroidApp, playing: bool, title: &str, pos_ms: i64, dur_ms: i64) {
    with_env(app, |env, activity| {
        let class = app_class(env, activity, SERVICE_CLASS)?;
        let title = env.new_string(title)?;
        env.call_static_method(
            &class,
            "updateState",
            "(ZLjava/lang/String;JJ)V",
            &[
                JValue::Bool(u8::from(playing)),
                JValue::Object(&title),
                JValue::Long(pos_ms),
                JValue::Long(dur_ms),
            ],
        )?;
        Ok(())
    });
}

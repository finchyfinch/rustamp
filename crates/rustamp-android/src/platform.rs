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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use jni::objects::{
    GlobalRef, JByteArray, JClass, JIntArray, JObject, JObjectArray, JString, JValue,
};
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
        let array: JObjectArray = env.new_object_array(1, "java/lang/String", JObject::null())?;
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
    match with_env(app, |env, _activity| public_music_dir(env)) {
        Some(p) => {
            log::info!("Music directory: {}", p.display());
            p
        }
        None => {
            log::warn!("falling back to {FALLBACK_MUSIC_DIR}");
            PathBuf::from(FALLBACK_MUSIC_DIR)
        }
    }
}

/// Where the Music folder lives on every Android build worth supporting, for
/// when `Environment` itself cannot be reached.
const FALLBACK_MUSIC_DIR: &str = "/storage/emulated/0/Music";

/// The Music directory, from a thread that is already attached to the JVM.
///
/// `Environment` is a static, so this needs no activity - which is what lets
/// the car ask for the browse tree in a process where the player's own window
/// has never opened.
fn public_music_dir(env: &mut JNIEnv) -> jni::errors::Result<PathBuf> {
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
}

// -------------------------------------------------- reaching Java untethered

/// The JVM, and the `PlayerService` class, captured when the service starts.
///
/// Everything above goes through the activity: `with_env` reads the VM off
/// `AndroidApp` and `app_class` loads classes through the activity's own
/// class loader. Android Auto binds the service without ever opening the
/// player's window, so in that process there is no activity to go through -
/// and a thread we attach ourselves gets the *system* class loader, which
/// cannot see app classes at all.
///
/// A static native method is handed its own class, so `nativeAttach` gets
/// both of these for free at a moment when Java is calling us.
static VM: OnceLock<JavaVM> = OnceLock::new();
static SERVICE: OnceLock<GlobalRef> = OnceLock::new();

/// `PlayerService.nativeAttach` - called from `onCreate` with the application
/// context.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeAttach(
    mut env: JNIEnv,
    class: JClass,
    context: JObject,
) {
    // `android_main` normally does this, and in a process the car started it
    // never runs - so without this every `log::` call from the service, the
    // pump and the browse tree goes nowhere, which is a miserable way to
    // debug the one case that has no screen to look at.
    init_logging();

    match env.get_java_vm() {
        Ok(vm) => {
            let _ = VM.set(vm);
        }
        Err(e) => log::error!("could not take the JVM from the service: {e}"),
    }
    match env.new_global_ref(&class) {
        Ok(global) => {
            let _ = SERVICE.set(global);
            log::info!("service attached; Java is reachable without the activity");
        }
        Err(e) => log::error!("could not hold on to the service class: {e}"),
    }
    adopt_android_context(&mut env, &context);

    // Before the pump: the first thing the player does is pick up where the
    // last run left off, and it cannot do that without knowing where the
    // state file is. In a process the car started there is no activity to
    // ask, so the application context answers instead.
    match context_files_dir(&mut env, &context) {
        Ok(dir) => set_data_dir(&dir),
        Err(e) => log::error!("could not find the data directory: {e}"),
    }
    // And where the music is. Browsing used to be the only thing that asked,
    // which was enough right up until a car resumed the last session instead
    // of browsing for a new one: nothing had resolved the Music folder, so
    // the collections live nowhere, and the car's add button failed with a
    // message only the phone's own title bar could show. Asking here, where
    // there is a JNIEnv anyway, means every process knows from the start.
    resolve_music_root(&mut env);
    crate::player::restore();
    crate::player::ensure_pump();
}

/// Send `log::` output to logcat under the RustAmp tag. Safe to call from
/// anywhere, as often as you like.
pub fn init_logging() {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("RustAmp"),
    );
}

/// Whether the activity's glue owns the `ndk_context`, so this must not touch
/// it. Both this and [`adopt_android_context`] are reached from the main Java
/// thread - a service's `onCreate` and an activity's `onCreate` both run
/// there - so the two cannot race each other.
static ACTIVITY_OWNS_CONTEXT: AtomicBool = AtomicBool::new(false);
/// The application context handed to `ndk_context`, kept alive for the life
/// of the process because that is how long the pointer has to stay good.
static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();
/// Whether *we* installed the one that is there, and so may take it away.
static WE_OWN_CONTEXT: AtomicBool = AtomicBool::new(false);

/// Give cpal a way to reach the JVM in a process with no activity.
///
/// cpal's Android backend asks `ndk_context` for the VM and a `Context`, and
/// aborts the process with "android context was not initialized" when there
/// is none. `android-activity` installs one - but only when the window opens,
/// and the car never opens it, so a track tapped in the car killed the
/// process on the audio thread.
///
/// It cannot simply be installed twice: `initialize_android_context` asserts
/// that nothing installed one before it, and the release build aborts on
/// panic, so a second install would be fatal. Hence the two flags: the
/// service installs one only when no activity has started, and
/// [`Java_com_rustamp_spike_PlayerActivity_nativeActivityStarting`] hands it
/// back before the glue installs its own.
fn adopt_android_context(env: &mut JNIEnv, context: &JObject) {
    if ACTIVITY_OWNS_CONTEXT.load(Ordering::SeqCst) || WE_OWN_CONTEXT.load(Ordering::SeqCst) {
        return;
    }
    let Some(vm) = VM.get() else { return };
    // Held in a static rather than dropped: the pointer handed to
    // `ndk_context` has to stay valid for as long as anything might read it,
    // which is the life of the process. The glue keeps its own for the same
    // reason.
    let global = match env.new_global_ref(context) {
        Ok(global) => CONTEXT.get_or_init(|| global),
        Err(e) => {
            log::error!("could not hold on to the application context: {e}");
            return;
        }
    };
    unsafe {
        ndk_context::initialize_android_context(
            vm.get_java_vm_pointer().cast(),
            global.as_obj().as_raw().cast(),
        );
    }
    WE_OWN_CONTEXT.store(true, Ordering::SeqCst);
    log::info!("installed an android context for the service");
}

/// What the cutout and the system bars are using, straight from the activity.
///
/// winit does not forward Android's inset changes, so this is asked for when
/// the surface appears or resizes rather than arriving as an event.
pub fn safe_insets(app: &AndroidApp) -> crate::Insets {
    let found = with_env(app, |env, activity| {
        let array = env.call_method(activity, "safeInsets", "()[I", &[])?.l()?;
        let array = JIntArray::from(array);
        let mut out = [0i32; 2];
        env.get_int_array_region(&array, 0, &mut out)?;
        Ok(out)
    });
    match found {
        Some([top, bottom]) => crate::Insets {
            top: top.max(0) as u32,
            bottom: bottom.max(0) as u32,
        },
        None => crate::Insets::NONE,
    }
}

/// Whether the app may write files in shared storage it did not create.
///
/// Needs the activity, so a process the car started cannot answer - it says
/// false there, and nothing asks, because the Settings screen it would lead
/// to is not something a car can show.
pub fn has_all_files_access(app: &AndroidApp) -> bool {
    with_env(app, |env, activity| {
        env.call_method(activity, "hasAllFilesAccess", "()Z", &[])?
            .z()
    })
    .unwrap_or(false)
}

/// Open the Settings page where "All files access" is turned on.
///
/// There is no prompt and no result for this one: the user is sent to a
/// screen and the answer is read back later with [`has_all_files_access`].
pub fn request_all_files_access(app: &AndroidApp) {
    with_env(app, |env, activity| {
        env.call_method(activity, "requestAllFilesAccess", "()V", &[])?;
        Ok(())
    });
}

/// Ask the activity to put up the keyboard and let a collection be named.
///
/// Only reachable with a window open: a process the car started has no
/// activity, which is why the car names collections by picking from a list
/// instead. Returns whether the dialog was asked for; the answer comes back
/// later through [`Java_com_rustamp_spike_PlayerActivity_nativeCollectionNamed`].
pub fn prompt_for_collection(app: &AndroidApp, initial: &str) -> bool {
    with_env(app, |env, activity| {
        let initial = env.new_string(initial)?;
        env.call_method(
            activity,
            "promptForCollection",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&initial)],
        )?;
        Ok(())
    })
    .is_some()
}

/// `PlayerActivity.nativeCollectionNamed` - the name typed into the dialog.
///
/// Arrives on the main Java thread rather than the player's, so it goes
/// through the player's own lock like every other caller.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerActivity_nativeCollectionNamed(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) {
    let Ok(name) = env.get_string(&name) else {
        return;
    };
    let name: String = name.into();
    crate::player::with_player(|p| p.choose_collection(&name));
}

/// Set when the activity is going away, so the event loop can finish.
static ACTIVITY_DESTROYING: AtomicBool = AtomicBool::new(false);

/// `PlayerActivity.nativeActivityDestroying` - called before
/// `super.onDestroy`, which blocks until `android_main` returns.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerActivity_nativeActivityDestroying(
    _env: JNIEnv,
    _class: JClass,
) {
    log::info!("the activity is going away; asking the event loop to finish");
    ACTIVITY_DESTROYING.store(true, Ordering::SeqCst);
}

/// Whether the activity has been destroyed and the loop should stop.
pub fn activity_destroying() -> bool {
    ACTIVITY_DESTROYING.load(Ordering::SeqCst)
}

/// `PlayerActivity.nativeActivityStarting` - called before `super.onCreate`,
/// which is what sets the activity's glue going.
///
/// The glue's own install asserts that nothing got there first, so anything
/// this process installed has to be handed back now. After this the activity
/// owns it for good: `android-activity` keeps its context for the life of the
/// process rather than releasing it with the window.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerActivity_nativeActivityStarting(
    _env: JNIEnv,
    _class: JClass,
) {
    if WE_OWN_CONTEXT.swap(false, Ordering::SeqCst) {
        // A stream opening on the audio thread in this instant would find no
        // context and abort. The window is the few microseconds before the
        // glue installs its own, on this same thread, and closing it properly
        // would mean a lock `ndk_context` does not offer.
        unsafe { ndk_context::release_android_context() };
        log::info!("handed the android context over to the activity");
    }
    ACTIVITY_OWNS_CONTEXT.store(true, Ordering::SeqCst);
}

/// Whether the service has attached, so Java can be reached from any thread.
pub fn service_attached() -> bool {
    VM.get().is_some() && SERVICE.get().is_some()
}

/// Run `f` with the `PlayerService` class, from any thread.
///
/// The thread is attached permanently rather than per call: the pump calls
/// this several times a second, and attaching and detaching each time is far
/// more work than the call itself.
fn with_service<T>(f: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<T>) -> Option<T> {
    let vm = VM.get()?;
    let service = SERVICE.get()?;
    let mut env = match vm.attach_current_thread_permanently() {
        Ok(env) => env,
        Err(e) => {
            log::error!("could not attach this thread to the JVM: {e}");
            return None;
        }
    };
    let class = <&JClass>::from(service.as_obj());

    let result = f(&mut env, &class);

    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    match result {
        Ok(v) => Some(v),
        Err(e) => {
            log::error!("JNI call into the service failed: {e}");
            None
        }
    }
}

/// Push the transport state into the MediaSession and the notification.
///
/// Every call re-posts the notification, so the caller should do this when
/// something actually changes rather than once a frame.
pub fn update_state(
    playing: bool,
    title: &str,
    artist: &str,
    album: &str,
    pos_ms: i64,
    dur_ms: i64,
    shuffle: bool,
    collection: &str,
    collected: bool,
) {
    with_service(|env, class| {
        let title = env.new_string(title)?;
        let artist = env.new_string(artist)?;
        let album = env.new_string(album)?;
        // The car's "add" button is labelled with where the track would go,
        // so the name rides along with the state rather than having a push
        // of its own - it only ever changes between tracks anyway.
        let collection = env.new_string(collection)?;
        env.call_static_method(
            class,
            "updateState",
            "(ZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;JJZLjava/lang/String;Z)V",
            &[
                JValue::Bool(u8::from(playing)),
                JValue::Object(&title),
                JValue::Object(&artist),
                JValue::Object(&album),
                JValue::Long(pos_ms),
                JValue::Long(dur_ms),
                JValue::Bool(u8::from(shuffle)),
                JValue::Object(&collection),
                JValue::Bool(u8::from(collected)),
            ],
        )?;
        Ok(())
    });
}

/// The size RustAmp's own icon is drawn at to stand in for a missing cover.
///
/// A `MediaSession` scales anything larger down before it leaves the process,
/// and the car asks for rather less than this, so there is nothing to gain by
/// going bigger.
const PLACEHOLDER_SIZE: u32 = 320;

/// Whether the service already has the placeholder, so it is sent once.
static PLACEHOLDER_SENT: AtomicBool = AtomicBool::new(false);

/// Give the service the picture to show for a track with no cover of its own.
///
/// Android Auto keeps the last bitmap it was handed when the new metadata
/// simply leaves the art key out: the previous album's cover sits over the new
/// track for a second or two before the car gives up and draws its own grey
/// square. Measured in the Desktop Head Unit, the session loses its art within
/// ~110ms of the track changing and the car takes about two seconds to catch
/// up. Sending a picture every time removes the ambiguity - the car has a new
/// bitmap to swap in, which it does at once - and RustAmp's own icon is a
/// better answer than a grey square anyway.
///
/// Drawn rather than shipped, for the reason [`rustamp_icon`] exists: there is
/// no binary asset to keep in step. It goes over as packed ARGB because that
/// is what `Bitmap.createBitmap` takes, which saves encoding a PNG here and
/// decoding it again on the far side.
fn ensure_placeholder() {
    if PLACEHOLDER_SENT.load(Ordering::Relaxed) {
        return;
    }
    let rgba = rustamp_icon::rgba(PLACEHOLDER_SIZE);
    let argb: Vec<jint> = rgba
        .chunks_exact(4)
        .map(|px| i32::from_be_bytes([px[3], px[0], px[1], px[2]]))
        .collect();
    let sent = with_service(|env, class| {
        let array = env.new_int_array(argb.len() as i32)?;
        env.set_int_array_region(&array, 0, &argb)?;
        env.call_static_method(
            class,
            "setPlaceholderArt",
            "([II)V",
            &[
                JValue::Object(&array),
                JValue::Int(PLACEHOLDER_SIZE as jint),
            ],
        )?;
        Ok(())
    });
    if sent.is_some() {
        PLACEHOLDER_SENT.store(true, Ordering::Relaxed);
        log::info!("placeholder cover sent ({PLACEHOLDER_SIZE}px)");
    }
}

/// Hand the service the current track's cover, or `None` for a track with
/// none - which shows the placeholder rather than nothing at all.
///
/// Only called when the track changes: the bytes are a whole JPEG, and
/// pushing one across JNI at the heartbeat's pace would be wasteful.
pub fn set_artwork(bytes: Option<&[u8]>) {
    ensure_placeholder();
    with_service(|env, class| {
        let array = match bytes {
            Some(bytes) => {
                let array = env.new_byte_array(bytes.len() as i32)?;
                // The sign difference is only how the two languages read the
                // same bytes; the image decoder on the far side sees them
                // exactly as they are on disk.
                let signed =
                    unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<i8>(), bytes.len()) };
                env.set_byte_array_region(&array, 0, signed)?;
                array
            }
            None => JByteArray::default(),
        };
        env.call_static_method(class, "setArtwork", "([B)V", &[JValue::Object(&array)])?;
        Ok(())
    });
}

/// Promote the service to the foreground from the service's own process.
///
/// The activity normally does this through `start_service`, but when the car
/// has merely bound the service there is no activity to ask - and audio from
/// a process with no foreground service is stopped soon after it starts.
pub fn ensure_foreground() {
    with_service(|env, class| {
        env.call_static_method(class, "ensureForeground", "()V", &[])?;
        Ok(())
    });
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
    /// The shuffle button on a head unit or lock screen. Carries the state
    /// to move to rather than meaning "flip": the far side draws the button
    /// from what it was last told, so a flip that crossed with a push would
    /// leave the two disagreeing.
    Shuffle(bool),
    /// "Keep this one": add the playing track to the chosen collection.
    /// The car's other custom action, and the whole point of collections
    /// being reachable from a head unit at all.
    Collect,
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
    ACTIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(action);
}

/// `PlayerService.nativeSetShuffle` - the shuffle button the session offers
/// the car as a custom action.
///
/// Separate from `nativeTransport` because it carries a state as well as a
/// kind, and an argument is less to get wrong than a pair of action numbers.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeSetShuffle(
    _env: JNIEnv,
    _class: JClass,
    on: jni::sys::jboolean,
) {
    let action = Action::Shuffle(on != 0);
    log::info!("{action:?} from the system");
    ACTIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(action);
}

/// `PlayerService.nativeCollect` - the car's "add to collection" button.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeCollect(
    _env: JNIEnv,
    _class: JClass,
) {
    log::info!("collect from the system");
    ACTIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Action::Collect);
}

/// Take everything the system has asked for since the last frame.
pub fn take_actions() -> Vec<Action> {
    let mut queue = ACTIONS.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *queue)
}

// ---------------------------------------------------------------- audio focus

/// What the system did with audio focus.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    /// Ours again - resume, and stop ducking.
    Gain,
    /// Gone for good. Someone else is playing now; do not come back on
    /// your own.
    Loss,
    /// Gone for a moment, as for a phone call.
    LossTransient,
    /// Someone wants to be heard over the top - a navigation prompt, say.
    /// Turn down rather than stop.
    Duck,
}

static FOCUS: Mutex<Vec<Focus>> = Mutex::new(Vec::new());

/// `PlayerService.nativeAudioFocus`. Delivered on whichever thread the
/// system calls the listener on, so it is queued like a transport action
/// rather than touching the engine from there.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeAudioFocus(
    _env: JNIEnv,
    _class: JClass,
    change: jint,
) {
    // These numbers are the constants on PlayerService.
    let change = match change {
        1 => Focus::Gain,
        2 => Focus::Loss,
        3 => Focus::LossTransient,
        4 => Focus::Duck,
        other => {
            log::warn!("unknown focus change {other}");
            return;
        }
    };
    log::info!("audio focus: {change:?}");
    FOCUS.lock().unwrap_or_else(|e| e.into_inner()).push(change);
}

/// Set when the set of audio output devices changed, so the stream can be
/// rebuilt on whatever is current.
static OUTPUT_CHANGED: AtomicBool = AtomicBool::new(false);

/// `PlayerService.nativeOutputChanged`.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeOutputChanged(
    _env: JNIEnv,
    _class: JClass,
) {
    OUTPUT_CHANGED.store(true, Ordering::SeqCst);
}

/// Whether the output route has changed since this was last asked.
pub fn take_output_changed() -> bool {
    OUTPUT_CHANGED.swap(false, Ordering::SeqCst)
}

pub fn take_focus_changes() -> Vec<Focus> {
    let mut queue = FOCUS.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *queue)
}

/// Ask the system for audio focus. True when playback may start.
///
/// Defaults to true when the service is not reachable: the window can open
/// before the service is up, and refusing to play at all would be a worse
/// answer than a moment of overlap.
pub fn request_audio_focus() -> bool {
    with_service(|env, class| {
        env.call_static_method(class, "requestAudioFocus", "()Z", &[])?
            .z()
    })
    .unwrap_or(true)
}

pub fn abandon_audio_focus() {
    with_service(|env, class| {
        env.call_static_method(class, "abandonAudioFocus", "()V", &[])?;
        Ok(())
    });
}

// ------------------------------------------------------------- browse tree

/// The Music folder, once the player has resolved it.
///
/// Android Auto browses on a binder thread that has no access to the event
/// loop's state, so the root is kept here where either thread can read it.
static MUSIC_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_music_root(path: &std::path::Path) {
    *MUSIC_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_path_buf());
}

pub fn music_root() -> Option<PathBuf> {
    MUSIC_ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The app's own data directory, where the state file lives.
///
/// Needs no permission, and is reachable from either kind of process: the
/// activity knows it as `AndroidApp::internal_data_path`, and the service -
/// where there is no activity at all - asks the application context for it.
static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_data_dir(path: &std::path::Path) {
    let mut dir = DATA_DIR.lock().unwrap_or_else(|e| e.into_inner());
    if dir.as_deref() != Some(path) {
        log::info!("data directory: {}", path.display());
        *dir = Some(path.to_path_buf());
    }
}

pub fn data_dir() -> Option<PathBuf> {
    DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `Context.getFilesDir()`, for a process that has no activity to ask.
fn context_files_dir(env: &mut JNIEnv, context: &JObject) -> jni::errors::Result<PathBuf> {
    let file = env
        .call_method(context, "getFilesDir", "()Ljava/io/File;", &[])?
        .l()?;
    let path = env
        .call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[])?
        .l()?;
    let path: String = env.get_string(&JString::from(path))?.into();
    Ok(PathBuf::from(path))
}

/// What the car has asked for, drained by the playback pump.
static PLAY_REQUESTS: Mutex<Vec<crate::browser::Chosen>> = Mutex::new(Vec::new());

pub fn take_play_requests() -> Vec<crate::browser::Chosen> {
    let mut queue = PLAY_REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *queue)
}

/// `PlayerService.nativePlayPath` - the car tapped a row.
///
/// The media id is whatever we put in the browse tree: a track, a folder, or
/// one of the play-all commands, so it is read here rather than assumed to be
/// a path.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativePlayPath(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) {
    let Ok(id) = env.get_string(&path) else {
        log::error!("nativePlayPath got an unreadable string");
        return;
    };
    let id: String = id.into();
    // The same cold-start case the browse tree has: the car can tap before
    // anything in this process has resolved the Music folder.
    let root = music_root().unwrap_or_else(|| resolve_music_root(&mut env));
    let chosen = crate::browser::parse_media_id(&root, &id);
    log::info!("car asked to play {id} -> {chosen:?}");
    PLAY_REQUESTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(chosen);
}

/// Work out where Music is from a thread that is already attached to the JVM,
/// and remember it.
///
/// Android Auto binds the service on its own, so the car can browse and play
/// in a process where the player's window has never opened and nothing has
/// resolved the Music folder. Asking `Environment` here is what makes the
/// tree work from a cold start.
fn resolve_music_root(env: &mut JNIEnv) -> PathBuf {
    let root = public_music_dir(env).unwrap_or_else(|e| {
        log::warn!("Environment would not give up the Music folder: {e}");
        PathBuf::from(FALLBACK_MUSIC_DIR)
    });
    log::info!(
        "resolved the Music folder without the window: {}",
        root.display()
    );
    set_music_root(&root);
    root
}

/// `PlayerService.nativeBrowse` - the children of a media id.
///
/// Returns null on failure; the Java side treats that as an empty folder. A
/// panic must not cross back into Java, so everything fallible is funnelled
/// through `browse_entries`.
#[no_mangle]
pub extern "system" fn Java_com_rustamp_spike_PlayerService_nativeBrowse<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    media_id: JString<'local>,
) -> jni::sys::jobjectArray {
    match browse_entries(&mut env, &media_id) {
        Ok(array) => array,
        Err(e) => {
            log::error!("browse failed: {e}");
            std::ptr::null_mut()
        }
    }
}

fn browse_entries(
    env: &mut JNIEnv,
    media_id: &JString,
) -> jni::errors::Result<jni::sys::jobjectArray> {
    let id: String = env.get_string(media_id)?.into();
    let root = match music_root() {
        Some(root) => root,
        None => resolve_music_root(env),
    };

    // The car browsing is the cue that someone is about to choose something,
    // and "shuffle all music" cannot start until the library has been walked.
    // Starting here means the walk is usually finished before it is wanted.
    crate::scan::prefetch(root.clone());

    string_array(env, &crate::browser::browse_lines(&root, &id))
}

fn string_array(env: &mut JNIEnv, items: &[String]) -> jni::errors::Result<jni::sys::jobjectArray> {
    let class = env.find_class("java/lang/String")?;
    let array = env.new_object_array(items.len() as i32, &class, JObject::null())?;
    for (i, item) in items.iter().enumerate() {
        let value = env.new_string(item)?;
        env.set_object_array_element(&array, i as i32, &value)?;
    }
    Ok(array.into_raw())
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

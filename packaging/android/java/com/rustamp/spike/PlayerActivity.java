package com.rustamp.spike;

import android.app.NativeActivity;
import android.os.Bundle;

/**
 * The player's window: {@link NativeActivity} with one thing added.
 *
 * <p>All the drawing and input still happens in Rust through the NDK; this
 * exists only because something has to run <em>before</em> the native glue
 * starts up, and a framework class gives nowhere to stand.
 *
 * <p>cpal reaches the JVM through the {@code ndk_context} crate, which
 * {@code android-activity} installs when this activity is created. Android
 * Auto never creates it - it binds {@link PlayerService} directly - so the
 * service installs one itself, or audio aborts the process. The glue's install
 * asserts that nothing got there first, so whatever the service put in has to
 * be handed back here, before {@code super.onCreate} sets the glue going.
 */
public class PlayerActivity extends NativeActivity {

    static {
        // NativeActivity loads this from the manifest's `android.app.lib_name`,
        // but not until super.onCreate - and the call below needs it first.
        // Loading it twice is a no-op, not a second copy.
        System.loadLibrary("main");
    }

    /** Release an android context the service installed, if it installed one. */
    private static native void nativeActivityStarting();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Before super: that call is what reaches ANativeActivity_onCreate,
        // and by the time it returns the glue has already tried to install.
        nativeActivityStarting();
        super.onCreate(savedInstanceState);
    }
}

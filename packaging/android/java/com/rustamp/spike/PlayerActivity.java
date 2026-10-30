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

    /** Tell the event loop to finish, before super.onDestroy waits for it. */
    private static native void nativeActivityDestroying();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Before super: that call is what reaches ANativeActivity_onCreate,
        // and by the time it returns the glue has already tried to install.
        nativeActivityStarting();
        super.onCreate(savedInstanceState);
    }

    /**
     * The top and bottom of the surface that are not ours to draw in: the
     * camera cutout above, the navigation bar or gesture handle below.
     *
     * <p>Called from Rust. winit 0.30 does not forward Android's inset
     * changes either - that handler is another
     * {@code warn!("TODO: handle Android InsetsChanged notification")} - so
     * the player asks for them itself when its surface appears or resizes.
     *
     * @return {@code {top, bottom}} in pixels; zeroes if the view is not
     *     attached yet, which simply centres on the whole surface as before.
     */
    public int[] safeInsets() {
        android.view.WindowInsets insets = getWindow().getDecorView().getRootWindowInsets();
        if (insets == null) {
            return new int[] {0, 0};
        }
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets bars = insets.getInsets(
                    android.view.WindowInsets.Type.systemBars()
                            | android.view.WindowInsets.Type.displayCutout());
            return new int[] {bars.top, bars.bottom};
        }
        // Deprecated, and the only thing that works below API 30.
        return new int[] {
            insets.getSystemWindowInsetTop(), insets.getSystemWindowInsetBottom()
        };
    }

    @Override
    protected void onDestroy() {
        // super.onDestroy blocks this thread until android_main returns, and
        // winit 0.30 ignores the Destroy event entirely - its handler is a
        // `warn!("TODO: forward onDestroy notification to application")` - so
        // the loop would run on and this thread would wait for it forever.
        //
        // Normally that is invisible, because Android kills a process whose
        // last activity has gone. RustAmp holds a foreground service, so the
        // process survives, and the wedged main thread took the whole app
        // with it: nothing could start it again short of a force-stop.
        //
        // Asking the loop to finish first means android_main returns and
        // super.onDestroy comes back.
        nativeActivityDestroying();
        super.onDestroy();
    }
}

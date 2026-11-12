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

    /** Hand a name the user typed back to the player. */
    private static native void nativeCollectionNamed(String name);

    /**
     * Whether the app may write files in shared storage that it did not
     * create - a playlist copied over from the desktop, say.
     *
     * <p>Always true below API 30, where scoped storage did not yet police
     * this.
     */
    public boolean hasAllFilesAccess() {
        if (android.os.Build.VERSION.SDK_INT < 30) {
            return true;
        }
        return android.os.Environment.isExternalStorageManager();
    }

    /**
     * Open the Settings page where "All files access" is turned on.
     *
     * <p>Not a runtime permission: there is no dialog to show and no result
     * to wait for, so this opens the screen and the player checks again
     * later. The per-app screen is the polite one; the list of every app is
     * the fallback for a device that does not offer it.
     */
    public void requestAllFilesAccess() {
        runOnUiThread(() -> {
            if (android.os.Build.VERSION.SDK_INT < 30) {
                return;
            }
            try {
                startActivity(new android.content.Intent(
                        android.provider.Settings
                                .ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        android.net.Uri.parse("package:" + getPackageName())));
            } catch (Throwable t) {
                try {
                    startActivity(new android.content.Intent(
                            android.provider.Settings
                                    .ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                } catch (Throwable t2) {
                    android.util.Log.e("RustAmp", "no All files access screen to open", t2);
                }
            }
        });
    }

    /**
     * Ask for a collection's name.
     *
     * <p>The skin has no text field — it is a bitmap of Winamp's — and a
     * phone has no keyboard until something asks for one, so naming a
     * playlist on the phone needs a real Android dialog. It is the only
     * piece of framework UI in the app, which is why it is this small: one
     * input, one button, and the answer goes straight back to Rust.
     *
     * <p>Called from the player's own thread, so the dialog is posted to the
     * main thread rather than built here. Dismissing it says nothing, which
     * leaves the chosen collection as it was.
     *
     * @param initial what to show in the box, usually the current collection
     */
    public void promptForCollection(final String initial) {
        android.util.Log.i("RustAmp", "promptForCollection(" + initial + ")");
        runOnUiThread(() -> {
            try {
                showCollectionDialog(initial);
            } catch (Throwable t) {
                // An exception here would otherwise take the whole process
                // down from a posted Runnable, losing the playback with it.
                android.util.Log.e("RustAmp", "could not show the dialog", t);
            }
        });
    }

    private void showCollectionDialog(final String initial) {
        {
            final android.widget.EditText input = new android.widget.EditText(this);
            input.setSingleLine(true);
            input.setHint("Collection name");
            if (initial != null) {
                input.setText(initial);
                input.setSelection(input.getText().length());
            }
            // Room to breathe: an EditText dropped straight into a dialog
            // sits against both edges.
            int pad = Math.round(20 * getResources().getDisplayMetrics().density);
            android.widget.FrameLayout frame = new android.widget.FrameLayout(this);
            frame.setPadding(pad, pad / 2, pad, 0);
            frame.addView(input);

            new android.app.AlertDialog.Builder(this)
                    .setTitle("Collect into")
                    .setMessage("Tracks you add go to this playlist. "
                            + "An existing name picks that one.")
                    .setView(frame)
                    .setPositiveButton("OK", (dialog, which) -> {
                        String name = input.getText().toString().trim();
                        if (!name.isEmpty()) {
                            nativeCollectionNamed(name);
                        }
                    })
                    .setNegativeButton("Cancel", null)
                    .show();

            input.requestFocus();
            android.view.inputmethod.InputMethodManager ime =
                    getSystemService(android.view.inputmethod.InputMethodManager.class);
            if (ime != null) {
                ime.showSoftInput(input, android.view.inputmethod.InputMethodManager.SHOW_IMPLICIT);
            }
            android.util.Log.i("RustAmp", "collection dialog shown");
        }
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

package com.rustamp.spike;

import android.app.Activity;
import android.content.ComponentName;
import android.media.browse.MediaBrowser;
import android.media.session.MediaController;
import android.os.Bundle;
import android.util.Log;

import java.util.List;

/**
 * A stand-in for the car, so the browse tree can be tested without one.
 *
 * <p>Android Auto's Desktop Head Unit needs the Android Auto app on the
 * device, which a Play-Store-less emulator image cannot have. This drives
 * {@link PlayerService} through exactly the same public API the car uses -
 * connect a {@code MediaBrowser}, read the root, subscribe to its children,
 * descend into a folder, then {@code playFromMediaId} - and logs each step
 * under the {@code RustAmpBrowse} tag.
 *
 * <p>It proves the contract, not the integration: a real car or the DHU is
 * still the only way to know Android Auto itself is happy.
 */
public class BrowseTestActivity extends Activity {

    private static final String TAG = "RustAmpBrowse";

    private MediaBrowser browser;

    /**
     * One media id to play, instead of walking the tree.
     *
     * <p>{@code adb shell am start -n com.rustamp.spike/.BrowseTestActivity
     * -e play "rustamp:playlist:Road trip"} - which reaches the parts of the
     * tree the walk does not, and works with the phone locked, where driving
     * the head unit by hand does not.
     */
    private static final String EXTRA_PLAY = "play";

    /**
     * One custom action to send, for the buttons the car draws beside the
     * transport: {@code -e action com.rustamp.spike.COLLECT}.
     */
    private static final String EXTRA_ACTION = "action";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        browser = new MediaBrowser(
                this,
                new ComponentName(this, PlayerService.class),
                new MediaBrowser.ConnectionCallback() {
                    @Override
                    public void onConnected() {
                        Log.i(TAG, "connected, root id = " + browser.getRoot());
                        if (!dispatch()) {
                            subscribe(browser.getRoot(), 0);
                        }
                    }

                    @Override
                    public void onConnectionFailed() {
                        // What a rejected onGetRoot looks like from outside.
                        Log.e(TAG, "connection REFUSED by the service");
                    }
                },
                null);
        browser.connect();
    }

    private void subscribe(String mediaId, int depth) {
        browser.subscribe(mediaId, new MediaBrowser.SubscriptionCallback() {
            @Override
            public void onChildrenLoaded(String parentId, List<MediaBrowser.MediaItem> children) {
                Log.i(TAG, "children of [" + parentId + "] = " + children.size());

                String firstFolder = null;
                String firstTrack = null;
                for (MediaBrowser.MediaItem item : children) {
                    Log.i(TAG, (item.isBrowsable() ? "  [DIR ] " : "  [SONG] ")
                            + item.getDescription().getTitle()
                            + "   id=" + item.getMediaId());
                    if (item.isBrowsable() && firstFolder == null) {
                        firstFolder = item.getMediaId();
                    }
                    if (item.isPlayable() && firstTrack == null) {
                        firstTrack = item.getMediaId();
                    }
                }

                // One level down, to show that a media id round-trips.
                if (depth == 0 && firstFolder != null) {
                    Log.i(TAG, "descending into " + firstFolder);
                    subscribe(firstFolder, depth + 1);
                }

                if (firstTrack != null) {
                    Log.i(TAG, "playFromMediaId " + firstTrack);
                    new MediaController(BrowseTestActivity.this, browser.getSessionToken())
                            .getTransportControls()
                            .playFromMediaId(firstTrack, null);
                }
            }

            @Override
            public void onError(String parentId) {
                Log.e(TAG, "subscribe failed for " + parentId);
            }
        });
    }

    /**
     * Carry out what the intent asked for, if it asked for anything.
     *
     * @return whether it did, so the caller can fall back to walking the tree
     */
    private boolean dispatch() {
        String play = getIntent().getStringExtra(EXTRA_PLAY);
        String action = getIntent().getStringExtra(EXTRA_ACTION);
        if (play == null && action == null) {
            return false;
        }
        MediaController controller = new MediaController(this, browser.getSessionToken());
        if (play != null) {
            Log.i(TAG, "playFromMediaId " + play);
            controller.getTransportControls().playFromMediaId(play, null);
        }
        if (action != null) {
            Log.i(TAG, "sendCustomAction " + action);
            controller.getTransportControls().sendCustomAction(action, null);
        }
        return true;
    }

    /**
     * Run again when it is already on top.
     *
     * <p>Needs {@code am start --activity-single-top}: without that flag the
     * launch only brings the existing task forward and the intent is never
     * delivered anywhere, which looks exactly like the action being dropped
     * on the floor.
     */
    @Override
    protected void onNewIntent(android.content.Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (browser != null && browser.isConnected()) {
            dispatch();
        }
    }

    @Override
    protected void onDestroy() {
        if (browser != null) {
            browser.disconnect();
        }
        super.onDestroy();
    }
}

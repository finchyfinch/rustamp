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
                        subscribe(browser.getRoot(), 0);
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

    @Override
    protected void onDestroy() {
        if (browser != null) {
            browser.disconnect();
        }
        super.onDestroy();
    }
}

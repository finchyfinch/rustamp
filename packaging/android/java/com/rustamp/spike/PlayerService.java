package com.rustamp.spike;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.IBinder;

/**
 * Keeps RustAmp playing when it is not on screen.
 *
 * <p>Android stops an app's audio soon after its last activity goes away
 * unless the process is holding a foreground service, so this is not optional
 * for a music player. It is the only Java in the APK: everything else runs
 * through NativeActivity and the NDK.
 *
 * <p>The service does not own the audio. The cpal stream lives in the same
 * process on its own thread, so all this has to do is exist, be foreground,
 * and carry the MediaSession that gives the user somewhere to press pause.
 *
 * <p>Transport events arrive from two places - the notification's own buttons
 * and the MediaSession, which is what headset buttons and the lock screen talk
 * to - and both are funnelled into {@link #nativeTransport} so the Rust side
 * sees one kind of event.
 */
public class PlayerService extends Service {

    private static final String CHANNEL = "rustamp.playback";
    private static final int NOTIFICATION_ID = 1;

    /** Must match the Action enum on the Rust side. */
    public static final int PLAY = 1;
    public static final int PAUSE = 2;
    public static final int STOP = 3;
    public static final int NEXT = 4;
    public static final int PREV = 5;

    private static final String ACTION_PREFIX = "com.rustamp.spike.action.";

    static {
        // NativeActivity has normally loaded this already; when it has, this
        // is a no-op rather than a second copy.
        System.loadLibrary("main");
    }

    /** Implemented in Rust, which queues the action for its event loop. */
    private static native void nativeTransport(int action);

    /** The running instance, so Rust can push state in without a binder. */
    private static PlayerService instance;

    private MediaSession session;
    private boolean playing;
    private String title = "RustAmp";

    // ------------------------------------------------------------ lifecycle

    @Override
    public void onCreate() {
        super.onCreate();
        instance = this;

        NotificationManager nm = getSystemService(NotificationManager.class);
        // IMPORTANCE_LOW: a transport notification should be silent.
        NotificationChannel channel =
                new NotificationChannel(CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW);
        channel.setShowBadge(false);
        nm.createNotificationChannel(channel);

        session = new MediaSession(this, "RustAmp");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { nativeTransport(PLAY); }
            @Override public void onPause() { nativeTransport(PAUSE); }
            @Override public void onStop() { nativeTransport(STOP); }
            @Override public void onSkipToNext() { nativeTransport(NEXT); }
            @Override public void onSkipToPrevious() { nativeTransport(PREV); }
        });
        session.setActive(true);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? null : intent.getAction();
        if (action != null && action.startsWith(ACTION_PREFIX)) {
            nativeTransport(Integer.parseInt(action.substring(ACTION_PREFIX.length())));
        }

        // startForegroundService gives us about five seconds to get here
        // before the system kills the process, so it happens on every start
        // rather than only the first.
        startForeground(
                NOTIFICATION_ID,
                buildNotification(),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        if (session != null) {
            session.setActive(false);
            session.release();
            session = null;
        }
        instance = null;
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null; // Started, not bound.
    }

    // ------------------------------------------------------- called by Rust

    public static void start(Context context) {
        context.startForegroundService(new Intent(context, PlayerService.class));
    }

    public static void stop(Context context) {
        context.stopService(new Intent(context, PlayerService.class));
    }

    /** Push the current transport state into the session and notification. */
    public static void updateState(boolean isPlaying, String trackTitle, long posMs, long durMs) {
        PlayerService self = instance;
        if (self == null) {
            return;
        }
        self.playing = isPlaying;
        self.title = trackTitle == null || trackTitle.isEmpty() ? "RustAmp" : trackTitle;
        self.publish(posMs, durMs);
    }

    // --------------------------------------------------------------- detail

    private void publish(long posMs, long durMs) {
        if (session == null) {
            return;
        }
        session.setPlaybackState(new PlaybackState.Builder()
                .setActions(PlaybackState.ACTION_PLAY
                        | PlaybackState.ACTION_PAUSE
                        | PlaybackState.ACTION_PLAY_PAUSE
                        | PlaybackState.ACTION_STOP
                        | PlaybackState.ACTION_SKIP_TO_NEXT
                        | PlaybackState.ACTION_SKIP_TO_PREVIOUS)
                .setState(
                        playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED,
                        posMs,
                        playing ? 1.0f : 0.0f)
                .build());

        session.setMetadata(new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, "RustAmp")
                .putLong(MediaMetadata.METADATA_KEY_DURATION, durMs)
                .build());

        getSystemService(NotificationManager.class)
                .notify(NOTIFICATION_ID, buildNotification());
    }

    private PendingIntent transportIntent(int action) {
        Intent intent = new Intent(this, PlayerService.class)
                .setAction(ACTION_PREFIX + action);
        // FLAG_IMMUTABLE is required from API 31 and harmless before it.
        return PendingIntent.getService(
                this, action, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification buildNotification() {
        Notification.Action toggle = playing
                ? new Notification.Action.Builder(
                        Icon_PAUSE, "Pause", transportIntent(PAUSE)).build()
                : new Notification.Action.Builder(
                        Icon_PLAY, "Play", transportIntent(PLAY)).build();

        return new Notification.Builder(this, CHANNEL)
                .setContentTitle(title)
                .setContentText("RustAmp")
                .setSmallIcon(android.R.drawable.ic_media_play)
                .addAction(new Notification.Action.Builder(
                        Icon_PREV, "Previous", transportIntent(PREV)).build())
                .addAction(toggle)
                .addAction(new Notification.Action.Builder(
                        Icon_NEXT, "Next", transportIntent(NEXT)).build())
                .setStyle(new Notification.MediaStyle()
                        .setMediaSession(session.getSessionToken())
                        .setShowActionsInCompactView(0, 1, 2))
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setOngoing(playing)
                .build();
    }

    // The APK ships no resources of its own, so the notification borrows the
    // framework's own media icons rather than drawing any.
    private static final android.graphics.drawable.Icon Icon_PLAY =
            android.graphics.drawable.Icon.createWithResource(
                    "android", android.R.drawable.ic_media_play);
    private static final android.graphics.drawable.Icon Icon_PAUSE =
            android.graphics.drawable.Icon.createWithResource(
                    "android", android.R.drawable.ic_media_pause);
    private static final android.graphics.drawable.Icon Icon_NEXT =
            android.graphics.drawable.Icon.createWithResource(
                    "android", android.R.drawable.ic_media_next);
    private static final android.graphics.drawable.Icon Icon_PREV =
            android.graphics.drawable.Icon.createWithResource(
                    "android", android.R.drawable.ic_media_previous);
}

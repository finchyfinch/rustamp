package com.rustamp.spike;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.BroadcastReceiver;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.media.AudioDeviceCallback;
import android.media.AudioDeviceInfo;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.MediaDescription;
import android.media.MediaMetadata;
import android.media.browse.MediaBrowser;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Bundle;
import android.service.media.MediaBrowserService;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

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
 *
 * <p>It is also the {@code MediaBrowserService} Android Auto browses. The
 * browse tree is not held here: {@link #nativeBrowse} asks Rust to read the
 * directory fresh each time, so the car and the on-screen file browser cannot
 * drift apart, and nothing has to be kept in sync across the JNI boundary.
 */
public class PlayerService extends MediaBrowserService {

    private static final String CHANNEL = "rustamp.playback";
    private static final int NOTIFICATION_ID = 1;

    /** Must match the Action enum on the Rust side. */
    public static final int PLAY = 1;
    public static final int PAUSE = 2;
    public static final int STOP = 3;
    public static final int NEXT = 4;
    public static final int PREV = 5;

    /** Must match the Focus enum on the Rust side. */
    public static final int FOCUS_GAIN = 1;
    public static final int FOCUS_LOSS = 2;
    public static final int FOCUS_LOSS_TRANSIENT = 3;
    public static final int FOCUS_DUCK = 4;

    private static final String ACTION_PREFIX = "com.rustamp.spike.action.";

    /**
     * The shuffle button offered to the car, named by what pressing it does.
     *
     * <p>A custom action because the framework MediaSession has no shuffle
     * mode at all - {@code setShuffleMode} and {@code ACTION_SET_SHUFFLE_MODE}
     * exist only in the AndroidX compat library, which this Gradle-free APK
     * does not carry. Android Auto draws custom actions on its now-playing
     * screen, so this is the one way to put shuffle in front of the driver.
     */
    private static final String SHUFFLE_ON = "com.rustamp.spike.SHUFFLE_ON";
    private static final String SHUFFLE_OFF = "com.rustamp.spike.SHUFFLE_OFF";

    /**
     * "Keep this one": put the playing track into the chosen collection.
     *
     * <p>A second custom action, for the same reason as shuffle — the
     * framework session has no notion of a playlist you add to, so the only
     * way to offer it on a car's now-playing screen is to draw our own
     * button.
     */
    private static final String COLLECT = "com.rustamp.spike.COLLECT";

    /**
     * What the session says it can do. PLAY_FROM_MEDIA_ID is the one the car
     * needs: without it, tapping a track in the browse tree is refused before
     * the callback is ever reached.
     */
    private static final long TRANSPORT_ACTIONS =
            PlaybackState.ACTION_PLAY
                    | PlaybackState.ACTION_PAUSE
                    | PlaybackState.ACTION_PLAY_PAUSE
                    | PlaybackState.ACTION_STOP
                    | PlaybackState.ACTION_SKIP_TO_NEXT
                    | PlaybackState.ACTION_SKIP_TO_PREVIOUS
                    | PlaybackState.ACTION_PLAY_FROM_MEDIA_ID;

    static {
        // NativeActivity has normally loaded this already; when it has, this
        // is a no-op rather than a second copy.
        System.loadLibrary("main");
    }

    /** Implemented in Rust, which queues the action for the playback pump. */
    private static native void nativeTransport(int action);

    /**
     * Hand Rust the JVM and this class.
     *
     * <p>Everything else Rust calls into Java with goes through the activity:
     * it reads the VM off the NativeActivity and loads classes through that
     * activity's class loader. The car binds this service without ever
     * opening the player's window, so in that process there is no activity to
     * go through - and a thread Rust attaches itself gets the system class
     * loader, which cannot see app classes. A static native method is handed
     * its own class, so this one call supplies both.
     *
     * <p>It also hands over the application context, which is what cpal needs
     * to open an audio stream at all.
     */
    private static native void nativeAttach(Object applicationContext);

    /**
     * Ask Rust for the children of a media id.
     *
     * <p>Returns one string per entry, each {@code "B|path|title"} for a
     * folder or {@code "P|path|title"} for a track. An empty media id means
     * the Music root. A flat encoding rather than a parcelable because this
     * crosses JNI, where one string array is far less to get wrong.
     */
    private static native String[] nativeBrowse(String mediaId);

    /** Ask Rust to play this file. */
    private static native void nativePlayPath(String path);

    /**
     * Tell Rust which way the shuffle button in the car was moved.
     *
     * <p>A state rather than a toggle: the car draws the button from what the
     * session was last told, so a flip crossing with a push would leave the
     * two disagreeing about which way shuffle is.
     */
    private static native void nativeSetShuffle(boolean on);

    /** Add the playing track to the chosen collection. */
    private static native void nativeCollect();

    /** Tell Rust the system gave audio focus away, or handed it back. */
    private static native void nativeAudioFocus(int change);

    /** Tell Rust the set of audio output devices changed. */
    private static native void nativeOutputChanged();

    /** The media id the car starts from. */
    private static final String ROOT_ID = "__root__";

    /**
     * Who may browse. The service has to be exported for the car to reach it,
     * which means anything on the device can try; only these get an answer.
     */
    private static final List<String> ALLOWED_BROWSERS = Arrays.asList(
            "com.rustamp.spike",                          // our own harness
            "com.google.android.projection.gearhead",      // Android Auto
            "com.google.android.carassistant",
            "com.google.android.autosimulator",
            "com.google.android.googlequicksearchbox");    // Assistant

    /** The running instance, so Rust can push state in without a binder. */
    private static PlayerService instance;

    private MediaSession session;
    private boolean playing;
    /** Whether Rust is shuffling, so the car's button can show which way. */
    private boolean shuffle;
    /** The collection tracks are added to, so the car's button can name it. */
    private String collection;
    /** Whether a track has just gone in, so the button can show a tick. */
    private boolean collected;
    private String title = "RustAmp";
    private String artist = "";
    private String album = "";
    /**
     * The cover published for the current track: its own where it has one,
     * and the placeholder where it has not.
     */
    private Bitmap artwork;
    /**
     * RustAmp's icon, shown for a track with no cover of its own.
     *
     * <p>Static, so it outlives any one service instance - Rust sends it once
     * and would not know to send it again. Null only in the moment before
     * that first call.
     */
    private static Bitmap placeholder;
    /** Whether startForeground has been called, so it is only called once. */
    private boolean foreground;
    /** Built once and reused, because abandoning needs the same object. */
    private AudioFocusRequest focusRequest;
    private AudioDeviceCallback deviceCallback;
    private BroadcastReceiver noisyReceiver;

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

        // Before the session exists, so a transport event arriving early
        // has somewhere to go. The application context rather than the
        // service: cpal holds on to it, and it has to outlive us.
        nativeAttach(getApplicationContext());

        session = new MediaSession(this, "RustAmp");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { nativeTransport(PLAY); }
            @Override public void onPause() { nativeTransport(PAUSE); }
            @Override public void onStop() { nativeTransport(STOP); }
            @Override public void onSkipToNext() { nativeTransport(NEXT); }
            @Override public void onSkipToPrevious() { nativeTransport(PREV); }

            /** The shuffle button on the car's now-playing screen. */
            @Override public void onCustomAction(String action, Bundle extras) {
                if (SHUFFLE_ON.equals(action)) {
                    nativeSetShuffle(true);
                } else if (SHUFFLE_OFF.equals(action)) {
                    nativeSetShuffle(false);
                } else if (COLLECT.equals(action)) {
                    nativeCollect();
                } else {
                    android.util.Log.w("RustAmp", "unknown custom action " + action);
                }
            }

            /**
             * Tapping a row in the car. The media id is a track, a folder, or
             * one of the play-all commands; Rust reads which.
             */
            @Override public void onPlayFromMediaId(String mediaId, Bundle extras) {
                // Logged from Java on purpose: android_logger is initialised
                // by android_main, so in a process the car bound without ever
                // opening the player's window, the Rust side's own logging
                // goes nowhere.
                android.util.Log.i("RustAmp", "car asked to play " + mediaId);
                if (mediaId != null && !mediaId.isEmpty() && !ROOT_ID.equals(mediaId)) {
                    nativePlayPath(mediaId);
                }
            }
        });
        // What the lock screen, the notification and the car mean by "open
        // the app". Without it there is nothing behind the mini player, which
        // is all the phone shows when the car started us.
        session.setSessionActivity(openAppIntent());
        session.setActive(true);

        // A session with no state at all advertises no actions, and the car
        // will not send a tap to one - it answers "could not load your
        // selection" instead. The car binds this service directly, without
        // ever opening the player's window, so the first state has to be
        // published here rather than waiting for the event loop's first push.
        session.setPlaybackState(withCustomActions(new PlaybackState.Builder()
                .setActions(TRANSPORT_ACTIONS)
                .setState(PlaybackState.STATE_STOPPED, 0L, 0.0f))
                .build());

        watchAudioRouting();

        // MediaBrowserService hands this token to every client that connects,
        // which is how the car finds the transport controls.
        setSessionToken(session.getSessionToken());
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
        foreground = true;
        return START_STICKY;
    }

    /**
     * Follow the audio output as it changes underneath us.
     *
     * <p>Two different things, and both are needed. BECOMING_NOISY is the
     * broadcast Android sends when sound is about to fall back to the phone
     * speaker - unplugging from the car, pulling out headphones - and the
     * expected answer is to pause rather than start blaring. The device
     * callback is what says the route itself changed, which is when the cpal
     * stream has to be rebuilt: it stays bound to the device it was opened
     * on, so otherwise playback carries on into a device that is gone.
     */
    private void watchAudioRouting() {
        noisyReceiver = new BroadcastReceiver() {
            @Override public void onReceive(android.content.Context c, Intent i) {
                android.util.Log.i("RustAmp", "audio becoming noisy; pausing");
                nativeTransport(PAUSE);
            }
        };
        registerReceiver(
                noisyReceiver, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));

        deviceCallback = new AudioDeviceCallback() {
            @Override public void onAudioDevicesAdded(AudioDeviceInfo[] added) {
                android.util.Log.i("RustAmp", "audio devices added: " + added.length);
                nativeOutputChanged();
            }

            @Override public void onAudioDevicesRemoved(AudioDeviceInfo[] removed) {
                android.util.Log.i("RustAmp", "audio devices removed: " + removed.length);
                nativeOutputChanged();
            }
        };
        // Null handler: delivered on the main thread, which only queues for
        // the playback pump anyway.
        getSystemService(AudioManager.class).registerAudioDeviceCallback(deviceCallback, null);
    }

    @Override
    public void onDestroy() {
        if (noisyReceiver != null) {
            unregisterReceiver(noisyReceiver);
            noisyReceiver = null;
        }
        if (deviceCallback != null) {
            getSystemService(AudioManager.class).unregisterAudioDeviceCallback(deviceCallback);
            deviceCallback = null;
        }
        if (session != null) {
            session.setActive(false);
            session.release();
            session = null;
        }
        instance = null;
        super.onDestroy();
    }

    // --------------------------------------------------------- browse tree

    @Override
    public BrowserRoot onGetRoot(String clientPackage, int clientUid, Bundle rootHints) {
        if (!ALLOWED_BROWSERS.contains(clientPackage)) {
            // null means "no". Returning a root to anything that asks would
            // hand a listing of the user's music to any app on the device.
            android.util.Log.w("RustAmp", "refused browse from " + clientPackage);
            return null;
        }
        return new BrowserRoot(ROOT_ID, null);
    }

    @Override
    public void onLoadChildren(String parentId, Result<List<MediaBrowser.MediaItem>> result) {
        // The root's media id is a sentinel; everything below it is a real
        // path, which Rust resolves against the Music folder.
        String path = ROOT_ID.equals(parentId) ? "" : parentId;

        String[] entries;
        try {
            entries = nativeBrowse(path);
        } catch (Throwable t) {
            android.util.Log.e("RustAmp", "browse failed for " + path, t);
            result.sendResult(new ArrayList<>());
            return;
        }

        List<MediaBrowser.MediaItem> items = new ArrayList<>();
        if (entries != null) {
            for (String entry : entries) {
                MediaBrowser.MediaItem item = parseEntry(entry);
                if (item != null) {
                    items.add(item);
                }
            }
        }
        android.util.Log.i("RustAmp", "browse " + parentId + " -> " + items.size() + " items");
        result.sendResult(items);
    }

    /** Turn one {@code "B|path|title"} line from Rust into a MediaItem. */
    private static MediaBrowser.MediaItem parseEntry(String entry) {
        if (entry == null) {
            return null;
        }
        // Split into exactly three, so a title containing '|' survives.
        String[] parts = entry.split("\\|", 3);
        if (parts.length < 3) {
            return null;
        }
        boolean browsable = "B".equals(parts[0]);
        MediaDescription description = new MediaDescription.Builder()
                .setMediaId(parts[1])
                .setTitle(parts[2])
                .build();
        return new MediaBrowser.MediaItem(
                description,
                browsable
                        ? MediaBrowser.MediaItem.FLAG_BROWSABLE
                        : MediaBrowser.MediaItem.FLAG_PLAYABLE);
    }

    // ------------------------------------------------------- called by Rust

    public static void start(Context context) {
        context.startForegroundService(new Intent(context, PlayerService.class));
    }

    public static void stop(Context context) {
        context.stopService(new Intent(context, PlayerService.class));
    }

    /** Push the current transport state into the session and notification. */
    public static void updateState(
            boolean isPlaying,
            String trackTitle,
            String trackArtist,
            String trackAlbum,
            long posMs,
            long durMs,
            boolean isShuffling,
            String collectInto,
            boolean justCollected) {
        PlayerService self = instance;
        if (self == null) {
            return;
        }
        self.playing = isPlaying;
        self.title = trackTitle == null || trackTitle.isEmpty() ? "RustAmp" : trackTitle;
        self.artist = trackArtist == null ? "" : trackArtist;
        self.album = trackAlbum == null ? "" : trackAlbum;
        self.shuffle = isShuffling;
        self.collection = collectInto == null || collectInto.isEmpty() ? null : collectInto;
        self.collected = justCollected;
        self.publish(posMs, durMs);
    }

    /**
     * The cover for the current track, as the encoded bytes Rust read out of
     * the file, or null for a track with no artwork.
     *
     * <p>Decoded here and kept, because the same bitmap is handed to the
     * session and the notification on every heartbeat and re-decoding a JPEG
     * five times a minute to say nothing new would be silly.
     */
    public static void setArtwork(byte[] encoded) {
        PlayerService self = instance;
        if (self == null) {
            return;
        }
        if (encoded == null || encoded.length == 0) {
            self.artwork = placeholder;
            return;
        }
        try {
            Bitmap decoded = BitmapFactory.decodeByteArray(encoded, 0, encoded.length);
            self.artwork = decoded == null ? placeholder : decoded;
        } catch (Throwable t) {
            // A cover that will not decode is not worth failing playback for.
            android.util.Log.w("RustAmp", "could not decode the cover", t);
            self.artwork = placeholder;
        }
    }

    /**
     * RustAmp's icon, drawn by Rust and kept for every track with no cover.
     *
     * <p>Sent as packed ARGB rather than an encoded image: it is what {@link
     * Bitmap#createBitmap(int[], int, int, Bitmap.Config)} takes, so nothing
     * has to encode a PNG on one side and decode it on the other.
     *
     * <p>Why there is a placeholder at all: a car keeps the last bitmap it was
     * given when the new metadata leaves the art key out, so the previous
     * album's cover lingers over a track that has none. Always publishing a
     * picture gives the car something to swap in.
     */
    public static void setPlaceholderArt(int[] argb, int size) {
        if (argb == null || size <= 0 || argb.length < size * size) {
            return;
        }
        try {
            placeholder = Bitmap.createBitmap(argb, size, size, Bitmap.Config.ARGB_8888);
        } catch (Throwable t) {
            android.util.Log.w("RustAmp", "could not build the placeholder cover", t);
            return;
        }
        // A track may already be playing with nothing shown for it: the
        // service is attached before the first cover is read, so the very
        // first track would otherwise miss the placeholder it asked for.
        PlayerService self = instance;
        if (self != null && self.artwork == null) {
            self.artwork = placeholder;
        }
    }

    /**
     * Go foreground from inside the service.
     *
     * <p>{@link #start} is the activity's way in, and needs a Context the car
     * never gives us. When Android Auto has merely bound this service there
     * is no activity to ask, and audio from a process with no foreground
     * service is stopped shortly after it starts.
     */
    public static void ensureForeground() {
        PlayerService self = instance;
        if (self == null || self.foreground) {
            return;
        }
        try {
            self.startForeground(
                    NOTIFICATION_ID,
                    self.buildNotification(),
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            self.foreground = true;
            android.util.Log.i("RustAmp", "service went foreground for playback");
        } catch (Throwable t) {
            // Android can refuse a foreground start from the background. The
            // music still plays; it is just more likely to be stopped.
            android.util.Log.w("RustAmp", "could not go foreground", t);
        }
    }

    // ---------------------------------------------------------- audio focus

    /**
     * Ask the system for audio focus, so another player stops rather than
     * both being heard at once.
     *
     * <p>Returns true when playback may start. A process with no service
     * behind it - the window opens before the service is up - has nothing to
     * ask with, and silence would be a worse answer than a moment of overlap.
     */
    public static boolean requestAudioFocus() {
        PlayerService self = instance;
        if (self == null) {
            return true;
        }
        AudioManager audio = self.getSystemService(AudioManager.class);
        int result = audio.requestAudioFocus(self.focusRequest());
        boolean granted = result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
        android.util.Log.i("RustAmp", "audio focus " + (granted ? "granted" : "refused"));
        return granted;
    }

    public static void abandonAudioFocus() {
        PlayerService self = instance;
        if (self == null || self.focusRequest == null) {
            return;
        }
        self.getSystemService(AudioManager.class).abandonAudioFocusRequest(self.focusRequest);
    }

    private AudioFocusRequest focusRequest() {
        if (focusRequest == null) {
            focusRequest = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(new AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                            .build())
                    // False: RustAmp turns itself down rather than stopping
                    // for a navigation prompt, which is the whole point of
                    // ducking in a car.
                    .setWillPauseWhenDucked(false)
                    .setOnAudioFocusChangeListener(change -> {
                        int mapped;
                        switch (change) {
                            case AudioManager.AUDIOFOCUS_GAIN:
                                mapped = FOCUS_GAIN;
                                break;
                            case AudioManager.AUDIOFOCUS_LOSS:
                                mapped = FOCUS_LOSS;
                                break;
                            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                                mapped = FOCUS_LOSS_TRANSIENT;
                                break;
                            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK:
                                mapped = FOCUS_DUCK;
                                break;
                            default:
                                return;
                        }
                        android.util.Log.i("RustAmp", "audio focus change " + change);
                        nativeAudioFocus(mapped);
                    })
                    .build();
        }
        return focusRequest;
    }

    // --------------------------------------------------------------- detail

    private void publish(long posMs, long durMs) {
        if (session == null) {
            return;
        }
        session.setPlaybackState(withCustomActions(new PlaybackState.Builder()
                .setActions(TRANSPORT_ACTIONS)
                .setState(
                        playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED,
                        posMs,
                        playing ? 1.0f : 0.0f))
                .build());

        MediaMetadata.Builder metadata = new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, artistOrUnknown())
                .putLong(MediaMetadata.METADATA_KEY_DURATION, durMs);
        // Left out rather than sent blank, so a surface that shows the album
        // draws nothing for an untagged track instead of an empty line.
        if (!album.isEmpty()) {
            metadata.putString(MediaMetadata.METADATA_KEY_ALBUM, album);
        }
        if (artwork != null) {
            // ALBUM_ART is what a car and the lock screen look for; ART is
            // the older key some surfaces still read.
            metadata.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, artwork);
            metadata.putBitmap(MediaMetadata.METADATA_KEY_ART, artwork);
        }
        session.setMetadata(metadata.build());

        getSystemService(NotificationManager.class)
                .notify(NOTIFICATION_ID, buildNotification());
    }

    /**
     * The buttons the car draws beside the transport, in the order they are
     * added: shuffle, then "keep this one".
     *
     * <p>Both are custom actions because the framework session has neither —
     * no shuffle mode, and no notion of a playlist you add to. A head unit
     * shows only the first few, so the order is the priority.
     */
    private PlaybackState.Builder withCustomActions(PlaybackState.Builder state) {
        return withCollectAction(withShuffleAction(state));
    }

    /**
     * Add the "put this track in a collection" button, labelled with where
     * the track would go so the driver can read it without looking twice.
     */
    private PlaybackState.Builder withCollectAction(PlaybackState.Builder state) {
        // A tick for a few seconds after a track goes in. The car draws a
        // custom action as an icon with no label beside it, so swapping the
        // icon is the only way to tell a driver the press landed - the same
        // trick the shuffle button uses to show which way it is set.
        int icon = drawable(collected ? "ic_collect_done" : "ic_collect");
        if (icon == 0) {
            android.util.Log.w("RustAmp", "no collect icon; the car gets no add button");
            return state;
        }
        // Nothing chosen yet still gets a button: pressing it starts a
        // collection rather than refusing, which is the only sensible answer
        // to "keep this one" from someone who is driving.
        String name = collection == null ? "Favourites" : collection;
        return state.addCustomAction(new PlaybackState.CustomAction.Builder(
                        COLLECT,
                        collected ? "Added to " + name : "Add to " + name,
                        icon)
                .build());
    }

    /**
     * Add the shuffle button, named and drawn by the state it would move to.
     *
     * <p>The icon has to come from this package's own resources - a custom
     * action's icon id is resolved against the session's owner - and the APK
     * has no generated {@code R} class, so it is looked up by name.
     */
    private PlaybackState.Builder withShuffleAction(PlaybackState.Builder state) {
        int icon = drawable(shuffle ? "ic_shuffle_on" : "ic_shuffle");
        if (icon == 0) {
            // A custom action whose icon will not resolve is dropped by the
            // car, so say so rather than leaving a button that silently
            // never appears.
            android.util.Log.w("RustAmp", "no shuffle icon; the car gets no shuffle button");
            return state;
        }
        return state.addCustomAction(new PlaybackState.CustomAction.Builder(
                        shuffle ? SHUFFLE_OFF : SHUFFLE_ON,
                        shuffle ? "Shuffle off" : "Shuffle on",
                        icon)
                .build());
    }

    /**
     * The artist as the car and the notification show it.
     *
     * <p>An untagged track used to show "RustAmp" here, which reads as though
     * the player wrote the song. Saying the artist is unknown is the honest
     * answer, and the one every other player gives.
     */
    private String artistOrUnknown() {
        return artist.isEmpty() ? UNKNOWN_ARTIST : artist;
    }

    private static final String UNKNOWN_ARTIST = "Unknown Artist";

    private int drawable(String name) {
        return getResources().getIdentifier(name, "drawable", getPackageName());
    }

    /**
     * Open the player's own window.
     *
     * <p>This is the answer to "the car started RustAmp and the phone only
     * has a mini player": a media notification with no content intent is a
     * dead end, and when Android Auto bound this service there is no activity
     * in the process at all. ACTION_MAIN with CATEGORY_LAUNCHER, so an
     * existing task is brought forward rather than a second one stacked on
     * top of it.
     */
    private PendingIntent openAppIntent() {
        Intent intent = new Intent(this, PlayerActivity.class)
                .setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                        | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
        return PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE);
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
                // Tapping the mini player opens the player, which is how the
                // phone gets a full RustAmp when the car started it.
                .setContentIntent(openAppIntent())
                .setContentTitle(title)
                .setContentText(artistOrUnknown())
                .setSubText(album.isEmpty() ? null : album)
                .setLargeIcon(artwork)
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

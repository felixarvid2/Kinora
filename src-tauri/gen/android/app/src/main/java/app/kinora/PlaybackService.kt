package app.kinora

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import org.json.JSONObject

/** What Rust says about the player. */
data class Playing(
  val active: Boolean,
  val paused: Boolean,
  val title: String,
  val subtitle: String,
  val position: Long,
  val duration: Long,
  val speed: Float,
  val hasNext: Boolean,
  val hasPrevious: Boolean,
  val casting: Boolean = false,
  val buffering: Boolean = false,
) {
  companion object {
    fun from(o: JSONObject) = Playing(
      active = o.getBoolean("active"),
      paused = o.optBoolean("paused"),
      title = o.optString("title"),
      subtitle = o.optString("subtitle"),
      position = o.optLong("position"),
      duration = o.optLong("duration", -1),
      speed = o.optDouble("speed", 1.0).toFloat(),
      hasNext = o.optBoolean("hasNext"),
      hasPrevious = o.optBoolean("hasPrevious"),
      casting = o.optBoolean("casting"),
      buffering = o.optBoolean("buffering"),
    )
  }
}

/**
 * Keeps music playing when the app is not on the screen, shows its controls in
 * the notifications, on the lock screen and on headsets, and gives way to
 * calls and other players. Runs only while something is open in the player.
 */
class PlaybackService : Service() {
  private lateinit var session: MediaSession
  private lateinit var audio: AudioManager
  private lateinit var focus: AudioFocusRequest
  private var focused = false
  private var pausedByOthers = false
  private var shown: Playing? = null

  // The phone is the HTTP server and often also the encoder. Keep it
  // running with the display off, only as long as Cast updates arrive.
  private val handler = Handler(Looper.getMainLooper())
  private var cpu: PowerManager.WakeLock? = null
  private var wifi: WifiManager.WifiLock? = null
  private val expireRelay = Runnable { releaseRelay() }

  private fun releaseRelay() {
    handler.removeCallbacks(expireRelay)
    cpu?.takeIf { it.isHeld }?.release()
    wifi?.takeIf { it.isHeld }?.release()
  }

  @Suppress("DEPRECATION")
  private fun updateRelay(p: Playing) {
    if (!p.casting || (p.paused && !p.buffering)) {
      releaseRelay()
      return
    }
    handler.removeCallbacks(expireRelay)
    handler.postDelayed(expireRelay, RELAY_LEASE)
    try {
      if (cpu == null) {
        cpu = getSystemService(PowerManager::class.java)
          .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Kinora:CastRelay")
          .apply { setReferenceCounted(false) }
      }
      cpu?.acquire(RELAY_LEASE)
      if (wifi == null) {
        wifi = applicationContext.getSystemService(WifiManager::class.java)
          ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "Kinora:CastRelay")
          ?.apply { setReferenceCounted(false) }
      }
      wifi?.takeUnless { it.isHeld }?.acquire()
    } catch (e: SecurityException) {
      Bridge.event("warning", "Cast relay power policy: $e")
    }
  }

  private val unplugged = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      if (latest?.casting != true) Bridge.event("media", "pause")
    }
  }

  override fun onCreate() {
    super.onCreate()
    running = this
    getSystemService(NotificationManager::class.java).createNotificationChannel(
      NotificationChannel(CHANNEL, getString(R.string.playback_channel), NotificationManager.IMPORTANCE_LOW),
    )
    session = MediaSession(this, "Kinora").apply {
      setCallback(object : MediaSession.Callback() {
        override fun onPlay() = Bridge.event("media", "play")
        override fun onPause() = Bridge.event("media", "pause")
        override fun onStop() = Bridge.event("media", "stop")
        override fun onSkipToNext() = Bridge.event("media", "next")
        override fun onSkipToPrevious() = Bridge.event("media", "previous")
        override fun onFastForward() = Bridge.event("media", "forward")
        override fun onRewind() = Bridge.event("media", "rewind")
        override fun onSeekTo(position: Long) = Bridge.event("media_seek", position.toString())
      })
      isActive = true
    }
    audio = getSystemService(AudioManager::class.java)
    focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
      .setAudioAttributes(
        AudioAttributes.Builder()
          .setUsage(AudioAttributes.USAGE_MEDIA)
          .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
          .build(),
      )
      .setOnAudioFocusChangeListener(::onFocus)
      .build()
    registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val playing = latest
    if (playing == null || !playing.active) {
      // Started and stopped at once: Android still wants to see the notification.
      show(playing ?: EMPTY)
      stopSelf()
    } else {
      apply(playing)
    }
    return START_NOT_STICKY
  }

  private fun onFocus(change: Int) {
    if (latest?.casting == true) return
    when (change) {
      AudioManager.AUDIOFOCUS_GAIN -> if (pausedByOthers) {
        pausedByOthers = false
        Bridge.event("media", "play")
      }
      AudioManager.AUDIOFOCUS_LOSS -> {
        focused = false
        pausedByOthers = false
        Bridge.event("media", "pause")
      }
      AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> if (latest?.paused == false) {
        pausedByOthers = true
        Bridge.event("media", "pause")
      }
    }
  }

  private fun apply(p: Playing) {
    updateRelay(p)
    if (p.casting) {
      // The TV owns the audio. Local app switches must not pause it.
      if (focused) audio.abandonAudioFocusRequest(focus)
      focused = false
      pausedByOthers = false
    } else if (!p.paused && !focused) {
      focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
      // Something that must not be disturbed, such as a call.
      if (!focused) Bridge.event("media", "pause")
    }
    session.setMetadata(
      MediaMetadata.Builder()
        .putString(MediaMetadata.METADATA_KEY_TITLE, p.title)
        .putString(MediaMetadata.METADATA_KEY_ARTIST, p.subtitle)
        .putLong(MediaMetadata.METADATA_KEY_DURATION, p.duration)
        .build(),
    )
    var actions = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or
      PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_STOP or PlaybackState.ACTION_SEEK_TO or
      PlaybackState.ACTION_FAST_FORWARD or PlaybackState.ACTION_REWIND
    if (p.hasNext) actions = actions or PlaybackState.ACTION_SKIP_TO_NEXT
    if (p.hasPrevious) actions = actions or PlaybackState.ACTION_SKIP_TO_PREVIOUS
    session.setPlaybackState(
      PlaybackState.Builder()
        .setActions(actions)
        .setState(
          when {
            p.buffering -> PlaybackState.STATE_BUFFERING
            p.paused -> PlaybackState.STATE_PAUSED
            else -> PlaybackState.STATE_PLAYING
          },
          p.position,
          if (p.paused || p.buffering) 0f else p.speed,
        )
        .build(),
    )
    val before = shown
    val same = before != null && before.paused == p.paused && before.title == p.title &&
      before.subtitle == p.subtitle && before.hasNext == p.hasNext && before.hasPrevious == p.hasPrevious
    if (!same) show(p)
  }

  private fun show(p: Playing) {
    shown = p
    val note = notification(p)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      startForeground(NOTE, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
    } else {
      startForeground(NOTE, note)
    }
  }

  private fun notification(p: Playing): Notification {
    val open = PendingIntent.getActivity(
      this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
    )
    val b = Notification.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_playing)
      .setContentTitle(p.title)
      .setContentText(p.subtitle)
      .setContentIntent(open)
      .setOngoing(!p.paused)
      .setVisibility(Notification.VISIBILITY_PUBLIC)
    var buttons = 0
    fun button(icon: Int, label: Int, what: String) {
      val send = PendingIntent.getService(
        this, what.hashCode(),
        Intent(this, ButtonService::class.java).setAction(what),
        PendingIntent.FLAG_IMMUTABLE,
      )
      b.addAction(
        Notification.Action.Builder(
          android.graphics.drawable.Icon.createWithResource(this, icon), getString(label), send,
        ).build(),
      )
      buttons++
    }
    if (p.hasPrevious) button(android.R.drawable.ic_media_previous, R.string.previous, "previous")
    if (p.paused) {
      button(android.R.drawable.ic_media_play, R.string.play, "play")
    } else {
      button(android.R.drawable.ic_media_pause, R.string.pause, "pause")
    }
    if (p.hasNext) button(android.R.drawable.ic_media_next, R.string.next, "next")
    b.setStyle(
      Notification.MediaStyle()
        .setMediaSession(session.sessionToken)
        .setShowActionsInCompactView(*IntArray(buttons) { it }),
    )
    return b.build()
  }

  /** The app was swiped away. */
  override fun onTaskRemoved(rootIntent: Intent?) {
    Bridge.event("media", "stop")
  }

  override fun onDestroy() {
    running = null
    releaseRelay()
    unregisterReceiver(unplugged)
    audio.abandonAudioFocusRequest(focus)
    session.release()
    super.onDestroy()
  }

  override fun onBind(intent: Intent?): IBinder? = null

  companion object {
    private const val CHANNEL = "playback"
    private const val NOTE = 1
    private const val RELAY_LEASE = 120_000L
    private val EMPTY = Playing(false, true, "Kinora", "", 0, -1, 1f, false, false)
    private var latest: Playing? = null
    private var running: PlaybackService? = null

    /** On the main thread. */
    fun update(context: Context, playing: Playing) {
      latest = playing
      val service = running
      when {
        service != null && playing.active -> service.apply(playing)
        service != null -> service.stopSelf()
        // Playback starts on the user's command in the open app; should Android
        // refuse the service anyway, playback goes on without it.
        playing.active && (!playing.paused || playing.buffering) -> try {
          context.startForegroundService(Intent(context, PlaybackService::class.java))
        } catch (e: IllegalStateException) {
          Bridge.event("warning", "no playback notification: $e")
        }
      }
    }
  }
}

/** The notification's buttons. */
class ButtonService : Service() {
  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    intent?.action?.let { Bridge.event("media", it) }
    stopSelf(startId)
    return START_NOT_STICKY
  }

  override fun onBind(intent: Intent?): IBinder? = null
}

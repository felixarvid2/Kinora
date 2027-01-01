package app.kinora

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.opengl.EGL14
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.Display
import android.view.Surface
import org.json.JSONObject

/** The system remains in charge of the HDMI mode. No disruptive mode
 * switches, forced passthrough or guesses based on a TV's model name. */
internal class TvOutput(context: Context) : DisplayManager.DisplayListener, AudioDeviceCallback() {
  private val displays = context.getSystemService(DisplayManager::class.java)
  private val audio = context.getSystemService(AudioManager::class.java)
  private val main = Handler(Looper.getMainLooper())
  private val changed = Runnable { Bridge.event("tv_output", "") }

  fun start() {
    displays.registerDisplayListener(this, main)
    audio.registerAudioDeviceCallback(this, main)
    refresh()
  }

  fun stop() {
    displays.unregisterDisplayListener(this)
    audio.unregisterAudioDeviceCallback(this)
    main.removeCallbacks(changed)
  }

  private fun refresh() {
    main.removeCallbacks(changed)
    main.postDelayed(changed, 120)
  }

  override fun onDisplayAdded(displayId: Int) = refresh()
  override fun onDisplayChanged(displayId: Int) = refresh()
  override fun onDisplayRemoved(displayId: Int) = refresh()
  override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) = refresh()
  override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = refresh()

  companion object {
    fun formats(context: Context): JSONObject {
      val result = capabilities(context)
      val list = android.media.MediaCodecList(android.media.MediaCodecList.REGULAR_CODECS)
      for (decoder in list.codecInfos.filterNot { it.isEncoder }) {
        for (mime in decoder.supportedTypes.filter { it.startsWith("video/") }) {
          runCatching {
            val video = decoder.getCapabilitiesForType(mime).videoCapabilities ?: return@runCatching
            for (height in listOf(720, 1080, 2160)) {
              if (height > result.optInt(mime) && video.areSizeAndRateSupported(height * 16 / 9, height, 30.0)) {
                result.put(mime, height)
              }
            }
          }
        }
      }
      return result
    }

    fun frameRate(surface: Surface?, millihertz: Int) {
      if (Build.VERSION.SDK_INT < 30 || surface == null || !surface.isValid) return
      val rate = millihertz / 1000f
      val compatibility = if (rate == 0f) Surface.FRAME_RATE_COMPATIBILITY_DEFAULT else Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE
      runCatching {
        if (Build.VERSION.SDK_INT >= 31) {
          surface.setFrameRate(rate, compatibility, Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS)
        } else {
          surface.setFrameRate(rate, compatibility)
        }
      }
    }

    /** Called off the UI thread, once before the player starts and when an
     * attached display or audio route changes. Recheck the window in Rust. */
    @Suppress("DEPRECATION")
    fun capabilities(context: Context): JSONObject {
      val display = context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
      val caps = display?.hdrCapabilities
      val formats = caps?.supportedHdrTypes ?: intArrayOf()
      val pq = Display.HdrCapabilities.HDR_TYPE_HDR10 in formats
      val hlg = Display.HdrCapabilities.HDR_TYPE_HLG in formats
      return JSONObject()
        .put("channels", runCatching { channels(context) }.getOrDefault(2))
        .put("pq", pq)
        .put("hlg", hlg)
        .put("nits", caps?.desiredMaxLuminance?.toInt()?.coerceAtLeast(0) ?: 0)
        .put("ten_bit", (pq || hlg) && Build.VERSION.SDK_INT >= 28 && tenBitWindow)
    }

    private fun channels(context: Context): Int {
      val manager = context.getSystemService(AudioManager::class.java)
      val routes = if (Build.VERSION.SDK_INT >= 33) {
        val attrs = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
          .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build()
        manager.getAudioDevicesForAttributes(attrs)
      } else {
        val outputs = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        // No routed-device query before API 33. Avoid multichannel playback
        // whenever a private listening device might be active.
        if (outputs.any { it.type !in listOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_HDMI,
            AudioDeviceInfo.TYPE_HDMI_ARC, AudioDeviceInfo.TYPE_HDMI_EARC, AudioDeviceInfo.TYPE_TELEPHONY) }) return 2
        outputs.filter { it.type != AudioDeviceInfo.TYPE_BUILTIN_SPEAKER && it.type != AudioDeviceInfo.TYPE_TELEPHONY }
      }
      return routes.minOfOrNull { route ->
        // Only decoded PCM. Dolby/DTS channel counts don't establish
        // support for an equivalent LPCM layout.
        if (route.type !in listOf(AudioDeviceInfo.TYPE_HDMI, AudioDeviceInfo.TYPE_HDMI_ARC,
            AudioDeviceInfo.TYPE_HDMI_EARC, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)) return@minOfOrNull 2
        val masks = if (Build.VERSION.SDK_INT >= 31) {
          route.audioProfiles.filter { it.format == AudioFormat.ENCODING_PCM_16BIT }
            .flatMap { it.channelMasks.toList() }
        } else {
          if (AudioFormat.ENCODING_PCM_16BIT !in route.encodings) return@minOfOrNull 2
          route.channelMasks.toList()
        }
        when {
          AudioFormat.CHANNEL_OUT_7POINT1_SURROUND in masks -> 8
          AudioFormat.CHANNEL_OUT_5POINT1 in masks -> 6
          else -> 2
        }
      } ?: 2
    }

    // Match mpv's EGL configuration exactly. Do not select rgb10_a2 from
    // display capability alone, which can leave the video surface blank.
    private val tenBitWindow by lazy { runCatching { supportsTenBit() }.getOrDefault(false) }

    private fun supportsTenBit(): Boolean {
      val egl = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
      if (egl == EGL14.EGL_NO_DISPLAY || !EGL14.eglInitialize(egl, null, 0, null, 0)) return false
      try {
        val attrs = intArrayOf(
          EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT,
          EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
          EGL14.EGL_RED_SIZE, 10, EGL14.EGL_GREEN_SIZE, 10, EGL14.EGL_BLUE_SIZE, 10,
          EGL14.EGL_ALPHA_SIZE, 2, EGL14.EGL_NONE,
        )
        val configs = arrayOfNulls<android.opengl.EGLConfig>(64)
        val count = IntArray(1)
        if (!EGL14.eglChooseConfig(egl, attrs, 0, configs, 0, configs.size, count, 0)) return false
        val value = IntArray(1)
        return configs.filterNotNull().any { cfg ->
          EGL14.eglGetConfigAttrib(egl, cfg, EGL14.EGL_NATIVE_VISUAL_ID, value, 0) &&
            value[0] == android.graphics.PixelFormat.RGBA_1010102
        }
      } finally {
        EGL14.eglTerminate(egl)
      }
    }
  }
}

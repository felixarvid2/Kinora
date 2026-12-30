package app.kinora

import android.annotation.TargetApi
import android.content.Context
import android.media.AudioManager
import android.media.audiofx.AudioEffect
import android.media.audiofx.DynamicsProcessing
import android.media.audiofx.Equalizer
import android.media.audiofx.LoudnessEnhancer
import android.os.Build

/**
 * libmpv for Android ships without lavfi audio filters. Give its AudioTrack
 * our own session ID. Never attach an effect to the global mix (session 0).
 * A device may lack an effect or refuse control. In that case the caller can
 * keep the previous setting and explain which output is unavailable.
 */
internal class PlaybackAudio(context: Context) {
  val session = runCatching {
    context.getSystemService(AudioManager::class.java).generateAudioSessionId()
  }.getOrDefault(-1)

  private var current: AudioEffect? = null
  private var mode = "original"

  @Synchronized
  fun select(next: String): Boolean {
    if (mode == next && (next == "original" || runCatching { current?.hasControl() }.getOrNull() == true)) return true
    if (session <= 0 && next != "original") return false
    val effect = when (next) {
      "original" -> null
      "dialogue" -> create { dialogue() } ?: return false
      "night" -> {
        val compressor = if (Build.VERSION.SDK_INT >= 28) create { compressor() } else null
        // Android 8 and some TVs have only the older built-in compressor.
        compressor ?: create { LoudnessEnhancer(session).configure { setTargetGain(400) } } ?: return false
      }
      else -> return false
    }
    runCatching { current?.release() }
    current = effect
    mode = next
    return true
  }

  private fun create(make: () -> AudioEffect) = try {
    make()
  } catch (_: RuntimeException) {
    null
  }

  private fun <T : AudioEffect> T.configure(adjust: T.() -> Unit): T {
    try {
      adjust()
      check(setEnabled(true) == AudioEffect.SUCCESS)
      return this
    } catch (e: RuntimeException) {
      release()
      throw e
    }
  }

  private fun dialogue() = Equalizer(0, session).configure {
    val range = bandLevelRange
    for (i in 0 until numberOfBands.toInt()) {
      val band = i.toShort()
      val frequency = getCenterFreq(band) / 1000
      val gain = when (frequency) {
        in 0..250 -> -400
        in 700..4500 -> 300
        else -> -100
      }
      setBandLevel(band, gain.coerceIn(range[0].toInt(), range[1].toInt()).toShort())
    }
  }

  @TargetApi(28)
  private fun compressor(): AudioEffect {
    val config = DynamicsProcessing.Config.Builder(
      DynamicsProcessing.VARIANT_FAVOR_TIME_RESOLUTION, 2, false, 0,
      true, 1, false, 0, true,
    ).build()
    return DynamicsProcessing(0, session, config).configure {
      val mbc = getMbcByChannelIndex(0)
      mbc.isEnabled = true
      val band = mbc.getBand(0)
      band.isEnabled = true
      band.cutoffFrequency = 20000f
      band.threshold = -20f
      band.ratio = 5f
      band.attackTime = 8f
      band.releaseTime = 250f
      band.postGain = 4f
      mbc.setBand(0, band)
      setMbcAllChannelsTo(mbc)
    }
  }
}

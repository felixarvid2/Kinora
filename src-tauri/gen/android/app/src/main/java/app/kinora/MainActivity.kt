package app.kinora

import android.app.PictureInPictureParams
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.speech.RecognizerIntent
import android.util.Log
import android.util.Rational
import android.view.KeyEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject
import kotlin.math.roundToInt

/**
 * The one activity: Kinora's page in a WebView, and under it the surface mpv
 * draws into. The page is see-through where the video should show.
 */
class MainActivity : TauriActivity() {
  private var page: WebView? = null
  private var videoView: SurfaceView? = null
  private var tvOutput: TvOutput? = null
  private var rateHint = 0

  internal fun updateTvRate(rate: Int) {
    if (!started || tvOutput == null || rate == rateHint) return
    rateHint = rate
    TvOutput.frameRate(videoView?.holder?.surface, rate)
  }
  @Volatile private var started = false
  private var videoPlaying = false
  private var mini: Rect? = null
  private val supportsPip by lazy {
    !Bridge.isTv(this) && packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
  }
  private var pipAspect = Rational(16, 9)

  // The system recognizer owns the microphone. Kinora receives an accepted
  // search phrase only and never requests permission to record audio.
  private var listening = false
  private val speech = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
    listening = false
    if (result.resultCode == RESULT_OK) {
      val query = result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)
        ?.firstOrNull()?.trim()?.take(180)
      if (!query.isNullOrEmpty()) Bridge.event("tv_voice", query)
    }
  }

  fun voiceSearch() {
    if (listening || !started || !Bridge.isTv(this) || isFinishing) return
    listening = true
    val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
      .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
      .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
      .putExtra(RecognizerIntent.EXTRA_PROMPT, getString(R.string.voice_search))
    try {
      speech.launch(intent)
    } catch (_: RuntimeException) {
      listening = false
      Bridge.event("tv_voice", "")
    }
  }

  fun videoState(playing: Boolean, width: Int, height: Int) {
    videoPlaying = playing
    updateScreenOn()
    if (!supportsPip || isFinishing || isDestroyed) return
    // Android rejects ratios beyond 2.39:1 in either direction.
    pipAspect = if (width > 0 && height > 0) {
      val ratio = (width.toDouble() / height).coerceIn(1 / 2.38, 2.38)
      Rational((ratio * 1000).roundToInt(), 1000)
    } else Rational(16, 9)
    try {
      setPictureInPictureParams(pipParams())
    } catch (e: RuntimeException) {
      Log.w("Kinora", "Cannot configure picture-in-picture", e)
    }
  }

  private fun pipParams(): PictureInPictureParams {
    val params = PictureInPictureParams.Builder().setAspectRatio(pipAspect)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
      params.setAutoEnterEnabled(videoPlaying)
    }
    return params.build()
  }

  override fun onUserLeaveHint() {
    super.onUserLeaveHint()
    // From Android 12 the system starts PiP as part of the Home gesture.
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S || !videoPlaying || !supportsPip ||
      isInPictureInPictureMode || isFinishing || !started) return
    try {
      enterPictureInPictureMode(pipParams())
    } catch (e: RuntimeException) {
      // If PiP is disabled or unavailable, onStop pauses video as usual.
      Log.w("Kinora", "Cannot enter picture-in-picture", e)
    }
  }

  fun placeVideo(box: Rect?) {
    mini = box
    layoutVideo()
  }

  // Moving the existing surface keeps mpv's decoder and subtitle renderer.
  // Change its size only on a resize, never on every drag event.
  private fun layoutVideo() {
    val web = page ?: return
    val surface = videoView ?: return
    val box = mini?.takeUnless { isInPictureInPictureMode || it.isEmpty }
    val width = box?.width()?.coerceAtMost(web.width.coerceAtLeast(1)) ?: ViewGroup.LayoutParams.MATCH_PARENT
    val height = box?.height()?.coerceAtMost(web.height.coerceAtLeast(1)) ?: ViewGroup.LayoutParams.MATCH_PARENT
    surface.translationX = if (box == null) 0f else (web.left + box.left).toFloat()
    surface.translationY = if (box == null) 0f else (web.top + box.top).toFloat()
    val params = surface.layoutParams
    if (params.width != width || params.height != height) {
      params.width = width
      params.height = height
      surface.layoutParams = params
    }
  }

  // mpv draws into the SurfaceView underneath the WebView. Keep the
  // request on that view as well as the window, including during rotation
  // or while the video surface is being attached.
  private fun updateScreenOn() {
    val awake = started && videoPlaying
    videoView?.keepScreenOn = awake
    if (awake) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
  }

  /** Where the page was, when Android has made this activity anew. */
  private var place: String? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    // Before the page starts: Rust needs to know where its files are.
    Bridge.start(this)
    // The page is always dark, so the bars' icons are light.
    enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
    place = savedInstanceState?.getString(PLACE)
    super.onCreate(savedInstanceState)
    addOnPictureInPictureModeChangedListener { info ->
      // Leave the page and its navigation alive behind Android's own controls.
      page?.alpha = if (info.isInPictureInPictureMode) 0f else 1f
      layoutVideo()
    }
    if (savedInstanceState == null) open(intent)
  }

  override fun onSaveInstanceState(outState: Bundle) {
    super.onSaveInstanceState(outState)
    // Until the page is back where it was, that is still where it should go.
    val now = place ?: page?.url?.substringAfter('#', "")
    if (!now.isNullOrEmpty()) outState.putString(PLACE, now)
  }

  /** Go on where the page was, as soon as it has started. */
  private fun goBackTo(webView: WebView, place: String, tries: Int = 100) {
    if (webView !== page) return
    val hash = JSONObject.quote("#$place")
    // A page that is somewhere already has been given a film to open.
    webView.evaluateJavascript(
      "!!window.__kinoraBack && (/^(#\\/?)?$/.test(location.hash) && (location.hash = $hash), true)",
    ) { started ->
      if (started == "true" || tries == 0) {
        this.place = null
      } else {
        webView.postDelayed({ goBackTo(webView, place, tries - 1) }, 200)
      }
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    page = webView
    val tv = Bridge.isTv(this)
    webView.alpha = if (isInPictureInPictureMode) 0f else 1f
    webView.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> layoutVideo() }
    // Stays so only while tauri.android.conf.json gives the window no colour.
    webView.setBackgroundColor(Color.TRANSPARENT)
    webView.post {
      putVideoUnder(webView)
      if (tv) webView.requestFocus()
    }
    place?.let { goBackTo(webView, it) }
    var keyboardVisible = false
    ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { view, insets ->
      // The TV keyboard can handle Back itself without blurring the WebView editor.
      if (tv) {
        val visible = insets.isVisible(WindowInsetsCompat.Type.ime())
        if (keyboardVisible && !visible) {
          webView.evaluateJavascript("window.dispatchEvent(new Event('kinora:keyboard-hidden'))", null)
        }
        keyboardVisible = visible
      }
      // The page stays clear of the bars, the camera and the keyboard; the
      // video under it has the whole screen.
      val edge = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime(),
      )
      (webView.layoutParams as? ViewGroup.MarginLayoutParams)?.let {
        it.setMargins(edge.left, edge.top, edge.right, edge.bottom)
        webView.layoutParams = it
      }
      ViewCompat.onApplyWindowInsets(view, insets)
      WindowInsetsCompat.CONSUMED
    }
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() = back(webView)
      },
    )
  }

  /** The page closes what is open first; then its history; then the app steps aside. */
  private fun back(webView: WebView) {
    webView.evaluateJavascript("!!(window.__kinoraBack && window.__kinoraBack())") { handled ->
      when {
        handled == "true" -> Unit
        webView.canGoBack() -> webView.goBack()
        else -> moveTaskToBack(true)
      }
    }
  }

  private fun putVideoUnder(webView: WebView) {
    val parent = webView.parent as? ViewGroup ?: return
    val video = SurfaceView(this)
    videoView = video
    updateScreenOn()
    video.holder.addCallback(
      object : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) = Unit

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
          Bridge.surface(holder.surface, width, height)
          if (rateHint > 0) TvOutput.frameRate(holder.surface, rateHint)
        }

        // mpv must have let go of the surface when this returns.
        override fun surfaceDestroyed(holder: SurfaceHolder) = Bridge.surface(null, 0, 0)
      },
    )
    parent.addView(
      video,
      0,
      FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
    )
    layoutVideo()
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    open(intent)
  }

  /** "Open with Kinora" from a file manager, a browser and so on. */
  private fun open(intent: Intent?) {
    val uri = intent?.data ?: return
    if (intent.action != Intent.ACTION_VIEW) return
    if (uri.scheme == "kinora") {
      // Retain a cold start until the foreground profile can resolve the ID.
      if (Bridge.isTv(this) && WatchNext.open(uri.toString())) Bridge.event("tv_watch", "")
      return
    }
    Bridge.event("open", uri.toString())
  }

  /** A phone can press these buttons in Kinora only. Never inject system
   * input, launch an intent, or dispatch keys while another window owns focus. */
  internal fun phoneKey(key: String) {
    if (!started || !hasWindowFocus() || !Bridge.isTv(this) || isFinishing) return
    val code = when (key) {
      "up" -> KeyEvent.KEYCODE_DPAD_UP
      "right" -> KeyEvent.KEYCODE_DPAD_RIGHT
      "down" -> KeyEvent.KEYCODE_DPAD_DOWN
      "left" -> KeyEvent.KEYCODE_DPAD_LEFT
      "ok" -> KeyEvent.KEYCODE_DPAD_CENTER
      "back" -> return onBackPressedDispatcher.onBackPressed()
      "toggle" -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
      "stop" -> KeyEvent.KEYCODE_MEDIA_STOP
      "forward" -> KeyEvent.KEYCODE_MEDIA_FAST_FORWARD
      "rewind" -> KeyEvent.KEYCODE_MEDIA_REWIND
      else -> return
    }
    dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code))
    dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
  }

  internal fun phoneNetwork(): JSONObject? {
    if (!started || !Bridge.isTv(this)) return null
    val manager = getSystemService(android.net.ConnectivityManager::class.java)
    val net = manager.activeNetwork ?: return null
    val caps = manager.getNetworkCapabilities(net) ?: return null
    if (!caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_NOT_VPN) ||
      !(caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI) ||
        caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_ETHERNET))) return null
    val link = manager.getLinkProperties(net)?.linkAddresses?.firstOrNull {
      it.address is java.net.Inet4Address && it.address.isSiteLocalAddress && it.prefixLength in 1..30
    } ?: return null
    return JSONObject().put("ip", link.address.hostAddress).put("prefix", link.prefixLength)
      .put("network", net.networkHandle.toString())
  }

  /** The player's own keys on a remote control, a keyboard or a headset. */
  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    if (event.keyCode == KeyEvent.KEYCODE_SEARCH && Bridge.isTv(this)) {
      if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) voiceSearch()
      return true
    }
    val what = when (event.keyCode) {
      KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK -> "toggle"
      KeyEvent.KEYCODE_MEDIA_PLAY -> "play"
      KeyEvent.KEYCODE_MEDIA_PAUSE -> "pause"
      KeyEvent.KEYCODE_MEDIA_STOP -> "stop"
      KeyEvent.KEYCODE_MEDIA_NEXT -> "next"
      KeyEvent.KEYCODE_MEDIA_PREVIOUS -> "previous"
      KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> "forward"
      KeyEvent.KEYCODE_MEDIA_REWIND -> "rewind"
      else -> return super.dispatchKeyEvent(event)
    }
    // Held down, only winding goes on.
    val winds = what == "forward" || what == "rewind"
    if (event.action == KeyEvent.ACTION_DOWN && (event.repeatCount == 0 || winds)) Bridge.event("media", what)
    return true
  }

  /** A television gives nothing the focus by itself: the first press would only do that. */
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) {
      if (videoPlaying) updateScreenOn()
      if (Bridge.isTv(this)) page?.requestFocus()
    }
  }

  override fun onStart() {
    super.onStart()
    started = true
    if (Bridge.isTv(this)) tvOutput = TvOutput(this).also { it.start() }
    updateScreenOn()
    Bridge.event("visible", "true")
  }

  override fun onStop() {
    updateTvRate(0)
    tvOutput?.stop()
    tvOutput = null
    started = false
    updateScreenOn()
    super.onStop()
    // Not when the same screen gets a new activity at once.
    if (!isChangingConfigurations) Bridge.event("visible", "false")
  }

  override fun onDestroy() {
    page = null
    videoView = null
    Bridge.gone(this)
    super.onDestroy()
  }

  private companion object {
    const val PLACE = "place"
  }
}

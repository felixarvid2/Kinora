package app.kinora

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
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
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject

/**
 * The one activity: Kinora's page in a WebView, and under it the surface mpv
 * draws into. The page is see-through where the video should show.
 */
class MainActivity : TauriActivity() {
  private var page: WebView? = null
  private var videoView: SurfaceView? = null
  private var started = false
  private var videoPlaying = false

  fun keepVideoAwake(playing: Boolean) {
    videoPlaying = playing
    updateScreenOn()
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
    // Stays so only while tauri.android.conf.json gives the window no colour.
    webView.setBackgroundColor(Color.TRANSPARENT)
    webView.post {
      putVideoUnder(webView)
      if (Bridge.isTv(this)) webView.requestFocus()
    }
    place?.let { goBackTo(webView, it) }
    ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { view, insets ->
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

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) =
          Bridge.surface(holder.surface, width, height)

        // mpv must have let go of the surface when this returns.
        override fun surfaceDestroyed(holder: SurfaceHolder) = Bridge.surface(null, 0, 0)
      },
    )
    parent.addView(
      video,
      0,
      FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
    )
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    open(intent)
  }

  /** "Open with Kinora" from a file manager, a browser and so on. */
  private fun open(intent: Intent?) {
    val uri = intent?.data ?: return
    if (intent.action == Intent.ACTION_VIEW) Bridge.event("open", uri.toString())
  }

  /** The player's own keys on a remote control, a keyboard or a headset. */
  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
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
    updateScreenOn()
    Bridge.event("visible", "true")
  }

  override fun onStop() {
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

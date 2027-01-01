package app.kinora

import android.Manifest
import android.app.UiModeManager
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Rect
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.storage.StorageManager
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.view.Surface
import androidx.annotation.Keep
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.lang.ref.WeakReference
import kotlin.system.exitProcess

/**
 * What only Android can do, for the Rust side (src-tauri/src/android.rs):
 * one function in each direction, with JSON.
 */
@Keep
object Bridge {
  private lateinit var context: Context
  private var activity = WeakReference<MainActivity>(null)
  private val main = Handler(Looper.getMainLooper())
  private val multicast by lazy {
    context.getSystemService(WifiManager::class.java).createMulticastLock("Kinora Cast")
  }
  private val secrets by lazy { Secrets(context) }
  private val audio by lazy { PlaybackAudio(context) }

  // Rust.
  @JvmStatic private external fun init(bridge: Class<*>, environment: Array<String>)
  @JvmStatic external fun event(name: String, value: String)
  @JvmStatic external fun surface(surface: Surface?, width: Int, height: Int)

  fun start(activity: MainActivity) {
    this.activity = WeakReference(activity)
    if (::context.isInitialized) return
    context = activity.applicationContext
    val files = context.filesDir
    val cache = context.cacheDir
    System.loadLibrary("kinora_app")
    // Read by kinora-core, kinora-media, fontconfig and temporary files. Set by
    // Rust: where a phone's package runs translated on a PC, the variables
    // Java sets do not reach it.
    init(
      Bridge::class.java,
      arrayOf(
        "KINORA_DATA_DIR", File(files, "kinora").path,
        "KINORA_FFMPEG_DIR", context.applicationInfo.nativeLibraryDir,
        "KINORA_AUDIO_SESSION", audio.session.toString(),
        "HOME", files.path,
        "TMPDIR", cache.path,
        "XDG_CACHE_HOME", cache.path,
        "FONTCONFIG_FILE", fonts(files, cache).path,
        "KINORA_TV", if (isTv(context)) "1" else "0",
      ),
    )
  }

  /** A television or a box beside one. */
  fun isTv(context: Context) =
    context.packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK) ||
      context.getSystemService(UiModeManager::class.java).currentModeType == Configuration.UI_MODE_TYPE_TELEVISION

  fun gone(activity: MainActivity) {
    if (this.activity.get() === activity) this.activity.clear()
  }

  /** The system's fonts, for subtitles. */
  private fun fonts(files: File, cache: File) =
    File(files, "fonts.conf").apply {
      writeText(
        """
        <?xml version="1.0"?>
        <!DOCTYPE fontconfig SYSTEM "fonts.dtd">
        <fontconfig>
          <dir>/system/fonts</dir>
          <dir>/product/fonts</dir>
          <cachedir>${cache.path}/fontconfig</cachedir>
          <alias><family>sans-serif</family><prefer><family>Roboto</family><family>Noto Sans</family></prefer></alias>
        </fontconfig>
        """.trimIndent(),
      )
    }

  /** Called by Rust, from any thread. An exception becomes its error text. */
  @Keep
  @JvmStatic
  fun call(name: String, json: String): String {
    val args = JSONObject(json)
    val answer: Any? =
      when (name) {
        "secret_set" -> secrets.set(args.getString("key"), args.getString("value"))
        "secret_get" -> secrets.get(args.getString("key"))
        "secret_delete" -> secrets.delete(args.getString("key"))
        "cast_multicast" -> {
          if (args.getBoolean("enable")) multicast.acquire() else multicast.release()
          true
        }
        "app_update" -> AppUpdates.run(context, activity.get(), args)
        "audio_mode" -> audio.select(args.getString("mode"))
        "tv_voice" -> onMain { activity.get()?.voiceSearch() }
        "tv_lan" -> activity.get()?.phoneNetwork()
        "tv_phone_key" -> onMain { activity.get()?.phoneKey(args.getString("key")) }
        "tv_formats" -> TvOutput.formats(context)
        "tv_output" -> TvOutput.capabilities(context)
        "tv_rate" -> onMain { activity.get()?.updateTvRate(args.getInt("millihertz")) }
        "tv_pending_watch" -> WatchNext.take()
        "tv_watch_next" -> isTv(context) && WatchNext.sync(context, args.getJSONArray("programs"))
        "charging" -> context.getSystemService(android.os.BatteryManager::class.java).isCharging
        "wifi_connected" -> {
          val cm = context.getSystemService(android.net.ConnectivityManager::class.java)
          val net = cm.activeNetwork
          val caps = if (net != null) cm.getNetworkCapabilities(net) else null
          caps?.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI) == true
        }
        "storage_allowed" -> storageAllowed()
        "storage_ask" -> onMain { askForStorage() }
        "storage_roots" -> storageRoots()
        "content_open" -> contentOpen(Uri.parse(args.getString("uri")))
        "save_picture" -> savePicture(File(args.getString("path")))
        "open_url" -> onMain { openUrl(args.getString("url")) }
        "video_area" -> onMain {
          val box = args.optJSONObject("area")
          activity.get()?.placeVideo(box?.let {
            val x = it.optInt("x")
            val y = it.optInt("y")
            Rect(x, y, x + it.optInt("width"), y + it.optInt("height"))
          })
        }
        "watching" -> onMain {
          watching(args.getBoolean("on"), args.optInt("width"), args.optInt("height"), args.getBoolean("keepAwake"))
        }
        "session" -> onMain {
          val playing = Playing.from(args)
          PlaybackService.update(context, playing)
          // Rust waits for a new episode before marking the session inactive.
          if (!playing.active) activity.get()?.takeIf { it.isInPictureInPictureMode }?.moveTaskToBack(true)
        }
        "restart" -> onMain { restart() }
        else -> throw IllegalArgumentException("unknown call $name")
      }
    return JSONObject().put("value", if (answer is Unit) null else answer).toString()
  }

  private fun onMain(what: () -> Unit) {
    main.post(what)
  }

  // Files on the phone. A library needs the whole folder with its subtitles,
  // NFO files and pictures, which only "all files access" gives (Android 11+).

  private fun storageAllowed(): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      Environment.isExternalStorageManager()
    } else {
      ContextCompat.checkSelfPermission(context, Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
        PackageManager.PERMISSION_GRANTED
    }

  private fun askForStorage() {
    val activity = activity.get() ?: return
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      val us = Uri.fromParts("package", context.packageName, null)
      // Televisions do not all have the first of these pages.
      val pages = listOf(
        Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, us),
        Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION),
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, us),
        Intent(Settings.ACTION_SETTINGS),
      )
      for (page in pages) {
        try {
          activity.startActivity(page)
          return
        } catch (_: ActivityNotFoundException) {
          continue
        } catch (_: SecurityException) {
          continue
        }
      }
    } else {
      activity.requestPermissions(
        arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE, Manifest.permission.WRITE_EXTERNAL_STORAGE),
      ) {}
    }
  }

  private fun storageRoots(): JSONArray {
    val roots = JSONArray()
    val volumes = context.getSystemService(StorageManager::class.java).storageVolumes
    for (volume in volumes) {
      if (volume.state != Environment.MEDIA_MOUNTED && volume.state != Environment.MEDIA_MOUNTED_READ_ONLY) continue
      val path =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
          volume.directory?.path
        } else if (volume.isPrimary) {
          @Suppress("DEPRECATION") Environment.getExternalStorageDirectory().path
        } else {
          volume.uuid?.let { "/storage/$it" }
        } ?: continue
      roots.put(
        JSONObject().put("path", path).put("name", volume.getDescription(context)).put("primary", volume.isPrimary),
      )
    }
    return roots
  }

  /**
   * A document another app offers: a file descriptor (Rust owns it from here
   * on) and its name.
   */
  private fun contentOpen(uri: Uri): JSONObject {
    val name =
      context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
      }
    val file = context.contentResolver.openFileDescriptor(uri, "r")
      ?: throw IllegalStateException("the file is no longer there")
    return JSONObject().put("fd", file.detachFd()).put("name", name)
  }

  /** Into Pictures/Kinora; null when Kinora may not write there. */
  private fun savePicture(file: File): String? {
    val folder = "${Environment.DIRECTORY_PICTURES}/Kinora"
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      // An app may add its own pictures without asking.
      val values = ContentValues().apply {
        put(MediaStore.Images.Media.DISPLAY_NAME, file.name)
        put(MediaStore.Images.Media.MIME_TYPE, "image/png")
        put(MediaStore.Images.Media.RELATIVE_PATH, folder)
      }
      val resolver = context.contentResolver
      val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values) ?: return null
      try {
        resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
      } catch (e: Exception) {
        resolver.delete(uri, null, null)
        throw e
      }
    } else {
      if (!storageAllowed()) return null
      @Suppress("DEPRECATION")
      file.copyTo(File(Environment.getExternalStoragePublicDirectory(folder), file.name))
    }
    file.delete()
    return "$folder/${file.name}"
  }

  private fun openUrl(url: String) {
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
      context.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
      event("no_browser", url)
    }
  }

  private var leaveFullscreen: Runnable? = null

  /** Keep orientation stable across the short gap between episodes. */
  private fun watching(on: Boolean, width: Int, height: Int, keepAwake: Boolean) {
    val activity = activity.get() ?: return
    activity.videoState(keepAwake, width, height)
    leaveFullscreen?.let { main.removeCallbacks(it) }
    leaveFullscreen = null
    if (!on && !keepAwake && width == 0 && height == 0) {
      val exit = Runnable { this.activity.get()?.let { screen(it, false, 0, 0) } }
      leaveFullscreen = exit
      main.postDelayed(exit, 800)
    } else {
      screen(activity, on, width, height)
    }
  }

  private fun screen(activity: MainActivity, on: Boolean, width: Int, height: Int) {
    val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
    if (on) {
      bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
      bars.hide(WindowInsetsCompat.Type.systemBars())
      if (width <= 0 || height <= 0) return
      activity.requestedOrientation = when {
        width > height -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        height > width -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        else -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
      }
    } else {
      bars.show(WindowInsetsCompat.Type.systemBars())
      activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }
  }

  private fun restart() {
    val start = context.packageManager.getLaunchIntentForPackage(context.packageName) ?: return
    context.startActivity(Intent.makeRestartActivityTask(start.component))
    exitProcess(0)
  }
}

package app.kinora

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.URL
import java.security.MessageDigest
import javax.net.ssl.HttpsURLConnection

/** Look for the newest public stable build for the installed ABI. */
internal object AppUpdates {
  private const val REPO = "felixarvid2/Kinora"
  private const val FEED = "https://api.github.com/repos/$REPO/releases?per_page=20"
  // Same Android signing certificate as scripts/release-files.py.
  private const val RELEASE_KEY = "606476dc2025c3722940dc0eecc729761c7bf2528710977a66c52076d576c2e7"
  private const val INTERVAL = 6 * 60 * 60 * 1000L
  private const val MAX_APK = 256L * 1024 * 1024
  private val versionPattern = Regex("""(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)""")

  internal data class Release(val version: String, val url: String, val bytes: Long, val sha256: String)

  private fun parts(version: String): List<Int>? {
    val match = versionPattern.matchEntire(version) ?: return null
    return match.groupValues.drop(1).map { it.toIntOrNull() ?: return null }
  }

  private fun newer(version: String, current: String): Boolean {
    val a = parts(version) ?: return false
    val base = current.replace(Regex("""-rc\.[1-9][0-9]?$"""), "")
    val b = parts(base) ?: return false
    for (i in a.indices) if (a[i] != b[i]) return a[i] > b[i]
    return current != base
  }

  internal fun select(feed: JSONArray, current: String, arch: String): Release? {
    val abi = when (arch) {
      "aarch64" -> "arm64"
      "arm" -> "arm32"
      "x86_64" -> "x86_64"
      else -> error("Unsupported Kinora architecture")
    }
    var best: Release? = null
    for (i in 0 until feed.length()) {
      val item = feed.getJSONObject(i)
      val tag = item.getString("tag_name")
      val version = tag.removePrefix("v")
      if (!tag.startsWith("v") || item.getBoolean("draft") || item.optBoolean("prerelease", true) || !newer(version, best?.version ?: current)) continue
      val name = "Kinora_${version}_android-$abi.apk"
      val assets = item.getJSONArray("assets")
      for (j in 0 until assets.length()) {
        val asset = assets.getJSONObject(j)
        if (asset.optString("name") != name || asset.optString("state") != "uploaded") continue
        val digest = asset.getString("digest")
        val bytes = asset.getLong("size")
        require(digest.matches(Regex("sha256:[0-9a-f]{64}")) && bytes in 1..MAX_APK)
        // No feed-supplied download URLs, filenames or paths.
        best = Release(version, "https://github.com/$REPO/releases/download/$tag/$name", bytes, digest.substring(7))
        break
      }
    }
    return best
  }

  private fun <T> read(address: String, consume: (InputStream) -> T): T {
    var url = URL(address)
    repeat(5) {
      require(url.protocol == "https" && url.host in setOf("api.github.com", "github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"))
      val connection = url.openConnection() as HttpsURLConnection
      try {
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 15_000
        connection.readTimeout = 30_000
        connection.setRequestProperty("User-Agent", "Kinora-Android")
        when (connection.responseCode) {
          200 -> return connection.inputStream.use(consume)
          301, 302, 303, 307, 308 -> url = URL(url, connection.getHeaderField("Location"))
          else -> throw IOException("GitHub HTTP ${connection.responseCode}")
        }
      } finally {
        connection.disconnect()
      }
    }
    throw IOException("Too many redirects")
  }

  private fun ByteArray.hex() = joinToString("") { "%02x".format(it) }

  internal fun copy(input: InputStream, output: OutputStream, limit: Long, expected: String? = null) {
    val hash = MessageDigest.getInstance("SHA-256")
    val buffer = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
      val n = input.read(buffer)
      if (n == -1) break
      total += n
      require(total <= limit)
      output.write(buffer, 0, n)
      hash.update(buffer, 0, n)
    }
    if (expected != null) require(total == limit && hash.digest().hex() == expected)
  }

  @Suppress("DEPRECATION")
  private val flags = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES

  @Suppress("DEPRECATION")
  private fun official(info: PackageInfo): Boolean {
    val signers = if (Build.VERSION.SDK_INT >= 28) info.signingInfo?.apkContentsSigners else info.signatures
    val signer = signers?.singleOrNull() ?: return false
    return MessageDigest.getInstance("SHA-256").digest(signer.toByteArray()).hex() == RELEASE_KEY
  }

  @Suppress("DEPRECATION")
  private fun verify(pm: PackageManager, file: File, installed: PackageInfo, version: String) {
    val info = requireNotNull(pm.getPackageArchiveInfo(file.path, flags))
    require(info.packageName == installed.packageName && info.versionName == version && official(info))
    require(info.versionCode > installed.versionCode && newer(version, installed.versionName.orEmpty()))
  }

  /** Called on a blocking worker, never the main thread. Only expose the
   * verified file and only to Android's installer after a tap on Install. */
  @Synchronized
  fun run(context: Context, activity: MainActivity?, args: JSONObject): JSONObject {
    val pm = context.packageManager
    val installed = pm.getPackageInfo(context.packageName, flags)
    fun status(name: String) = JSONObject().put("status", name)
    // Development builds and the emulator suite use a different key.
    if (!official(installed)) return status("unofficial")
    val current = requireNotNull(installed.versionName)
    val dir = File(context.cacheDir, "updates")
    val apk = File(dir, "Kinora.apk")
    val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
    val cached = prefs.getString("version", null)?.takeIf { apk.isFile && newer(it, current) }
    val action = args.getString("action")
    if (action == "install") {
      requireNotNull(activity)
      require(cached != null && cached == args.getString("version"))
      try {
        verify(pm, apk, installed, cached)
      } catch (e: Exception) {
        // Do not keep offering a damaged cached file on subsequent checks.
        apk.delete()
        throw e
      }
      if (!pm.canRequestPackageInstalls()) {
        try {
          activity.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}")))
        } catch (_: ActivityNotFoundException) {
          // Some Android TV builds only expose a general security page.
          activity.startActivity(Intent(Settings.ACTION_SECURITY_SETTINGS))
        }
        return status("permission")
      }
      val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", apk)
      activity.startActivity(Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, "application/vnd.android.package-archive")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      })
      return status("opened")
    }

    require(action == "auto" || action == "check")
    fun ready(version: String) = status("ready").put("version", version)
    val now = System.currentTimeMillis()
    val part = File(dir, "incoming.apk")
    part.delete() // The previous process might have stopped mid-download.
    if (cached == null) apk.delete()
    val recent = now - prefs.getLong("checked", 0) in 0 until INTERVAL
    if (action == "auto" && recent && current == prefs.getString("installed", null)) {
      if (cached != null) return ready(cached)
      if (!prefs.contains("version")) return status("current")
    }
    val release = try {
      val feed = read(FEED) { input ->
        val bytes = ByteArrayOutputStream()
        copy(input, bytes, 2 * 1024 * 1024L)
        JSONArray(bytes.toString("UTF-8"))
      }
      select(feed, current, args.getString("arch"))
    } catch (e: Exception) {
      if (action == "auto" && cached != null) return ready(cached)
      throw e
    }
    val edit = prefs.edit().putLong("checked", now).putString("installed", current)
    if (release == null) {
      apk.delete()
      edit.remove("version").remove("digest").apply()
      return status("current")
    }
    if (cached != release.version || apk.length() != release.bytes || prefs.getString("digest", null) != release.sha256) {
      check(dir.isDirectory || dir.mkdirs())
      try {
        read(release.url) { input ->
          part.outputStream().use { output -> copy(input, output, release.bytes, release.sha256) }
        }
        verify(pm, part, installed, release.version)
        check(part.renameTo(apk))
      } finally {
        part.delete()
      }
    }
    edit.putString("version", release.version).putString("digest", release.sha256).apply()
    return ready(release.version)
  }
}

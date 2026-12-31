package app.kinora

import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.media.tv.TvContract.WatchNextPrograms as Programs
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject

/**
 * API 26+ on Android TV. Only opaque, profile-specific identifiers and
 * public programme metadata go to the launcher. Every action is resolved
 * again from current history by the foreground Kinora profile.
 */
internal object WatchNext {
  private const val PREFIX = "kinora-"
  private val key = Regex("[0-9a-f]{32}")
  private val link = Regex("kinora://watch/([0-9a-f]{32})")
  private val publicArt = Regex("https://(images\\.metahub\\.space/(poster|background)/|image\\.tmdb\\.org/t/p/|archive\\.org/services/img/)[\\w./-]+")
  private var pending: String? = null

  @Synchronized fun open(address: String): Boolean {
    pending = link.matchEntire(address)?.groupValues?.get(1) ?: return false
    return true
  }

  @Synchronized fun take(): String? = pending.also { pending = null }

  private fun row(context: Context, data: JSONObject): ContentValues {
    val id = data.getString("id")
    require(key.matches(id))
    val title = data.getString("title").trim()
    require(title.length in 1..160 && "://" !in title && title.none { it.isISOControl() })
    val episode = data.has("episode")
    val type = when (data.optString("kind")) {
      "next" -> Programs.WATCH_NEXT_TYPE_NEXT
      "new" -> Programs.WATCH_NEXT_TYPE_NEW
      else -> Programs.WATCH_NEXT_TYPE_CONTINUE
    }
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse("kinora://watch/$id"))
      .setClassName(context, "app.kinora.MainActivity")
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    val cover = data.optString("poster").takeIf { it.length <= 512 && publicArt.matches(it) }
    return ContentValues().apply {
      put(Programs.COLUMN_INTERNAL_PROVIDER_ID, PREFIX + id)
      put(Programs.COLUMN_CONTENT_ID, PREFIX + id)
      put(Programs.COLUMN_TYPE, if (episode) Programs.TYPE_TV_EPISODE else Programs.TYPE_MOVIE)
      put(Programs.COLUMN_WATCH_NEXT_TYPE, type)
      put(Programs.COLUMN_TITLE, title)
      put(Programs.COLUMN_INTENT_URI, intent.toUri(Intent.URI_INTENT_SCHEME))
      put(Programs.COLUMN_LAST_ENGAGEMENT_TIME_UTC_MILLIS, data.getLong("engaged"))
      put(Programs.COLUMN_POSTER_ART_URI, cover ?: "android.resource://" + context.packageName + "/drawable/banner")
      put(Programs.COLUMN_POSTER_ART_ASPECT_RATIO,
        if (cover?.contains("/poster/") == true) Programs.ASPECT_RATIO_2_3 else Programs.ASPECT_RATIO_16_9)
      if (episode) {
        put(Programs.COLUMN_EPISODE_DISPLAY_NUMBER, data.getInt("episode").toString())
        put(Programs.COLUMN_SEASON_DISPLAY_NUMBER, data.getInt("season").toString())
      }
      put(Programs.COLUMN_DURATION_MILLIS, data.optInt("duration"))
      put(Programs.COLUMN_LAST_PLAYBACK_POSITION_MILLIS, data.optInt("position"))
    }
  }

  /** No broad delete or update. Leave other applications, unrelated rows
   * and the user's decision to hide a programme alone. */
  @Synchronized fun sync(context: Context, rows: JSONArray): Boolean {
    val resolver = context.contentResolver
    val prefs = context.getSharedPreferences("tv-home", Context.MODE_PRIVATE)
    val previous = prefs.getStringSet("published", emptySet()).orEmpty()
    if (previous.isEmpty() && rows.length() == 0 && !prefs.getBoolean("dirty", false)) return true
    prefs.edit().putBoolean("dirty", true).apply()
    val wanted = mutableMapOf<String, ContentValues>()
    for (i in 0 until minOf(rows.length(), 12)) {
      val data = rows.getJSONObject(i)
      wanted[PREFIX + data.getString("id")] = row(context, data)
    }
    val columns = arrayOf(Programs._ID, Programs.COLUMN_PACKAGE_NAME, Programs.COLUMN_INTERNAL_PROVIDER_ID,
      Programs.COLUMN_BROWSABLE, Programs.COLUMN_LAST_ENGAGEMENT_TIME_UTC_MILLIS, Programs.COLUMN_LAST_PLAYBACK_POSITION_MILLIS,
      Programs.COLUMN_DURATION_MILLIS, Programs.COLUMN_WATCH_NEXT_TYPE, Programs.COLUMN_TITLE, Programs.COLUMN_POSTER_ART_URI)
    val hidden = prefs.getStringSet("hidden", emptySet()).orEmpty().toMutableSet()
    val seen = mutableSetOf<String>()
    val published = mutableSetOf<String>()
    resolver.query(Programs.CONTENT_URI, columns, null, null, null)?.use { cursor ->
      while (cursor.moveToNext()) {
        if (cursor.getString(1) != context.packageName) continue
        val id = cursor.getString(2) ?: continue
        if (!id.startsWith(PREFIX)) continue
        val uri = ContentUris.withAppendedId(Programs.CONTENT_URI, cursor.getLong(0))
        val data = wanted.remove(id)
        seen.add(id)
        if (!cursor.isNull(3) && cursor.getInt(3) == 0) hidden.add(id)
        if (data == null || id in hidden) {
          resolver.delete(uri, null, null)
        } else {
          if ((4 until columns.size).any { data.getAsString(columns[it]) != cursor.getString(it) }) {
            resolver.update(uri, data, null, null)
          }
          published.add(id)
        }
      }
    } ?: return false
    // A launcher may delete a programme instead of setting browsable=0.
    hidden.addAll(previous - seen)
    for ((id, data) in wanted) {
      if (id in hidden) continue
      if (resolver.insert(Programs.CONTENT_URI, data) == null) return false
      published.add(id)
    }
    prefs.edit().putBoolean("dirty", false).putStringSet("published", published)
      .putStringSet("hidden", hidden.toList().takeLast(256).toSet()).apply()
    return true
  }
}

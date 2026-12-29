package app.kinora

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream

class AppUpdatesTest {
  private val digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"

  private fun release(version: String, draft: Boolean = false): JSONObject {
    val assets = JSONArray()
    for (abi in listOf("arm64", "arm32", "x86_64")) {
      assets.put(JSONObject().put("name", "Kinora_${version}_android-$abi.apk")
        .put("state", "uploaded").put("digest", "sha256:$digest").put("size", 3)
        .put("browser_download_url", "https://example.invalid/other.apk"))
    }
    return JSONObject().put("tag_name", "v$version").put("draft", draft)
      .put("prerelease", false).put("assets", assets)
  }

  @Test fun stableSupersedesItsCandidate() {
    val feed = JSONArray().put(release("2.9.1")).put(release("3.0.0-rc.2"))
    assertNull(AppUpdates.select(feed, "3.0.0-rc.1", "aarch64"))
    feed.put(release("3.0.0"))
    assertEquals("3.0.0", AppUpdates.select(feed, "3.0.0-rc.1", "aarch64")?.version)
  }

  @Test fun picksHighestNumericPublicReleaseForInstalledArchitecture() {
    val feed = JSONArray().put(release("0.10.0")).put(release("0.9.9")).put(release("1.0.0", true))
      .put(release("2.0.0").put("prerelease", true)).put(release("1.0.0-rc.2")).put(release("../other"))
    for ((arch, abi) in mapOf("arm" to "arm32", "aarch64" to "arm64", "x86_64" to "x86_64")) {
      val chosen = requireNotNull(AppUpdates.select(feed, "0.9.0", arch))
      assertEquals("0.10.0", chosen.version)
      assertEquals("https://github.com/felixarvid2/Kinora/releases/download/v0.10.0/Kinora_0.10.0_android-$abi.apk", chosen.url)
      assertEquals(digest, chosen.sha256)
    }
    assertNull(AppUpdates.select(feed, "0.10.0", "arm"))
    assertNull(AppUpdates.select(feed, "1.0.1", "arm"))
  }

  @Test fun neverSubstitutesAnotherArchitectureOrAnUnverifiedFile() {
    val item = release("0.11.0")
    val feed = JSONArray().put(item)
    val assets = item.getJSONArray("assets")
    assets.getJSONObject(0).put("state", "new")
    assertNull(AppUpdates.select(feed, "0.10.0", "aarch64"))
    assets.getJSONObject(1).put("digest", "bad")
    assertThrows(IllegalArgumentException::class.java) { AppUpdates.select(feed, "0.10.0", "arm") }
  }

  @Test fun refusesTruncatedOversizedAndCorruptFiles() {
    fun check(text: String) {
      AppUpdates.copy(text.byteInputStream(), ByteArrayOutputStream(), 3, digest)
    }
    check("abc")
    for (bad in listOf("ab", "abcd", "xyz")) {
      assertThrows(IllegalArgumentException::class.java) { check(bad) }
    }
  }
}

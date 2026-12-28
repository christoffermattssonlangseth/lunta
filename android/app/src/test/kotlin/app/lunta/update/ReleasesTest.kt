package app.lunta.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReleasesTest {
    private val body = "## What's new in 1.0.6\r\n\r\n- **Updates:** Lunta updates itself.\r\n\r\n" +
        "Lunta is a reference manager for scientific papers: your library…\r\n\r\n" +
        "## Which file do I need?\r\n\r\n| Your computer | Download |\r\n"

    /** The parts of GitHub's /releases/latest answer that matter, as GitHub sends them. */
    private fun json(
        tag: String = "v1.0.6", apk: Boolean = true, prerelease: Boolean = false,
        apkUrl: String = "https://github.com/christoffermattssonlangseth/lunta/releases/download/$tag/Lunta-1.0.6-Android.apk",
        apkSize: Long = 98765432,
    ) = """
        {
          "html_url": "https://github.com/christoffermattssonlangseth/lunta/releases/tag/$tag",
          "tag_name": "$tag", "name": "Lunta $tag", "draft": false, "prerelease": $prerelease,
          "body": ${org.json.JSONObject.quote(body)},
          "assets": [
            {"name": "Lunta-1.0.6-Chrome-Extension.zip", "state": "uploaded", "size": 120000,
             "browser_download_url": "https://github.com/christoffermattssonlangseth/lunta/releases/download/$tag/Lunta-1.0.6-Chrome-Extension.zip"},
            ${if (apk) """{"name": "Lunta-1.0.6-Android.apk", "state": "uploaded", "size": $apkSize,
             "browser_download_url": "$apkUrl"},""" else ""}
            {"name": "latest.json", "state": "uploaded", "size": 2000,
             "browser_download_url": "https://github.com/christoffermattssonlangseth/lunta/releases/download/$tag/latest.json"}
          ]
        }
    """.trimIndent()

    @Test fun parsesTheLatestRelease() {
        val r = Releases.parse(json())!!
        assertEquals("v1.0.6", r.tag)
        assertEquals("1.0.6", r.version)
        assertEquals("Lunta-1.0.6-Android.apk", r.apkName)
        assertEquals("https://github.com/christoffermattssonlangseth/lunta/releases/download/v1.0.6/Lunta-1.0.6-Android.apk", r.apkUrl)
        assertEquals(98765432L, r.apkSize)
        assertEquals("https://github.com/christoffermattssonlangseth/lunta/releases/tag/v1.0.6", r.page)
        assertEquals("## What's new in 1.0.6\n\n- **Updates:** Lunta updates itself.", r.notes)
        assertEquals("What's new in 1.0.6\n\n• Updates: Lunta updates itself.", Releases.plain(r.notes))
    }

    @Test fun noApkYetOrPrereleaseIsNoUpdate() {
        assertNull(Releases.parse(json(apk = false)))
        assertNull(Releases.parse(json(prerelease = true)))
    }

    @Test fun comparesVersionsNumberByNumber() {
        assertTrue(Releases.isNewer("v1.0.10", "1.0.9"))
        assertTrue(Releases.isNewer("1.1", "1.0.9"))
        assertTrue(Releases.isNewer("2.0.0", "1.99.99"))
        assertFalse(Releases.isNewer("v1.0.5", "1.0.5"))
        assertFalse(Releases.isNewer("1.0.5", "1.0.6"))
        assertFalse(Releases.isNewer("1.0", "1.0.0"))
        assertTrue(Releases.isNewer("1.1.0", "1.1.0-beta.2"))
        assertFalse(Releases.isNewer("1.1.0-beta.2", "1.1.0"))
        assertEquals(0, Releases.compare("1.0.6+build.7", "v1.0.6"))
    }

    @Test fun anApkOutsideThisRepositorysReleasesIsNoUpdate() {
        assertNull(Releases.parse(json(apkUrl = "https://example.com/Lunta-1.0.6-Android.apk")))
        assertNull(Releases.parse(json(apkUrl = "https://github.com/someone-else/lunta/releases/download/v1.0.6/Lunta-1.0.6-Android.apk")))
        assertNull(Releases.parse(json(apkUrl = "https://github.com.example.com/christoffermattssonlangseth/lunta/releases/download/v1.0.6/a.apk")))
        assertNull(Releases.parse(json(apkUrl = "http://github.com/christoffermattssonlangseth/lunta/releases/download/v1.0.6/a.apk")))
    }

    @Test fun anApkLargerThanTheCapIsNoUpdate() {
        assertNull(Releases.parse(json(apkSize = Releases.MAX_APK_BYTES + 1)))
        assertEquals(Releases.MAX_APK_BYTES, Releases.parse(json(apkSize = Releases.MAX_APK_BYTES))!!.apkSize)
    }

    @Test fun onlyGitHubsReleaseHostsAreFollowed() {
        assertTrue(Releases.isReleaseHost("https://api.github.com/repos/x/y/releases/latest"))
        assertTrue(Releases.isReleaseHost("https://github.com/x/y/releases/download/v1/a.apk"))
        assertTrue(Releases.isReleaseHost("https://release-assets.githubusercontent.com/github-production-release-asset/1?sig=a"))
        assertTrue(Releases.isReleaseHost("https://objects.githubusercontent.com/github-production-release-asset-2e65be/1"))
        assertTrue(Releases.isReleaseHost("https://GitHub.com./x"))
        assertFalse(Releases.isReleaseHost("http://github.com/x"))
        assertFalse(Releases.isReleaseHost("https://evil.example/a.apk"))
        assertFalse(Releases.isReleaseHost("https://github.com.evil.example/a.apk"))
        assertFalse(Releases.isReleaseHost("https://raw.githubusercontent.com/x/y/main/a.apk"))
        assertFalse(Releases.isReleaseHost("https://user@github.com/x"))
        assertFalse(Releases.isReleaseHost("https://github.com:8443/x"))
        assertFalse(Releases.isReleaseHost("file:///sdcard/a.apk"))
        assertFalse(Releases.isReleaseHost("not a url"))
    }

    private val release = Releases.parse(json(tag = "v1.4.4"))!!.copy(version = "1.4.4")

    @Test fun theDownloadMustBeNewerAndTheReleasedVersion() {
        assertNull(Releases.versionProblem(installedCode = 120, versionCode = 121, versionName = "1.4.4", release = release))
        assertTrue(Releases.versionProblem(120, 120, "1.4.4", release)!!.contains("not newer"))
        assertTrue(Releases.versionProblem(120, 90, "1.4.4", release)!!.contains("not newer"))
        assertTrue(Releases.versionProblem(120, 121, "1.4.3", release)!!.contains("not 1.4.4"))
        assertTrue(Releases.versionProblem(120, 121, null, release)!!.contains("unknown"))
    }

    @Test fun signersMustBeTheSameAndPresent() {
        assertTrue(Releases.sameSigners(listOf("a"), listOf("a")))
        assertTrue(Releases.sameSigners(listOf("a", "b"), listOf("b", "a")))
        assertFalse(Releases.sameSigners(listOf("a"), listOf("b")))
        assertFalse(Releases.sameSigners(listOf("a"), listOf("a", "b")))
        assertFalse(Releases.sameSigners(emptyList<String>(), emptyList()))
    }

    @Test fun readsAtMostTheCap() {
        assertEquals(3, "abc".byteInputStream().readNBytesCapped(3)!!.size)
        assertNull("abcd".byteInputStream().readNBytesCapped(3))
    }
}

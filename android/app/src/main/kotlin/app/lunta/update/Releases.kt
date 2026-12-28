package app.lunta.update

import org.json.JSONObject
import java.io.InputStream
import java.net.URI

/**
 * A release on GitHub, from https://api.github.com/repos/<repo>/releases/latest: its version (the
 * tag without the v), what's new, and the APK attached to it. Plain functions, unit-tested
 * (ReleasesTest); the downloading and installing is in Updater.
 */
data class Release(
    val tag: String,
    val version: String,
    /** What's new, as Markdown (the release notes above "Which file do I need?") */
    val notes: String,
    val page: String,
    val apkUrl: String,
    val apkName: String,
    val apkSize: Long,
)

object Releases {
    const val REPO = "christoffermattssonlangseth/lunta"
    const val LATEST = "https://api.github.com/repos/$REPO/releases/latest"

    /** The largest APK Lunta downloads (1.4.3's is 61 MB); anything bigger is refused. */
    const val MAX_APK_BYTES = 250L * 1024 * 1024

    /** The largest answer read from GitHub's releases API. */
    const val MAX_JSON_BYTES = 2L * 1024 * 1024

    /**
     * The hosts the updater talks to: GitHub's API, the release page (which redirects) and the
     * hosts GitHub serves release files from. Redirects anywhere else are refused.
     */
    val RELEASE_HOSTS = setOf(
        "api.github.com",
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
        "github-releases.githubusercontent.com",
    )

    /** Whether [url] is https on one of [RELEASE_HOSTS], on the usual port and without a user name. */
    fun isReleaseHost(url: String): Boolean {
        val u = try { URI(url) } catch (e: Exception) { return false }
        if (!u.scheme.equals("https", ignoreCase = true)) return false
        if (u.rawUserInfo != null) return false
        if (u.port != -1 && u.port != 443) return false
        val host = u.host?.lowercase()?.trimEnd('.') ?: return false
        return host in RELEASE_HOSTS
    }

    /** Whether [url] is a file attached to one of this repository's releases on github.com. */
    fun isReleaseAsset(url: String): Boolean {
        if (!isReleaseHost(url)) return false
        val u = URI(url)
        return u.host.lowercase().trimEnd('.') == "github.com" &&
            u.rawPath.startsWith("/$REPO/releases/download/") && !u.rawPath.contains("..")
    }

    /**
     * Why the downloaded APK (its [versionCode] and [versionName]) can't replace the installed one
     * ([installedCode]) as [release], or null when it can: it must be newer than what is installed
     * and be the version the release says it is.
     */
    fun versionProblem(installedCode: Long, versionCode: Long, versionName: String?, release: Release): String? {
        if (versionCode <= installedCode) return "the download is not newer than the installed copy"
        if (versionName == null || compare(versionName, release.version) != 0) {
            return "the download is version ${versionName ?: "unknown"}, not ${release.version}"
        }
        return null
    }

    /** Whether the APK's signers ([theirs]) are exactly this copy's ([mine]), and there are some. */
    fun <T> sameSigners(theirs: Collection<T>, mine: Collection<T>): Boolean =
        theirs.isNotEmpty() && theirs.toSet() == mine.toSet()

    /**
     * The release in GitHub's JSON, or null when it isn't one to offer: a draft or prerelease, or
     * one without its APK yet (the release exists a while before the builds are attached).
     */
    fun parse(json: String): Release? {
        val o = JSONObject(json)
        if (o.optBoolean("draft") || o.optBoolean("prerelease")) return null
        val tag = o.optString("tag_name").trim()
        if (tag.isEmpty()) return null
        val assets = o.optJSONArray("assets") ?: return null
        var apk: JSONObject? = null
        for (i in 0 until assets.length()) {
            val a = assets.optJSONObject(i) ?: continue
            val name = a.optString("name")
            if (name.endsWith("-Android.apk", ignoreCase = true) && a.optString("state", "uploaded") == "uploaded") { apk = a; break }
            if (apk == null && name.endsWith(".apk", ignoreCase = true)) apk = a
        }
        apk ?: return null
        val url = apk.optString("browser_download_url")
        if (!isReleaseAsset(url)) return null
        if (apk.optLong("size", -1) > MAX_APK_BYTES) return null
        return Release(
            tag = tag,
            version = tag.removePrefix("v").removePrefix("V"),
            notes = whatsNew(o.optString("body")),
            page = o.optString("html_url").ifEmpty { "https://github.com/$REPO/releases/tag/$tag" },
            apkUrl = url,
            apkName = apk.optString("name"),
            apkSize = apk.optLong("size", -1),
        )
    }

    /** The release notes without the downloads table and the line about what Lunta is. */
    fun whatsNew(body: String): String {
        val lines = body.replace("\r", "").lines()
        val end = lines.indexOfFirst { it.startsWith("## Which file do I need") }.let { if (it < 0) lines.size else it }
        return lines.subList(0, end)
            .filterNot { it.startsWith("Lunta is a reference manager for scientific papers") }
            .joinToString("\n").trim()
    }

    /** Whether [latest] (a tag or version) is newer than [current] (this app's versionName). */
    fun isNewer(latest: String, current: String): Boolean = compare(latest, current) > 0

    /**
     * Compares versions like 1.0.10 and v1.0.9 number by number (missing numbers are 0); a
     * pre-release (1.1.0-beta.1) is older than its release (1.1.0). Anything after + is ignored.
     */
    fun compare(a: String, b: String): Int {
        fun split(v: String): Pair<List<Long>, String?> {
            val s = v.trim().removePrefix("v").removePrefix("V").substringBefore('+')
            val core = s.substringBefore('-')
            val pre = if ('-' in s) s.substringAfter('-') else null
            return core.split('.').map { part -> part.takeWhile { it.isDigit() }.toLongOrNull() ?: 0L } to pre
        }
        val (x, xp) = split(a)
        val (y, yp) = split(b)
        for (i in 0 until maxOf(x.size, y.size)) {
            val c = x.getOrElse(i) { 0L }.compareTo(y.getOrElse(i) { 0L })
            if (c != 0) return c
        }
        return when {
            xp == null && yp == null -> 0
            xp == null -> 1
            yp == null -> -1
            else -> xp.compareTo(yp)
        }
    }

    /** Markdown to plain text for the dialog: no **, `, or # marks; bullets as •. */
    fun plain(markdown: String): String = markdown.lines().joinToString("\n") { line ->
        line.replace(Regex("^#{1,6}\\s+"), "")
            .replace(Regex("^\\s*[-*]\\s+"), "• ")
            .replace("**", "")
            .replace("`", "")
            .replace(Regex("\\[([^\\]]+)]\\([^)]+\\)"), "$1")
    }.trim()
}

/** Reads the whole stream if it is at most [max] bytes, else null (reading stops just past [max]). */
internal fun InputStream.readNBytesCapped(max: Long): ByteArray? {
    val out = java.io.ByteArrayOutputStream()
    val buf = ByteArray(16 * 1024)
    var total = 0L
    while (true) {
        val n = read(buf)
        if (n < 0) break
        total += n
        if (total > max) return null
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}

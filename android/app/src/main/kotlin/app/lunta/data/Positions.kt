package app.lunta.data

import org.json.JSONObject
import java.io.File

/**
 * Reading positions, in the files the Apple apps and the desktop app use (see
 * desktop/src-tauri/src/positions.rs): each device writes only its own
 * `<library>/positions/<device>.json`, `{paper: {offset, at (seconds since 2001), device}}`, and a
 * reader opens at the newest position from any device. The Syncer carries these files.
 *
 * Since 1.4.4 a spot can also have the PDF's page last read on the device (`page`, 0 is the first,
 * `pageY`, how far down it the top of the screen was, 0 to 1, and `pageAt`, when) and the device's
 * model (`model`). They are optional and kept when the
 * reading view's place is saved, so older apps read the file as before. A spot with only a page has
 * Swift's `Date.distantPast` as its `at`, which is never the newest reading-view place.
 */
class Positions(private val root: File, private val deviceId: String, private val label: String) {
    /** `from`: where it was saved, "your Mac", "your other Pixel 8 (Android)"…; null if on this device. */
    data class Latest(val offset: Int, val device: String, val mine: Boolean, val from: String? = null)

    /** The PDF's page (0 is the first) last read on any device, `y` of the way down it (0 its top),
     *  and `ago`, when ("2 hours ago"). */
    data class LatestPage(val page: Int, val mine: Boolean, val from: String?, val y: Double = 0.0, val ago: String = "")

    private val swiftEpoch = 978_307_200.0
    private fun dir() = File(root, "positions")
    private fun now() = System.currentTimeMillis() / 1000.0 - swiftEpoch

    private fun read(f: File): JSONObject = runCatching { JSONObject(f.readText()) }.getOrDefault(JSONObject())

    private fun write(mine: JSONObject) {
        dir().mkdirs()
        val tmp = File(dir(), ".$deviceId.json.tmp")
        tmp.writeText(mine.toString())
        tmp.renameTo(File(dir(), "$deviceId.json"))
    }

    @Synchronized
    fun save(paper: String, offset: Int) {
        val mine = read(File(dir(), "$deviceId.json"))
        val old = mine.optJSONObject(paper)
        // (a spot with only the PDF's page has no place yet: saved however near the start)
        if (old != null && time(old, reading = true) != null && kotlin.math.abs(old.optInt("offset") - offset) < 40) return
        // (the PDF's page kept)
        mine.put(paper, (old ?: JSONObject()).put("offset", offset).put("at", now()).put("device", label))
        write(mine)
    }

    /** Saves the PDF's page this device is at (0 is the first) and how far down it (`y`, 0 to 1),
     *  the reading view's place kept. */
    @Synchronized
    fun savePage(paper: String, page: Int, y: Double? = null) {
        val mine = read(File(dir(), "$deviceId.json"))
        // only the page read so far: a place no reader takes for the newest reading-view place
        val spot = mine.optJSONObject(paper) ?: JSONObject().put("offset", 0).put("at", DISTANT_PAST)
        if (y != null && y.isFinite()) spot.put("pageY", y.coerceIn(0.0, 1.0)) else spot.remove("pageY")
        mine.put(paper, spot.put("page", page.coerceAtLeast(0)).put("pageAt", now()).put("device", label))
        write(mine)
    }

    fun latest(paper: String): Latest? {
        val n = newest(paper, reading = true) ?: return null
        val device = n.spot.optString("device")
        return Latest(n.spot.optInt("offset"), device, n.mine, savedOn(device, n.spot.optString("model"), n.mine, n.kinds, label))
    }

    fun latestPage(paper: String): LatestPage? {
        val n = newest(paper, reading = false) ?: return null
        val s = n.spot
        val y = s.optDouble("pageY", 0.0).takeIf { it.isFinite() }?.coerceIn(0.0, 1.0) ?: 0.0
        return LatestPage(s.optInt("page"), n.mine, savedOn(s.optString("device"), s.optString("model"), n.mine, n.kinds, label),
            y, ago(now() - s.optDouble("pageAt", now())))
    }

    private class Newest(val spot: JSONObject, val mine: Boolean, val kinds: Map<String, Int>)

    /** The newest spot for a paper (its reading view's place, or its PDF's page), and how many
     *  devices of each kind keep positions in the library (this one included). */
    private fun newest(paper: String, reading: Boolean): Newest? {
        var best: Triple<JSONObject, Double, Boolean>? = null
        val kinds = mutableMapOf(label to 1)
        for (f in dir().listFiles().orEmpty()) {
            if (f.name.startsWith(".") || f.extension != "json") continue
            val all = read(f)
            val mine = f.name == "$deviceId.json"
            if (!mine) {
                // the device's kind, as its newest spot says (an iPad's older spots say "iPhone")
                var kind: String? = null
                var at = Double.NEGATIVE_INFINITY
                for (k in all.keys()) {
                    val s = all.optJSONObject(k) ?: continue
                    val t = maxOf(s.optDouble("at", DISTANT_PAST), s.optDouble("pageAt", DISTANT_PAST))
                    if (t > at) { at = t; kind = s.optString("device") }
                }
                kind?.let { kinds[it] = (kinds[it] ?: 0) + 1 }
            }
            val s = all.optJSONObject(paper) ?: continue
            val t = time(s, reading) ?: continue
            val b = best
            if (b == null || t > b.second) best = Triple(s, t, mine)
        }
        return best?.let { Newest(it.first, it.third, kinds) }
    }

    companion object {
        /** Swift's `Date.distantPast` as JSONEncoder writes it (seconds since 2001). */
        const val DISTANT_PAST = -63_114_076_800.0

        /** When a spot was saved: its reading view's place (`reading`) or its PDF's page. */
        fun time(s: JSONObject, reading: Boolean): Double? =
            if (reading) s.optDouble("at", DISTANT_PAST).takeIf { it > DISTANT_PAST }
            else if (s.has("page")) s.optDouble("pageAt", DISTANT_PAST).takeIf { it > DISTANT_PAST }
            else null

        /** How long ago, in a few words, from seconds: "just now", "5 min ago", "2 hours ago",
         *  "yesterday", "12 days ago" (as the Apple apps and positions.rs say it). */
        fun ago(secs: Double): String {
            val min = Math.round(secs / 60.0)
            if (min < 1) return "just now"
            if (min < 60) return "$min min ago"
            val hours = Math.round(min / 60.0)
            if (hours < 24) return if (hours == 1L) "1 hour ago" else "$hours hours ago"
            val days = Math.round(hours / 24.0)
            return if (days <= 1) "yesterday" else "$days days ago"
        }

        /**
         * Where a spot was saved, as the Apple apps say it (apple/Shared/ReadingSpot.swift): "your
         * Mac"; with several devices of its kind, its model ("your MacBook Pro") where it has one,
         * else "your other …" (this device's kind) or "one of your iPhones". Null when it is this
         * device's. Never a device's own name.
         */
        fun savedOn(device: String, model: String, mine: Boolean, kinds: Map<String, Int>, here: String): String? {
            if (mine) return null
            val same = device == here
            if ((kinds[device] ?: 1) <= 1 && !same) return "your $device"
            if (model.isNotEmpty()) return "your $model"
            return if (same) "your other $device" else "one of your ${device}s"
        }
    }
}

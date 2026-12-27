package app.lunta.ui

import java.net.URI

/**
 * What a figure download from a journal's page (Journal.kt) sends to each address it asks, the
 * figure's and every redirect's, decided again at each: as a browser would, the page's whole
 * address only to the page's own origin and its origin alone elsewhere (nothing from https to
 * http), and the cookies only to the page's own site (the journal's, where you may have signed
 * in), not to a CDN or another site a figure redirects to. A figure that needs more is fetched by
 * the page itself.
 */
internal object FigureRequest {
    const val MAX_REDIRECTS = 5

    private fun parse(u: String): URI? = runCatching { URI(u) }.getOrNull()?.takeIf {
        val s = it.scheme?.lowercase()
        (s == "https" || s == "http") && !it.host.isNullOrEmpty()
    }

    /** "https://www.nature.com" (the port when it isn't the scheme's), null for anything but http(s). */
    fun origin(url: String): String? {
        val u = parse(url) ?: return null
        val scheme = u.scheme.lowercase()
        val port = if (u.port == -1 || (scheme == "https" && u.port == 443) || (scheme == "http" && u.port == 80)) "" else ":${u.port}"
        return "$scheme://${u.host.lowercase()}$port"
    }

    /** The Referer for `target` from the page at `page` (strict-origin-when-cross-origin), or null. */
    fun referer(target: String, page: String): String? {
        val t = origin(target) ?: return null
        val p = origin(page) ?: return null
        if (p.startsWith("https:") && t.startsWith("http:")) return null
        return if (t == p) page.substringBefore('#') else "$p/"
    }

    /** The site a host is part of, near enough: nature.com for www.nature.com, bbc.co.uk for www.bbc.co.uk. */
    fun site(host: String): String {
        val h = host.lowercase().trimEnd('.')
        if (h.startsWith("[") || h.all { it.isDigit() || it == '.' }) return h
        val labels = h.split('.')
        if (labels.size <= 2) return h
        // a country's second level (co.uk, ac.jp, com.au) is part of the suffix
        val n = if (labels.last().length == 2 && labels[labels.size - 2].length <= 3) 3 else 2
        return labels.takeLast(n).joinToString(".")
    }

    /** Whether the page's cookies for `target` go with a request for it. */
    fun sendsCookies(target: String, page: String): Boolean {
        val t = parse(target) ?: return false
        val p = parse(page) ?: return false
        return site(t.host) == site(p.host)
    }

    /** The headers for one request for `target` (User-Agent and Accept apart). */
    fun headers(target: String, page: String, cookieFor: (String) -> String?): Map<String, String> = buildMap {
        referer(target, page)?.let { put("Referer", it) }
        if (sendsCookies(target, page)) cookieFor(target)?.takeIf { it.isNotEmpty() }?.let { put("Cookie", it) }
    }

    /** A redirect's Location joined to the address it came from; null when it isn't http(s). */
    fun next(from: String, location: String?): String? {
        if (location.isNullOrBlank()) return null
        val joined = runCatching { URI(from).resolve(location.trim()).toString() }.getOrNull() ?: return null
        return joined.takeIf { origin(it) != null }
    }
}

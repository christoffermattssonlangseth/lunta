package app.lunta.ui

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.graphics.Rect
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.webkit.*
import java.io.ByteArrayInputStream
import java.io.File

const val READER_HOST = "lunta.local"

/** Both readers keep Android's selection handles and show the same Compose selection bar. */
open class SelectionWebView(context: Context) : WebView(context) {
    // text selection is offered through the app's own highlight bar: the system's floating menu is emptied
    override fun startActionMode(callback: ActionMode.Callback?): ActionMode? = super.startActionMode(quiet(callback))
    override fun startActionMode(callback: ActionMode.Callback?, type: Int): ActionMode? = super.startActionMode(quiet(callback), type)

    private fun quiet(cb: ActionMode.Callback?): ActionMode.Callback? = when (cb) {
        null -> null
        is ActionMode.Callback2 -> object : ActionMode.Callback2() {
            override fun onCreateActionMode(m: ActionMode, menu: Menu) = cb.onCreateActionMode(m, menu).also { menu.clear() }
            override fun onPrepareActionMode(m: ActionMode, menu: Menu): Boolean { cb.onPrepareActionMode(m, menu); menu.clear(); return true }
            override fun onActionItemClicked(m: ActionMode, item: MenuItem) = false
            override fun onDestroyActionMode(m: ActionMode) = cb.onDestroyActionMode(m)
            override fun onGetContentRect(m: ActionMode, v: View, outRect: Rect) = cb.onGetContentRect(m, v, outRect)
        }
        else -> object : ActionMode.Callback {
            override fun onCreateActionMode(m: ActionMode, menu: Menu) = cb.onCreateActionMode(m, menu).also { menu.clear() }
            override fun onPrepareActionMode(m: ActionMode, menu: Menu): Boolean { cb.onPrepareActionMode(m, menu); menu.clear(); return true }
            override fun onActionItemClicked(m: ActionMode, item: MenuItem) = false
            override fun onDestroyActionMode(m: ActionMode) = cb.onDestroyActionMode(m)
        }
    }
}

/**
 * The reading view's web view. It serves the unpacked EPUB (and the Apple apps' reader scripts, with
 * [bridge.js]) from https://lunta.local/, injects the scripts into the continuous document, and
 * receives what those scripts post to window.webkit.messageHandlers through [LuntaBridge].
 */
@SuppressLint("SetJavaScriptEnabled", "ViewConstructor")
class LuntaWebView(context: Context, private val bookDir: File, bridge: LuntaBridge) : SelectionWebView(context) {
    private val readerScripts = listOf("style.js", "tracking.js", "narration.js", "annotation.js", "position.js", "paged.js", "find.js", "summary.js", "titlepage.js")

    init {
        settings.javaScriptEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.domStorageEnabled = false
        settings.setSupportZoom(false)
        settings.builtInZoomControls = false
        settings.mediaPlaybackRequiresUserGesture = true
        addJavascriptInterface(bridge, "LuntaNative")
        webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                if (request.url.host != READER_HOST) return notFoundIfLocal(request)
                return serve(request.url.path ?: "")
            }
            // The page never leaves the paper. bridge.js already sends taps on web links and on the
            // citation card's "Add to Lunta" to the app; anything that still navigates ends up here:
            // lunta://cite?… goes to the app, a web link the reader tapped opens in the browser.
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val u = request.url
                if (u.host == READER_HOST && u.scheme == "https") return false
                // anything else only by the reader's tap on a link in the page itself (never a frame)
                if (!request.hasGesture() || !request.isForMainFrame) return true
                val scheme = u.scheme?.lowercase()
                when {
                    scheme == "lunta" && u.host == "cite" -> bridge.post("__cite", org.json.JSONObject.quote(u.toString()))
                    isOutsideLink(u.toString()) -> bridge.post("__link", org.json.JSONObject.quote(u.toString()))
                }
                return true
            }
        }
    }

    private fun notFoundIfLocal(r: WebResourceRequest): WebResourceResponse? = null

    private fun serve(path: String): WebResourceResponse {
        val parts = path.trimStart('/').split('/')
        if (parts.firstOrNull() == "reader" && parts.size == 2 && parts[1].matches(Regex("[A-Za-z0-9._-]+"))) {
            return runCatching { response(mime(parts[1]), context.assets.open("reader/${parts[1]}").readBytes()) }.getOrElse { notFound() }
        }
        if (parts.firstOrNull() == "epub" && parts.size >= 2) {
            val rel = parts.drop(1).joinToString("/")
            val f = File(bookDir, rel).canonicalFile
            if (!f.path.startsWith(bookDir.canonicalPath + File.separator) || !f.isFile) return notFound()
            var data = f.readBytes()
            val mime = mime(f.name)
            // every page of the book (another chapter a link leads to as well): no scripts of its own
            val nonce = newNonce()
            if (mime == "application/xhtml+xml" || mime == "text/html") {
                var text = withCspMeta(String(data, Charsets.UTF_8), nonce)
                if (f.name == "all.xhtml") {
                    val i = text.lastIndexOf("</body>")
                    if (i >= 0) {
                        val tags = (listOf("bridge.js") + readerScripts).joinToString("\n") { "<script nonce=\"$nonce\" src=\"/reader/$it\"></script>" }
                        text = text.substring(0, i) + tags + "\n" + text.substring(i)
                    }
                }
                data = text.toByteArray(Charsets.UTF_8)
            }
            return response(mime, data, mapOf("Content-Security-Policy" to readerCsp(nonce)))
        }
        return notFound()
    }

    private fun response(mime: String, data: ByteArray, headers: Map<String, String> = emptyMap()) =
        WebResourceResponse(mime, "utf-8", 200, "OK", mapOf("Cache-Control" to "no-store") + headers, ByteArrayInputStream(data))

    private fun notFound() = WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), ByteArrayInputStream(ByteArray(0)))

    private fun mime(name: String): String = when (name.substringAfterLast('.').lowercase()) {
        "xhtml", "xht" -> "application/xhtml+xml"
        "html", "htm" -> "text/html"
        "css" -> "text/css"
        "js" -> "text/javascript"
        "svg" -> "image/svg+xml"
        "png" -> "image/png"
        "jpg", "jpeg" -> "image/jpeg"
        "gif" -> "image/gif"
        "webp" -> "image/webp"
        "woff" -> "font/woff"
        "woff2" -> "font/woff2"
        "otf" -> "font/otf"
        "ttf" -> "font/ttf"
        "mml" -> "application/mathml+xml"
        else -> "application/octet-stream"
    }
}

private val nonceRandom = java.security.SecureRandom()

private fun newNonce(): String {
    val b = ByteArray(16)
    nonceRandom.nextBytes(b)
    return b.joinToString("") { "%02x".format(it) }
}

/**
 * The reading view's Content Security Policy (as desktop/src-tauri/src/lib.rs reader_csp): only
 * Lunta's reader scripts run (they carry the nonce; the app's evaluateJavascript runs regardless),
 * never a script, event attribute or javascript: link that came with the paper (an imported EPUB's,
 * markup a converter let through), so the paper can't reach [LuntaBridge] or change a setting.
 * Nothing from the web ([NO_REMOTE]); no frames (LuntaNative would be in them too), plugins,
 * workers, forms or <base>.
 */
internal fun readerCsp(nonce: String) =
    "script-src 'nonce-$nonce' 'unsafe-eval'; $NO_REMOTE; worker-src 'none'; base-uri 'none'; form-action 'none'"

/** Nothing from the web: images, media, fonts and style sheets only from the book (as core/src/epub.rs NO_REMOTE, also in the page). */
internal const val NO_REMOTE =
    "img-src 'self' data: blob:; media-src 'self' data: blob:; font-src 'self' data:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-src 'none'; child-src 'none'; object-src 'none'"

/** The policy as a <meta> at the very start of the document's <head> too (before anything of the paper's). */
internal fun withCspMeta(text: String, nonce: String): String {
    val meta = "<meta http-equiv=\"Content-Security-Policy\" content=\"${readerCsp(nonce)}\"/>"
    val m = Regex("<head(\\s[^>]*)?/?>", RegexOption.IGNORE_CASE).find(text) ?: return text
    if (m.value.endsWith("/>")) return text.substring(0, m.range.first) + "<head>$meta</head>" + text.substring(m.range.last + 1)
    return text.substring(0, m.range.last + 1) + meta + text.substring(m.range.last + 1)
}

/** A link the reading view may open outside the app: http(s) and mailto only. */
fun isOutsideLink(u: String): Boolean {
    val s = u.trimStart().lowercase()
    return s.startsWith("http://") || s.startsWith("https://") || s.startsWith("mailto:")
}

/** window.webkit.messageHandlers.<name>.postMessage(body) from the page, delivered on the main thread. */
class LuntaBridge(private val onMessage: (name: String, bodyJson: String) -> Unit) {
    private val main = Handler(Looper.getMainLooper())

    @JavascriptInterface
    fun post(name: String, body: String) {
        main.post { onMessage(name, body) }
    }
}

package app.lunta.ui

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.*
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewAssetLoader
import app.lunta.AppModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.lunta_core.Annotation
import uniffi.lunta_core.AnnotationKind
import uniffi.lunta_core.Paper
import java.io.ByteArrayInputStream
import java.io.File

private const val PDF_URL = "https://appassets.androidplatform.net/pdf/index.html"

/** A separate origin from the EPUB. No navigation, frames, library paths or network fallback.
 *  WebView's default MIME lookup doesn't reliably recognise ES modules or WebAssembly. */
@SuppressLint("SetJavaScriptEnabled", "ViewConstructor")
internal class PdfWebView(context: Context, file: File) : SelectionWebView(context) {
    var receive: ((String, String) -> Unit)? = null

    init {
        settings.javaScriptEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.setSupportZoom(false)
        val loader = WebViewAssetLoader.Builder()
            .addPathHandler("/pdf/") { path ->
                if (path.split('/').any { it == ".." || it.isEmpty() }) return@addPathHandler null
                val type = when (path.substringAfterLast('.')) {
                    "html" -> "text/html"
                    "js", "mjs" -> "text/javascript"
                    "css" -> "text/css"
                    "wasm" -> "application/wasm"
                    "svg" -> "image/svg+xml"
                    "png" -> "image/png"
                    "gif" -> "image/gif"
                    else -> "application/octet-stream"
                }
                runCatching { WebResourceResponse(type, null, context.assets.open("pdf/$path")) }.getOrNull()
            }
            .addPathHandler("/paper/") { path ->
                if (path != "current.pdf") return@addPathHandler null
                runCatching {
                    WebResourceResponse("application/pdf", null, 200, "OK",
                        mapOf("Cache-Control" to "no-store", "X-Content-Type-Options" to "nosniff"), file.inputStream())
                }.getOrNull()
            }.build()
        addJavascriptInterface(LuntaBridge { name, json -> receive?.invoke(name, json) }, "LuntaNative")
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse =
                loader.shouldInterceptRequest(request.url)
                    ?: WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), ByteArrayInputStream(ByteArray(0)))

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (request.isForMainFrame) receive?.invoke("failed", "true")
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                receive?.invoke("failed", "true")
                return true
            }
        }
    }

    fun goTo(page: Int, y: Double) = evaluateJavascript("luntaPdf.goTo($page, $y)", null)
}

internal data class PdfPosition(val page: Int, val y: Double)

// Only the fields the desktop renderer uses. In particular spans are private to PDFKit.
private fun pdfHighlights(list: List<Annotation>): String {
    val items = JSONArray()
    for (a in list) {
        val kind = when (a.kind) {
            AnnotationKind.HIGHLIGHT -> "Highlight"
            AnnotationKind.UNDERLINE -> "Underline"
            AnnotationKind.NOTE -> "Note"
            else -> continue
        }
        items.put(JSONObject().put("id", a.id).put("kind", kind).put("location", a.location)
            .put("quote", a.quote).put("prefix", a.prefix).put("suffix", a.suffix).put("position", a.position)
            .put("created", a.created).put("color", a.color).put("note", a.note))
    }
    return items.toString()
}

@Composable
internal fun BoxScope.PdfWebPages(
    model: AppModel, paper: Paper, file: File, zoom: Float,
    onReady: (PdfWebView, Int) -> Unit, onPosition: (PdfPosition) -> Unit, onFailure: () -> Unit,
) {
    val ctx = LocalContext.current
    val lib = model.library ?: return
    val scope = rememberCoroutineScope()
    val web = remember(ctx, file) { runCatching { PdfWebView(ctx, file) }.getOrNull() }
    if (web == null) {
        LaunchedEffect(Unit) { onFailure() }
        return
    }
    var ready by remember { mutableStateOf(false) }
    var hasSelection by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<Annotation?>(null) }
    var pending by remember { mutableStateOf<(suspend (JSONObject) -> Unit)?>(null) }
    var revision by remember { mutableIntStateOf(0) }

    fun requestSelection(action: suspend (JSONObject) -> Unit) {
        if (pending != null) return
        pending = action
        web.evaluateJavascript("luntaPdf.selection()", null)
    }

    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = {
            web.receive = { name, json ->
                val value = runCatching { JSONTokener(json).nextValue() }.getOrNull()
                when (name) {
                    "ready" -> {
                        val count = (value as? Number)?.toInt() ?: 0
                        if (count > 0) { ready = true; onReady(web, count) } else onFailure()
                    }
                    "failed" -> onFailure()
                    "position" -> if (value is JSONObject) {
                        val page = value.optInt("page", -1)
                        val y = value.optDouble("y")
                        if (page >= 0 && y in 0.0..1.0) onPosition(PdfPosition(page, y))
                    }
                    "selection" -> hasSelection = value == true
                    "passage" -> {
                        val action = pending
                        if (action != null) scope.launch {
                            try {
                                if (value is JSONObject && value.optString("quote").isNotBlank()) action(value)
                                else model.info = "Select some text first."
                            } finally { pending = null }
                        }
                    }
                    "clicked" -> if (value is String) scope.launch {
                        editing = withContext(Dispatchers.IO) { lib.annotations(paper.id).firstOrNull { it.id == value } }
                    }
                }
            }
            web.loadUrl(PDF_URL)
            web
        },
        onRelease = { it.receive = null; it.destroy() },
    )
    if (!ready) {
        CircularProgressIndicator(Modifier.align(Alignment.Center))
        // Old WebViews may not even parse the module script, so no failure message arrives.
        LaunchedEffect(web) { delay(30_000); if (!ready) onFailure() }
    }
    LaunchedEffect(ready, zoom) {
        if (ready) web.evaluateJavascript("luntaPdf.zoom($zoom)", null)
    }
    LaunchedEffect(ready, revision, model.annotationsRestored, paper.annotationCount) {
        if (!ready) return@LaunchedEffect
        val items = withContext(Dispatchers.IO) { pdfHighlights(lib.annotations(paper.id)) }
        web.evaluateJavascript("luntaPdf.highlights($items)", null)
    }
    SelectionBar(hasSelection && pending == null, { color, edit ->
        requestSelection { passage ->
            val saved = runCatching { saveReaderSelection(lib, paper.id, "pdf", passage, color) }
                .getOrElse { model.info = it.message ?: "Couldn't highlight"; return@requestSelection }
            web.evaluateJavascript("luntaPdf.clear()", null)
            hasSelection = false
            revision++
            if (edit) editing = saved
            model.reload()
        }
    }, {
        requestSelection { passage ->
            val text = withContext(Dispatchers.IO) { lib.quoteWithCitation(paper.id, passage.getString("quote"), "") }
            if (text != null) copyText(ctx, "quote with its citation", text)
        }
    })
    editing?.let { a -> HighlightEditor(model, a, scope, { editing = null }) { revision++ } }
}

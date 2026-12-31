package app.lunta.ui

import android.content.Intent
import android.net.Uri
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.FormatListBulleted
import androidx.compose.material.icons.automirrored.filled.Undo
import androidx.compose.material.icons.automirrored.outlined.Notes
import androidx.compose.material.icons.filled.*
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.lunta.*
import app.lunta.ai.OnDeviceAi
import app.lunta.listen.*
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.lunta_core.*
import uniffi.lunta_core.Annotation
import java.io.File
import kotlin.coroutines.resume

private val COLORS = listOf("yellow", "green", "blue", "pink")

/** The reader's themes (ReaderTheme.swift): name, page colour, text colour, dark or not (null: the system's). */
private data class ReaderTheme(val key: String, val name: String, val page: Color?, val text: Color, val dark: Boolean?)
private val THEMES = listOf(
    ReaderTheme("automatic", "Automatic", null, Color(0xFF1C1C1F), null),
    ReaderTheme("light", "Light", Color.White, Color(0xFF1C1C1F), false),
    ReaderTheme("paper", "Paper", Color(0xFFF5ECD9), Color(0xFF3B3026), false),
    ReaderTheme("quiet", "Quiet", Color(0xFF2A2927), Color(0xFFC9C4BA), true),
    ReaderTheme("black", "Black", Color.Black, Color(0xFFD9D6CE), true),
)

/** The reader: the reading view (EPUB in a web view with the Apple apps' scripts) or the PDF. */
@Composable
fun ReaderScreen(model: AppModel, id: String, pdf: Boolean) {
    val p = model.paper(id)
    if (p == null) { LaunchedEffect(Unit) { model.pop() }; return }
    if (pdf) PdfReader(model, p) else EpubReader(model, p)
}

private data class TocItem(val title: String, val level: Int, val anchor: String)

/** The highlight just made in highlight mode (AutoHighlighter in Highlights.swift). */
private data class AutoMark(val id: String, val start: Int, val end: Int, val at: Long)

/** What find in paper found: [count] matches (more if [capped]), the [index]th shown (-1: none). */
private data class FindResult(val count: Int, val index: Int, val capped: Boolean)

private fun findResult(json: String?): FindResult? =
    json?.takeIf { it != "null" }?.let { runCatching { JSONObject(it) }.getOrNull() }
        ?.let { FindResult(it.optInt("count"), it.optInt("index", -1), it.optBoolean("capped")) }

/** Text size steps, as on the iPhone (ReaderAppearanceSheet). */
private const val MIN_SCALE = 0.7f
private const val MAX_SCALE = 2.2f

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
private fun EpubReader(model: AppModel, paper: Paper) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val id = paper.id
    var book by remember { mutableStateOf<EpubBook?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var web by remember { mutableStateOf<LuntaWebView?>(null) }
    var chrome by remember { mutableStateOf(true) }
    var hasSelection by remember { mutableStateOf(false) }
    var showToc by remember { mutableStateOf(false) }
    var showList by remember { mutableStateOf(false) }
    var exportingComments by remember { mutableStateOf(false) }
    var checkingStatistics by remember { mutableStateOf(false) }
    var importingMarks by remember { mutableStateOf(false) }
    var showRefs by remember { mutableStateOf(false) }
    var showAppearance by remember { mutableStateOf(false) }
    var overflow by remember { mutableStateOf(false) }
    var scale by remember { mutableFloatStateOf(model.settings.readerScale) }
    var paged by remember { mutableStateOf(model.settings.readerPaged) }
    var annotations by remember { mutableStateOf<List<Annotation>>(emptyList()) }
    // times the page's highlights were drawn: the figure viewer's caption shows them again after each
    var marksDrawn by remember { mutableIntStateOf(0) }
    var editing by remember { mutableStateOf<Annotation?>(null) }
    var figure by remember { mutableStateOf<FigureOpen?>(null) }
    var figures by remember { mutableStateOf<List<ReaderFigure>>(emptyList()) }
    var showFigures by remember { mutableStateOf(false) }
    var figureCards by remember { mutableStateOf(model.settings.readerFigureCards) }
    var hlMode by remember { mutableStateOf(model.settings.highlightMode) }
    var hlColor by remember { mutableStateOf(model.settings.highlightModeColor) }
    var hlMenu by remember { mutableStateOf(false) }
    var themeKey by remember { mutableStateOf(model.settings.readerTheme) }
    val lastAuto = remember { arrayOfNulls<AutoMark>(1) }
    val autoLock = remember { Mutex() }
    var resumeNote by remember { mutableStateOf<String?>(null) }
    // find in paper
    var findOn by remember { mutableStateOf(false) }
    var findQuery by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<FindResult?>(null) }
    var searched by remember { mutableStateOf("") }
    var findOrigin by remember { mutableStateOf<Int?>(null) }
    var findMoved by remember { mutableStateOf(false) }
    var findBack by remember { mutableStateOf<Int?>(null) }
    var restored by remember { mutableStateOf(false) }
    val lib = model.library!!
    val refsState = remember(id) { ReferencesState(scope, lib, model) }
    // the Summary card and Ask (on-device AI: app/lunta/ai)
    val summary = remember(id) { app.lunta.ai.OnDeviceAi.init(ctx); app.lunta.ai.SummaryCard(scope, lib, id, paper.meta.title, lib.paper(id)?.meta?.abstractText ?: paper.meta.abstractText) }
    DisposableEffect(id) { onDispose { summary.close() } }
    var showAsk by remember { mutableStateOf(false) }
    // Explain (ExplainUi.kt): who is writing an explanation now; Settings › Explanations; the question before sharing
    val explanations = remember { app.lunta.data.Explanations(ctx) }
    var explaining by remember { mutableStateOf<String?>(null) }
    var explainSetup by remember { mutableStateOf(false) }
    var consentAsk by remember { mutableStateOf<ExplainConsentAsk?>(null) }
    fun keptFromAi() = (model.paper(id) ?: paper).keepFromAi

    LaunchedEffect(id) {
        try {
            book = withContext(Dispatchers.IO) { lib.openEpub(id) }
        } catch (e: Exception) { failure = e.message ?: "Couldn't open the reading view" }
    }
    LaunchedEffect(Unit) { delay(2500); chrome = false }

    suspend fun js(code: String): String? = suspendCancellableCoroutine { c ->
        val w = web
        if (w == null) c.resume(null) else w.evaluateJavascript(code) { c.resume(it) }
    }
    fun jsString(code: String): suspend () -> String? = {
        js(code)?.takeIf { it != "null" }?.let { (JSONTokener(it).nextValue() as? String) }
    }
    // Listen (app/lunta/listen): the paper read aloud, the page following the voice
    val listen = remember(id) { ReaderListen(scope, model, paper) { code -> jsString(code)() } }
    DisposableEffect(id) { onDispose { listen.detach() } }

    /** Highlight mode and its colour in the page (the page colours a selection at once while on). */
    fun hlModeJS() = "window.luntaHLMode = $hlMode; window.luntaHLColor = '$hlColor';" +
        "document.documentElement.classList.toggle('m-hlmode', $hlMode); document.documentElement.setAttribute('data-hlcolor', '$hlColor');"

    // regions marked on figures (core figmark.rs, Figures.kt): mark id -> (figure, image) among the page's figures
    var placed by remember { mutableStateOf<Map<String, Pair<Int, Int>>>(emptyMap()) }
    fun imageFile(src: String): File? = book?.dir?.let { figureFile(File(it), src) }
    suspend fun placeMarks(list: List<Annotation>): Map<String, Pair<Int, Int>> {
        val marks = list.filter { it.isFigureMark() }
        if (marks.isEmpty() || figures.isEmpty()) return emptyMap()
        val figs = figures.map { f -> FigureImages(f.label, f.images.map { src -> imageFile(src)?.path ?: src }) }
        return withContext(Dispatchers.IO) { placeFigureMarks(marks, figs) }.associate { it.annotationId to (it.figure.toInt() to it.image.toInt()) }
    }

    suspend fun refreshHighlights() {
        val list = withContext(Dispatchers.IO) { lib.annotations(id) }
        annotations = list
        val items = org.json.JSONArray()
        for (a in list.filter { it.location == "epub" }) {
            items.put(JSONObject().put("id", a.id).put("quote", a.quote).put("prefix", a.prefix).put("suffix", a.suffix)
                .put("color", a.color).put("note", a.note).put("start", a.position.toIntOrNull() ?: 0)
                // an explanation is marked as one (a faint tint and a ✦); tapping it shows it (ExplanationDialog)
                .put("ex", a.isExplanation()))
        }
        // the title page with the library's details as they are now (TitlePage.kt): drawn, not
        // written, so the highlights are found in the same text
        val meta = (model.paper(id) ?: paper).meta
        js(TitlePage.js(meta.title, meta.authors, meta.journal, meta.date, meta.doi))
        js("luntaApplyAnnotations(${JSONObject.quote(items.toString())})")
        // a badge on each figure's card for the regions marked on it
        placed = placeMarks(list)
        val by = JSONObject()
        for (a in list) placed[a.id]?.let { (fi, _) ->
            (by.optJSONArray(fi.toString()) ?: org.json.JSONArray().also { by.put(fi.toString(), it) }).put(a.color)
        }
        js("window.luntaFigures && luntaFigures.setRegions && luntaFigures.setRegions(${JSONObject.quote(by.toString())})")
        marksDrawn++
    }
    // the page's figures came after its highlights were drawn: their cards' badges now
    LaunchedEffect(figures.size, restored) { if (figures.isNotEmpty() && restored) refreshHighlights() }
    // a deleted or changed highlight put back by Undo (AppModel.undoAnnotations)
    LaunchedEffect(model.annotationsRestored) { if (model.annotationsRestored > 0 && restored) refreshHighlights() }
    // Highlight Sentence while listening to this paper: the new highlight shows
    LaunchedEffect(Narrator.highlightsMade) {
        if (Narrator.highlightsMade > 0 && Narrator.paperId == id && restored) refreshHighlights()
    }

    suspend fun savePosition() {
        if (!restored) return
        val o = js("luntaReadingOffset()")?.toDoubleOrNull()?.toInt() ?: return
        withContext(Dispatchers.IO) { model.positions?.save(id, o) }
    }

    suspend fun pageReady() {
        js(hlModeJS())
        refreshHighlights()
        listen.attach()
        summary.pageReady { js(it) }
        if (restored) return
        val spot = withContext(Dispatchers.IO) { model.positions?.latest(id) }
        if (spot != null && spot.offset > 300) {
            delay(350)
            js("luntaScrollToOffset(${spot.offset})")
            resumeNote = spot.from?.let { "Continuing where you left off on $it" } ?: "Continuing where you left off"
            delay(300)
        }
        restored = true
        scope.launch { delay(3000); resumeNote = null }
    }

    // a summary's Open in Paper: the highlight, once the page is ready
    val jump = model.outline.jump
    LaunchedEffect(jump, restored) {
        val j = jump ?: return@LaunchedEffect
        if (j.first != id || !restored) return@LaunchedEffect
        model.outline.jump = null
        delay(300)
        js("luntaShowAnnotation('${j.second.filter { it.isLetterOrDigit() || it == '-' }}')")
    }

    suspend fun saveSelection(o: JSONObject, color: String) = saveReaderSelection(lib, id, "epub", o, color)

    /** Copy with Citation: the selected passage in curly quotes, cited author–year, with the paper's lunta://
     *  link on the next line (core quote_with_citation). */
    suspend fun copySelectionWithCitation() {
        val quote = jsString("luntaSelection()")()?.let { runCatching { JSONObject(it).optString("quote") }.getOrNull() }?.takeIf { it.isNotBlank() }
            ?: jsString("String(window.getSelection() || '')")()?.takeIf { it.isNotBlank() }
            ?: run { model.info = "Select some text first."; return }
        val text = withContext(Dispatchers.IO) { lib.quoteWithCitation(id, quote, "") } ?: return
        copyText(ctx, "quote with its citation", text)
    }

    suspend fun addHighlight(color: String, thenEdit: Boolean = false) {
        val sel = jsString("luntaSelection()")() ?: run { model.info = "Select some text first, then highlight it."; return }
        val saved = saveSelection(JSONObject(sel), color)
        js("window.getSelection().removeAllRanges()")
        hasSelection = false
        model.reload()
        refreshHighlights()
        if (thenEdit) editing = saved
    }

    /** Explain (Explain.swift, desktop reader.ts): the selection and an equation's LaTeX, read before a
     *  dialog can take the selection away; then the model on this phone, or the service in Settings
     *  once the reader has said yes for this paper; the explanation shown when it is in. */
    suspend fun explainSelection() {
        if (explaining != null || keptFromAi()) return
        val o = jsString("luntaSelection()")()?.let { runCatching { JSONObject(it) }.getOrNull() }?.takeIf { it.optString("quote").isNotBlank() }
            ?: run { model.info = "Lunta couldn't find the selected passage in the paper's text. Try selecting a bit less, or one sentence."; return }
        val tex = jsString("window.luntaEquationTeX ? luntaEquationTeX() : ''")() ?: ""
        val ex = explanations
        val phone = ex.provider == "phone"
        val service = ex.service
        // null: the model on this phone
        val cloud: CloudModel? = if (phone) {
            if (!OnDeviceAi.usable) { explainSetup = true; return }
            null
        } else {
            if (service == null) { explainSetup = true; return }
            val key = withContext(Dispatchers.IO) { ex.key(service) }
                ?: run { model.info = "Lunta couldn't read the API key from this phone's key store. Save it again in Settings › Explanations."; return }
            if (explainSetupProblem(ex, key) != null) { explainSetup = true; return }
            when (ex.consent(service, id)) {
                false -> { model.info = "You chose Not for This Paper with ${ex.name}. You can reset this choice in Settings › Explanations."; return }
                null -> {
                    val reply = CompletableDeferred<Boolean?>()
                    consentAsk = ExplainConsentAsk(ex.name, ex.recipient, reply)
                    val ok = reply.await() ?: return   // dismissed: the paper stays undecided
                    // (the service may have changed while asking: the answer is for the one asked about)
                    if (ex.service != service) return
                    ex.setConsent(service, id, ok)
                    if (!ok || keptFromAi()) return
                }
                true -> Unit
            }
            ex.model(key)
        }
        val who = if (cloud == null) phoneModelLabel else ex.name
        val quote = o.optString("quote")
        val start = o.optInt("start").coerceAtLeast(0)
        js("window.getSelection().removeAllRanges()")
        hasSelection = false
        explaining = who
        js("window.luntaExplaining && luntaExplaining($start, ${quote.length}, ${JSONObject.quote(who)})")
        val r = runCatching {
            if (cloud == null) explainOnPhone(lib, id, quote, start, o.optString("prefix"), o.optString("suffix"), ex.aboutMe, tex)
            else withContext(Dispatchers.IO) {
                lib.explainPassage(id, quote, start.toULong(), o.optString("prefix"), o.optString("suffix"), ex.aboutMe, tex, cloud)
            }
        }
        explaining = null
        model.reload()
        refreshHighlights()   // the explanation marked, or the ✦… taken away
        r.onSuccess { editing = it }.onFailure { model.info = explainFailure(it) }
    }

    // Highlight mode: the page coloured a finished selection (it stopped changing for a moment) and
    // sends it ([json]) to be saved. A selection overlapping the highlight just made (adjusted within
    // a minute, no note added) replaces it rather than adding a second one.
    suspend fun autoHighlight(json: String) = autoLock.withLock {
        if (!hlMode) { refreshHighlights(); return@withLock }
        val o = runCatching { JSONObject(json) }.getOrNull()
            ?: jsString("luntaSelection()")()?.let { runCatching { JSONObject(it) }.getOrNull() }
            ?: run { refreshHighlights(); return@withLock }
        val start = o.optInt("start")
        val end = start + o.optString("quote").length
        val l = lastAuto[0]
        if (l != null && System.currentTimeMillis() - l.at < 60_000 && start < l.end && end > l.start) {
            val old = withContext(Dispatchers.IO) { lib.annotations(id) }.firstOrNull { it.id == l.id }
            if (old != null && old.note.isBlank()) {
                if (start == l.start && end == l.end) { js("window.getSelection().removeAllRanges()"); hasSelection = false; refreshHighlights(); return@withLock }
                withContext(Dispatchers.IO) { lib.deleteAnnotation(id, old.id) }
            }
        }
        val saved = runCatching { saveSelection(o, hlColor) }.getOrElse { model.info = it.message ?: "Couldn't highlight"; refreshHighlights(); return@withLock }
        lastAuto[0] = AutoMark(saved.id, start, end, System.currentTimeMillis())
        js("window.getSelection().removeAllRanges()")
        hasSelection = false
        model.reload()
        refreshHighlights()
    }

    fun setHighlightMode(on: Boolean) {
        hlMode = on
        model.settings.highlightMode = on
        scope.launch { js(hlModeJS()) }
    }
    fun setHighlightColor(c: String) { hlColor = c; model.settings.highlightModeColor = c; scope.launch { js(hlModeJS()) } }
    fun setTheme(k: String) {
        themeKey = k
        model.settings.readerTheme = k
        scope.launch { js("window.luntaSetTheme && luntaSetTheme('$k')") }
    }
    fun setFigureCards(on: Boolean) {
        figureCards = on
        model.settings.readerFigureCards = on
        scope.launch { js("window.luntaFigureCards && luntaFigureCards($on)") }
    }
    fun openFigure(i: Int, start: Int = 0, focus: String = "") {
        scope.launch {
            // as the page shows it now (with the highlights in its caption), else as it was listed
            val d = jsString("window.luntaFigures ? luntaFigures.data($i) : ''")()?.takeIf { it.isNotEmpty() }
            val o = d?.let { runCatching { figureOpen(JSONObject(it)) }.getOrNull() }
                ?: figures.takeIf { i in it.indices }?.let { FigureOpen(it, i, 0, "") }
            // (at a region marked on it: that image, the mark shown)
            figure = if (o != null && focus.isNotEmpty()) o.copy(start = start, focus = focus) else o
        }
    }

    fun setScale(v: Float) {
        scale = (Math.round(v.coerceIn(MIN_SCALE, MAX_SCALE) * 10f) / 10f)
        model.settings.readerScale = scale
        scope.launch { js("luntaSetTextScale($scale)") }
    }
    fun setPaged(on: Boolean) {
        paged = on
        model.settings.readerPaged = on
        scope.launch { js("luntaSetPaged($on, 30, 40, false)") }
    }

    // Find in paper (FindInPage.swift): the page script finds and marks; this is the bar. Searches as
    // you type (two characters or more, after a short pause); "3 of 17"; up and down step through.
    suspend fun runFind(q: String) {
        searched = q
        if (q.length < 2) { found = null; js("window.luntaFind && luntaFind('', false)"); return }
        val r = findResult(js("window.luntaFind ? luntaFind(${JSONObject.quote(q)}, false) : null"))
        if (q != findQuery.trim() || !findOn) return
        found = r
        if ((r?.index ?: -1) >= 0) findMoved = true
    }
    suspend fun findStep(forward: Boolean) {
        val q = findQuery.trim()
        if (q != searched) { runFind(q); return }
        if ((found?.count ?: 0) == 0) return
        findResult(js(if (forward) "window.luntaFindNext ? luntaFindNext() : null" else "window.luntaFindPrev ? luntaFindPrev() : null"))?.let {
            found = it
            if (it.index >= 0) findMoved = true
        }
    }
    fun openFind() {
        if (findOn) return
        findMoved = false; findBack = null; found = null; searched = ""
        findOn = true
        scope.launch { findOrigin = js("luntaReadingOffset()")?.toDoubleOrNull()?.toInt() }
    }
    /** Closes the bar; after going to a match, "Back to where you were" for a few seconds. */
    fun closeFind() {
        if (!findOn) return
        findOn = false
        found = null; searched = ""
        scope.launch { js("window.luntaFindClear && luntaFindClear()") }
        val o = findOrigin
        if (findMoved && o != null) {
            findBack = o
            scope.launch { delay(6000); if (findBack == o) findBack = null }
        }
    }

    // The citation card's "Add to Lunta": found in the library or added by the app (AppModel.addCited,
    // which goes on when the reader is closed); the card says which, for that reference (the card
    // open may be another's by now), while the reader is still here.
    fun cite(link: String) {
        model.addCited(link) { label ->
            scope.launch { js("window.luntaCiteDone && luntaCiteDone(${JSONObject.quote(label)}, ${JSONObject.quote(link)})") }
        }
    }

    val bridge = remember {
        LuntaBridge { name, body ->
            val v: Any? = runCatching { JSONTokener(body).nextValue() }.getOrNull()
            when (name) {
                "ann" -> scope.launch {
                    val s = v as? String ?: return@launch
                    if (s == "__ready__") pageReady()
                    else if (s.startsWith("__hl__")) autoHighlight(s.removePrefix("__hl__").removePrefix(":"))
                    else if (s.startsWith("__ex__:")) {
                        // an explained passage tapped (Explain.swift)
                        val ex = s.removePrefix("__ex__:")
                        withContext(Dispatchers.IO) { lib.annotations(id) }.firstOrNull { it.id == ex }?.let { editing = it }
                    }
                    else if (s.startsWith("__")) Unit   // the page's other messages (__ctx__, …) aren't highlights
                    else withContext(Dispatchers.IO) { lib.annotations(id) }.firstOrNull { it.id == s }?.let { editing = it }
                }
                "page" -> if (v == "hello") scope.launch { js("luntaSetPaged(${model.settings.readerPaged}, 30, 40, false)") }
                "fig" -> figureList(v)?.let { figures = it } ?: figureOpen(v)?.let { figure = it }
                "__selection" -> hasSelection = v == true
                "__chrome" -> chrome = !chrome
                "__link" -> (v as? String)?.takeIf(::isOutsideLink)?.let { runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(it)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } }
                "__cite" -> (v as? String)?.takeIf { it.lowercase().startsWith("lunta://cite?") }?.let { cite(it) }
                "narr" -> (v as? String)?.let { Narrator.playFromId(it) }     // a paragraph tapped while listening
                "summary" -> (v as? String)?.let { summary.action(it) }
            }
        }
    }

    fun close() { scope.launch { savePosition(); model.pop() } }
    BackHandler {
        if (showToc || showList || showRefs || showAppearance || showFigures) { showToc = false; showList = false; showRefs = false; showAppearance = false; showFigures = false }
        else if (findOn) closeFind()
        else close()
    }
    LaunchedEffect(findQuery, findOn) {
        if (!findOn) return@LaunchedEffect
        val q = findQuery.trim()
        if (q.length >= 2) delay(220)
        runFind(q)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { scope.launch { savePosition() } }
    LaunchedEffect(restored) { while (restored) { delay(6000); savePosition() } }

    val toc = remember(book) {
        val b = book ?: return@remember emptyList<TocItem>()
        b.toc.map { t ->
            val anchor = if (t.target.contains('#')) t.target.substringAfter('#') else "section-" + b.chapters.indexOfFirst { it.path == t.target }.coerceAtLeast(0)
            TocItem(t.title, t.level.toInt(), anchor)
        }
    }

    // the theme's page colour around the page (dark: true black, like the page itself)
    val theme = THEMES.firstOrNull { it.key == themeKey } ?: THEMES[0]
    val readerDark = theme.dark ?: isSystemInDarkTheme()
    val paperBg = theme.page ?: if (readerDark) Color.Black else Color(0xFFFFFDF8)
    Box(Modifier.fillMaxSize().background(paperBg)) {
        val b = book
        if (failure != null) {
            Column(Modifier.align(Alignment.Center).padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text("No reading view: $failure")
                Spacer(Modifier.height(12.dp))
                Button({ model.pop() }) { Text("Back") }
            }
        } else if (b != null) {
            val bg = paperBg
            val dir = remember(b) { File(b.dir) }
            val url = remember(b) {
                val rel = File(b.combined).relativeTo(dir).path.split(File.separatorChar).joinToString("/") { Uri.encode(it) }
                "https://$READER_HOST/epub/$rel?scale=${model.settings.readerScale}&paged=${if (model.settings.readerPaged) 1 else 0}&cards=${if (model.settings.readerFigureCards) 1 else 0}&theme=${model.settings.readerTheme}"
            }
            AndroidView(
                modifier = Modifier.fillMaxSize().systemBarsPadding(),
                factory = { c ->
                    LuntaWebView(c, dir, bridge).apply {
                        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                        setBackgroundColor(bg.toArgb())
                        web = this
                        loadUrl(url)
                    }
                },
                update = { it.setBackgroundColor(bg.toArgb()) },
                onRelease = { it.destroy(); if (web === it) web = null },
            )
        } else {
            CircularProgressIndicator(Modifier.align(Alignment.Center))
        }

        // the toolbar: Figures · Find · Highlighter · ⋯ (every ⋯ item works with one tap; how the
        // paper looks is in Viewer Options), as on the iPhone
        AnimatedVisibility(chrome && !findOn, Modifier.align(Alignment.TopCenter), enter = fadeIn(), exit = fadeOut()) {
            Surface(color = MaterialTheme.colorScheme.surface.copy(alpha = .96f), shadowElevation = 3.dp) {
                Row(Modifier.statusBarsPadding().height(56.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    IconButton({ close() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                    Text(paper.meta.title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (figures.isNotEmpty()) IconButton({ showFigures = true }) { Icon(Icons.Outlined.PhotoLibrary, "Figures (${figures.size})") }
                    if (book != null) IconButton({ openFind() }) { Icon(Icons.Filled.Search, "Find in paper") }
                    // highlight mode: tap to turn on or off (filled with the colour while on); hold for the colour
                    Box {
                        val c = HighlightColors.getValue(hlColor)
                        Box(
                            Modifier.size(48.dp).clip(CircleShape)
                                .combinedClickable(onLongClickLabel = "Highlight colour", onLongClick = { hlMenu = true }) { setHighlightMode(!hlMode) }
                                .semantics { contentDescription = if (hlMode) "Highlight mode on" else "Highlight mode off" },
                            contentAlignment = Alignment.Center,
                        ) {
                            Box(
                                Modifier.size(36.dp).clip(CircleShape).background(if (hlMode) c.copy(alpha = .6f) else Color.Transparent)
                                    .border(if (hlMode) 1.5.dp else 0.dp, if (hlMode) c else Color.Transparent, CircleShape),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(if (hlMode) Icons.Filled.Highlight else Icons.Outlined.Highlight, null, tint = if (hlMode) Color(0xFF1D1D1F) else LocalContentColor.current)
                            }
                        }
                        DropdownMenu(hlMenu, { hlMenu = false }) {
                            DropdownMenuItem({ Text("Highlight mode") }, { hlMenu = false; setHighlightMode(!hlMode) },
                                trailingIcon = { Switch(hlMode, null, Modifier.size(width = 44.dp, height = 24.dp)) })
                            HorizontalDivider()
                            for (k in COLORS) {
                                DropdownMenuItem({ Text(k.replaceFirstChar { it.uppercase() }) }, { hlMenu = false; setHighlightColor(k) },
                                    leadingIcon = { Box(Modifier.size(20.dp).clip(CircleShape).background(HighlightColors.getValue(k))) },
                                    trailingIcon = { if (k == hlColor) Icon(Icons.Filled.Check, null) })
                            }
                        }
                    }
                    Box {
                        IconButton({ overflow = true }) { Icon(Icons.Filled.MoreVert, "More") }
                        DropdownMenu(overflow, { overflow = false }) {
                            if (toc.isNotEmpty()) DropdownMenuItem({ Text("Contents") }, { overflow = false; showToc = true },
                                leadingIcon = { Icon(Icons.AutoMirrored.Filled.FormatListBulleted, null) })
                            DropdownMenuItem({ Text("References") }, {
                                overflow = false; showRefs = true
                                scope.launch {
                                    if (refsState.refs == null) refsState.refs = parseRefs(jsString("window.luntaReferences ? luntaReferences() : null")())
                                    refsState.refresh()
                                }
                            }, leadingIcon = { Icon(Icons.Outlined.FormatQuote, null) })
                            // the abbreviations the paper defines (Glossary.swift); tapping one in the text shows it too
                            DropdownMenuItem({ Text("Abbreviations") }, {
                                overflow = false; chrome = false
                                scope.launch { js("window.luntaShowGlossary && luntaShowGlossary()") }
                            }, leadingIcon = { Icon(Icons.Outlined.Abc, null) })
                            DropdownMenuItem({ Text("Ask") }, { overflow = false; showAsk = true },
                                leadingIcon = { Icon(Icons.Outlined.AutoAwesome, null) })
                            DropdownMenuItem({ Text("Go to page…") }, { overflow = false; chrome = false; scope.launch { js("window.luntaShowGoTo && luntaShowGoTo()") } },
                                leadingIcon = { Icon(Icons.Outlined.Pages, null) })
                            DropdownMenuItem({ Text("Viewer Options…") }, { overflow = false; showAppearance = true },
                                leadingIcon = { Icon(Icons.Filled.FormatSize, null) })
                            DropdownMenuItem({ Text("Listen") }, { overflow = false; listen.start() }, leadingIcon = { Icon(Icons.Outlined.Headphones, null) })
                            if (Narrator.voiceStatus?.installed == true && !paper.hasAudio && Narrator.rendering == null)
                                DropdownMenuItem({ Text("Make Natural Narration") }, { overflow = false; listen.makeNarration() },
                                    leadingIcon = { Icon(Icons.Outlined.RecordVoiceOver, null) })
                            DropdownMenuItem({ Text(if (annotations.isEmpty()) "Highlights & Notes" else "Highlights & Notes (${annotations.size})") },
                                { overflow = false; showList = true; scope.launch { refreshHighlights() } },
                                leadingIcon = { Icon(Icons.AutoMirrored.Outlined.Notes, null) })
                            DropdownMenuItem({ Text("Check Statistics") }, { overflow = false; checkingStatistics = true },
                                leadingIcon = { Icon(Icons.Outlined.Functions, null) })
                            // highlights and notes made in another app that are in the PDF (PdfMarks.kt)
                            if (paper.hasPdf) DropdownMenuItem({ Text("Import Highlights from PDF…") }, { overflow = false; importingMarks = true },
                                leadingIcon = { Icon(Icons.Outlined.BorderColor, null) })
                            HorizontalDivider()
                            if (paper.hasPdf || model.librarySync?.paperFiles(id)?.any { it.name == "paper.pdf" } == true) {
                                DropdownMenuItem({ Text("Open the PDF") }, {
                                    overflow = false
                                    scope.launch { savePosition(); model.ensureFiles(id, FileKind.PDF); model.pop(); model.push(Screen.Reader(id, true)) }
                                }, leadingIcon = { Icon(Icons.Outlined.PictureAsPdf, null) })
                            }
                            if (model.journalUrl(paper) != null) DropdownMenuItem({ Text("Open journal page") }, {
                                overflow = false
                                scope.launch { savePosition(); model.push(Screen.Journal(id)) }
                            }, leadingIcon = { Icon(Icons.Outlined.Language, null) })
                            DropdownMenuItem({ Text("Paper info") }, { overflow = false; close() }, leadingIcon = { Icon(Icons.Outlined.Info, null) })
                            DropdownMenuItem({ Text(if (paper.read) "Mark as unread" else "Mark as read") }, { overflow = false; model.toggleRead(paper) },
                                leadingIcon = { Icon(if (paper.read) Icons.Outlined.MarkEmailUnread else Icons.Outlined.DoneAll, null) })
                        }
                    }
                }
            }
        }

        // find in paper: the bar over the toolbar while it's open
        if (findOn) {
            Surface(Modifier.align(Alignment.TopCenter), color = MaterialTheme.colorScheme.surface, shadowElevation = 3.dp) {
                FindBar(
                    findQuery, { findQuery = it }, found, searched == findQuery.trim(),
                    onStep = { f -> scope.launch { findStep(f) } }, onDone = { closeFind() },
                )
            }
        }

        findBack?.let { o ->
            Surface(
                Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(24.dp),
                shape = CircleShape, tonalElevation = 6.dp, shadowElevation = 3.dp,
            ) {
                TextButton({ findBack = null; scope.launch { js("luntaScrollToOffset($o)") } }) {
                    Icon(Icons.AutoMirrored.Filled.Undo, null); Spacer(Modifier.width(6.dp)); Text("Back to where you were")
                }
            }
        }

        // Listen: the player while this paper is read aloud
        if (Narrator.items.isNotEmpty() && Narrator.paperId == id && Narrator.readerPaper == id) {
            Box(Modifier.align(Alignment.BottomCenter)) { NarrationBar({ Narrator.stop() }, { listen.voiceDialog = true }) }
        }
        NarrationRenderNote(Modifier.align(Alignment.BottomCenter), id)
        if (listen.voiceDialog) NaturalVoiceDialog { listen.voiceDialog = false }

        resumeNote?.let { n ->
            Surface(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(24.dp), shape = MaterialTheme.shapes.large, tonalElevation = 6.dp, shadowElevation = 3.dp) {
                Text("🔖  $n", Modifier.padding(horizontal = 16.dp, vertical = 10.dp), style = MaterialTheme.typography.bodySmall)
            }
        }

        SelectionBar(hasSelection && explaining == null, { color, edit -> scope.launch { addHighlight(color, edit) } },
            { scope.launch { copySelectionWithCitation() } },
            onExplain = if (keptFromAi()) null else ({ scope.launch { explainSelection() } }))

        // Explain: the model writing (the passage is marked ✦… in the page meanwhile)
        explaining?.let { who ->
            Surface(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(24.dp), shape = MaterialTheme.shapes.large, tonalElevation = 6.dp, shadowElevation = 3.dp) {
                Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(10.dp))
                    Text("Explaining with $who…", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
    if (explainSetup) ExplanationSettingsSheet { explainSetup = false }
    consentAsk?.let { ask -> ExplainConsentDialog(ask) { consentAsk = null } }

    // contents
    if (showToc) ModalBottomSheet({ showToc = false }) {
        LazyColumn(Modifier.padding(bottom = 24.dp)) {
            item { Text("Contents", Modifier.padding(horizontal = 24.dp, vertical = 8.dp), style = MaterialTheme.typography.titleLarge) }
            items(toc) { t ->
                Text(
                    t.title, Modifier.fillMaxWidth().clickable {
                        showToc = false; chrome = false
                        val safe = t.anchor.replace("\\", "").replace("'", "\\'")
                        scope.launch { js("var e=document.getElementById('$safe'); if(e){ if(window.luntaMarkJump) luntaMarkJump(); e.scrollIntoView({behavior:'smooth', block:'start'}); }") }
                    }.padding(start = 24.dp + 16.dp * (t.level - 1).coerceAtLeast(0), end = 24.dp, top = 10.dp, bottom = 10.dp),
                    style = if (t.level <= 1) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }

    if (showAsk) AskSheet(lib, id) { showAsk = false }

    // the reference list
    if (showRefs) ReferencesSheet(
        refsState, onDismiss = { showRefs = false },
        onShow = { r -> showRefs = false; chrome = false; scope.launch { js("window.luntaShowReference && luntaShowReference(${r.index})") } },
        onOpen = { pid -> showRefs = false; scope.launch { savePosition(); model.push(Screen.Reader(pid)) } },
        onSearch = { r ->
            val u = Uri.parse("https://scholar.google.com/scholar?q=" + Uri.encode(r.text.take(200)))
            runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, u).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        },
    )

    // highlights and notes
    if (showList) ModalBottomSheet({ showList = false }) {
        LazyColumn(Modifier.padding(bottom = 24.dp)) {
            item { Text("Highlights & Notes", Modifier.padding(horizontal = 24.dp, vertical = 8.dp), style = MaterialTheme.typography.titleLarge) }
            if (annotations.isEmpty()) item {
                Text("No highlights yet. Select text in the reading view, then pick a colour.", Modifier.padding(horizontal = 24.dp, vertical = 8.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // in the paper's order (a region marked on a figure: where its figure is)
            val sorted = annotations.sortedBy { if (it.isFigureMark()) figureRegion(it)?.start?.toInt() ?: 0 else it.position.toIntOrNull() ?: 0 }
            items(sorted, key = { it.id }) { a ->
                if (a.isFigureMark()) {
                    val p = placed[a.id]
                    Row(
                        Modifier.fillMaxWidth().clickable {
                            if (p == null) model.info = "This figure isn't in this version of the reading view. The mark is kept, with its note."
                            else { showList = false; chrome = false; openFigure(p.first, p.second, a.id) }
                        }.padding(horizontal = 24.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.Top,
                    ) {
                        val src = p?.let { figures.getOrNull(it.first)?.images?.getOrNull(it.second) }
                        MarkThumb(src?.let { imageFile(it) }, a.regionMark())
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text(figureMarkTitle(a), style = MaterialTheme.typography.bodyMedium)
                            if (a.note.isNotBlank()) Text("✎ ${a.note.trim()}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                            else if (a.suffix.isNotBlank()) Text(a.suffix, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (p == null) Text("Not in this reading view", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline)
                        }
                        IconButton({ editing = a }) { Icon(Icons.Outlined.Edit, "Edit") }
                    }
                    return@items
                }
                Row(
                    Modifier.fillMaxWidth().clickable {
                        if (a.location != "epub") model.info = "Open the PDF to see this highlight on the page."
                        else { showList = false; chrome = false; scope.launch { js("luntaShowAnnotation('${a.id.filter { it.isLetterOrDigit() || it == '-' }}')") } }
                    }.padding(horizontal = 24.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.Top,
                ) {
                    val ex = a.isExplanation()
                    Box(Modifier.padding(top = 2.dp).width(4.dp).height(40.dp).clip(CircleShape).background(if (ex) ExplanationColor else HighlightColors[a.color] ?: HighlightColors.getValue("yellow")))
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(a.quote.trim(), style = MaterialTheme.typography.bodyMedium, maxLines = 4, overflow = TextOverflow.Ellipsis)
                        if (ex) {
                            Text("✦ Explanation · ${a.explainedBy()}", style = MaterialTheme.typography.labelMedium, color = ExplanationColor)
                            Text(a.note.trim(), style = MaterialTheme.typography.bodySmall, maxLines = 4, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        else if (a.note.isNotBlank()) Text("✎ ${a.note.trim()}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                        if (a.location != "epub") Text("in the PDF", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline)
                    }
                    IconButton({ editing = a }) { Icon(Icons.Outlined.Edit, "Edit") }
                }
            }
            if (annotations.isNotEmpty()) item { Column {
                TextButton({ showList = false; exportingComments = true }, Modifier.padding(horizontal = 16.dp)) { Text("Export Comments…") }
                TextButton({
                    val md = "## ${paper.meta.title}\n\n" + sorted.joinToString("") {
                        val head = if (it.isFigureMark()) "**${figureMarkTitle(it)}**" + (if (it.suffix.isNotBlank()) " — ${it.suffix}" else "") else it.quote.trim()
                        // an explanation marked as a model's, as Export Comments marks it (core/src/comments.rs)
                        if (it.isExplanation()) "> $head\n\nExplanation written by ${it.color.trim().ifBlank { null }?.let { m -> "$m, a language model" } ?: "a language model"}:\n\n${it.note.trim()}\n\n"
                        else "> $head\n${if (it.note.isNotBlank()) "\n${it.note.trim()}\n" else ""}\n"
                    }
                    copyText(ctx, "highlights as Markdown", md)
                }, Modifier.padding(horizontal = 16.dp)) { Text("Copy all as Markdown") }
            } }
        }
    }

    if (exportingComments) ExportCommentsSheet(model, paper.id) { exportingComments = false }
    if (importingMarks) ImportPdfMarksSheet(model, paper.id, onDone = {
        importingMarks = false
        scope.launch { refreshHighlights() }
    }) { importingMarks = false }
    if (checkingStatistics) CheckStatisticsSheet(model, paper.id, onShow = { text ->
        checkingStatistics = false
        openFind()
        findQuery = text
    }) { checkingStatistics = false }

    // Viewer Options (ReaderAppearanceSheet on the iPhone): how the paper looks, in one sheet, live
    if (showAppearance) ModalBottomSheet({ showAppearance = false }) {
        Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 32.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Viewer Options", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                TextButton({ showAppearance = false }) { Text("Done") }
            }
            Spacer(Modifier.height(8.dp))
            Text("Text Size", style = MaterialTheme.typography.titleSmall)
            Spacer(Modifier.height(6.dp))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                FilledTonalButton({ setScale(scale - 0.1f) }, Modifier.weight(1f), enabled = scale > MIN_SCALE + 0.01f) {
                    Icon(Icons.Filled.TextDecrease, "Smaller text")
                }
                Text("${Math.round(scale * 100)}%", Modifier.widthIn(min = 52.dp), style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                FilledTonalButton({ setScale(scale + 0.1f) }, Modifier.weight(1f), enabled = scale < MAX_SCALE - 0.01f) {
                    Icon(Icons.Filled.TextIncrease, "Larger text")
                }
            }
            Spacer(Modifier.height(18.dp))
            Text("Theme", style = MaterialTheme.typography.titleSmall)
            Spacer(Modifier.height(6.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                for (t in THEMES) {
                    val on = t.key == themeKey
                    Column(
                        Modifier.clip(MaterialTheme.shapes.small).clickable { setTheme(t.key) }.padding(4.dp)
                            .semantics { contentDescription = "Theme: ${t.name}" + if (on) ", selected" else "" },
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Box(
                            Modifier.size(width = 48.dp, height = 34.dp).clip(MaterialTheme.shapes.small)
                                .background(t.page ?: Color.Gray)
                                .then(if (t.page == null) Modifier.background(androidx.compose.ui.graphics.Brush.linearGradient(
                                    0f to Color.White, .5f to Color.White, .5f to Color(0xFF1C1C1F), 1f to Color(0xFF1C1C1F))) else Modifier)
                                .border(if (on) 3.dp else 1.dp, if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant, MaterialTheme.shapes.small),
                            contentAlignment = Alignment.Center,
                        ) { Text("Aa", color = if (t.page == null) Color.Gray else t.text, style = MaterialTheme.typography.titleSmall.copy(fontFamily = androidx.compose.ui.text.font.FontFamily.Serif)) }
                        Text(t.name, style = MaterialTheme.typography.labelSmall, color = if (on) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            Spacer(Modifier.height(18.dp))
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                SegmentedButton(!paged, { setPaged(false) }, SegmentedButtonDefaults.itemShape(0, 2)) { Text("Scroll") }
                SegmentedButton(paged, { setPaged(true) }, SegmentedButtonDefaults.itemShape(1, 2)) { Text("Turn Pages") }
            }
            Spacer(Modifier.height(10.dp))
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                SegmentedButton(figureCards, { setFigureCards(true) }, SegmentedButtonDefaults.itemShape(0, 2)) { Text("Figures as Cards") }
                SegmentedButton(!figureCards, { setFigureCards(false) }, SegmentedButtonDefaults.itemShape(1, 2)) { Text("Figures in Full") }
            }
        }
    }

    val bookDir = book?.let { File(it.dir) }
    if (showFigures && bookDir != null) FigureGrid(figures, bookDir, onOpen = { openFigure(it) }) { showFigures = false }
    // the figure's caption: highlights made there are the reading view's own (Figures.kt CaptionText)
    val captionHl = CaptionHighlights(
        mode = { if (hlMode) hlColor else null },
        highlight = { fig, from, to, color, note ->
            scope.launch {
                val sel = jsString("window.luntaFigures && luntaFigures.select ? luntaFigures.select($fig, $from, $to) : ''")()?.takeIf { it.isNotEmpty() }
                if (sel == null) { model.info = "Those words weren't found in the reading view."; refreshHighlights(); return@launch }
                val saved = runCatching { saveSelection(JSONObject(sel), color) }.getOrElse { model.info = it.message ?: "Couldn't highlight"; refreshHighlights(); return@launch }
                model.reload()
                refreshHighlights()
                if (note) editing = saved
            }
        },
        edit = { aid -> scope.launch { withContext(Dispatchers.IO) { lib.annotations(id) }.firstOrNull { it.id == aid }?.let { editing = it } } },
        marks = { fig ->
            jsString("window.luntaFigures && luntaFigures.marks ? luntaFigures.marks($fig) : '[]'")()?.let { runCatching { figMarks(org.json.JSONArray(it)) }.getOrNull() }
        },
        drawn = marksDrawn,
        regions = { fig ->
            val list = withContext(Dispatchers.IO) { lib.annotations(id) }
            val p = placeMarks(list)
            placed = p
            list.mapNotNull { a -> p[a.id]?.takeIf { it.first == fig }?.let { a.regionMark(it.second) } }
        },
        // a region drawn on the image: saved as a mark (its editor opens for a colour and a note, except in highlight mode)
        addRegion = { fig, image, r ->
            scope.launch {
                val f = figures.getOrNull(fig) ?: return@launch
                val src = f.images.getOrNull(image) ?: return@launch
                val file = imageFile(src)
                val hash = file?.let { withContext(Dispatchers.IO) { imageHash(it.path) } } ?: ""
                val region = FigureRegion(
                    f.label, fig.toUInt(), file?.name ?: Uri.decode(src.substringBefore('?').substringAfterLast('/')), hash, image.toUInt(),
                    r.left.toDouble(), r.top.toDouble(), r.width.toDouble(), r.height.toDouble(), "rect", f.at.coerceAtLeast(0).toULong(),
                )
                val color = if (hlMode) hlColor else "yellow"
                val saved = runCatching { withContext(Dispatchers.IO) { lib.saveAnnotation(newFigureMark(id, region, color, "", shownCaption(f))) } }
                    .getOrElse { model.info = it.message ?: "Couldn't mark the region"; return@launch }
                model.reload()
                refreshHighlights()
                if (!hlMode) editing = saved
            }
        },
    )
    figure?.let { f -> if (bookDir != null) FigureViewer(f, bookDir, readerDark, captionHl) { figure = null } }

    // (after the figure viewer: a highlight's editor opened from its caption shows over it)
    editing?.takeIf { it.isFigureMark() }?.let { a ->
        val p = placed[a.id]
        val file = p?.let { figures.getOrNull(it.first)?.images?.getOrNull(it.second) }?.let { imageFile(it) }
            ?: lib.figureMarkImage(a.paperId, a.id)?.let { File(it) }
        MarkDialog(a, file, { editing = null }, onDelete = {
            scope.launch {
                withContext(Dispatchers.IO) { lib.deleteAnnotation(a.paperId, a.id) }; editing = null; model.reload(); refreshHighlights()
                model.undoAnnotations("Mark deleted", listOf(a))
            }
        }, onSave = { color, note, ellipse ->
            scope.launch {
                val saved = withContext(Dispatchers.IO) {
                    val r = figureRegion(a)
                    val b = a.copy(color = color, note = note.trim())
                    lib.saveAnnotation(if (r != null) setFigureRegion(b, r.copy(shape = if (ellipse) "ellipse" else "rect")) else b)
                }
                editing = null; model.reload(); refreshHighlights()
                if (saved.color != a.color || saved.note != a.note || saved.location != a.location) model.undoAnnotations("Mark changed", listOf(a))
            }
        })
    }
    // an explanation: read-only (its colour is the model that wrote it; the highlight editor would overwrite it)
    editing?.takeIf { it.isExplanation() }?.let { a ->
        ExplanationDialog(a, { editing = null }, onRemove = {
            scope.launch {
                withContext(Dispatchers.IO) { lib.deleteAnnotation(a.paperId, a.id) }; editing = null; model.reload(); refreshHighlights()
                model.undoAnnotations("Explanation removed", listOf(a))
            }
        })
    }
    editing?.takeIf { !it.isFigureMark() && !it.isExplanation() }?.let { a ->
        HighlightEditor(model, a, scope, { editing = null }) { refreshHighlights() }
    }

}

/** The find bar: the search field, "3 of 17" or "No matches", previous / next, Done. */
@Composable
private fun FindBar(query: String, onQuery: (String) -> Unit, result: FindResult?, current: Boolean, onStep: (Boolean) -> Unit, onDone: () -> Unit) {
    val focus = remember { androidx.compose.ui.focus.FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val q = query.trim()
    val label = when {
        q.length < 2 || !current || result == null -> ""
        result.count == 0 -> "No matches"
        else -> "${result.index + 1} of ${result.count}${if (result.capped) "+" else ""}"
    }
    val canStep = q.length >= 2 && (result?.count ?: 0) > 0
    Row(Modifier.statusBarsPadding().height(56.dp).fillMaxWidth().padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.Filled.Search, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.width(8.dp))
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            if (query.isEmpty()) Text("Find in paper", style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            androidx.compose.foundation.text.BasicTextField(
                query, onQuery,
                Modifier.fillMaxWidth().focusRequester(focus).onPreviewKeyEvent { e ->
                    // a keyboard's Enter: next match, Shift+Enter: previous
                    if (e.type == KeyEventType.KeyDown && (e.key == Key.Enter || e.key == Key.NumPadEnter)) { onStep(!e.isShiftPressed); true }
                    else if (e.type == KeyEventType.KeyDown && e.key == Key.Escape) { onDone(); true }
                    else false
                },
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                cursorBrush = androidx.compose.ui.graphics.SolidColor(MaterialTheme.colorScheme.primary),
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Search),
                keyboardActions = androidx.compose.foundation.text.KeyboardActions(onSearch = { onStep(true) }),
            )
        }
        if (label.isNotEmpty()) Text(
            label, Modifier.padding(horizontal = 6.dp), style = MaterialTheme.typography.labelMedium,
            color = if (result?.count == 0) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
        )
        IconButton({ onStep(false) }, enabled = canStep) { Icon(Icons.Filled.KeyboardArrowUp, "Previous match") }
        IconButton({ onStep(true) }, enabled = canStep) { Icon(Icons.Filled.KeyboardArrowDown, "Next match") }
        TextButton(onDone) { Text("Done") }
    }
}

internal suspend fun saveReaderSelection(lib: Library, id: String, location: String, o: JSONObject, color: String): Annotation {
    val a = Annotation(
        "", id, AnnotationKind.HIGHLIGHT, color, location, o.optInt("start").toString(),
        o.optString("quote"), o.optString("prefix"), o.optString("suffix"), "", 0, 0, spans = "",
    )
    return withContext(Dispatchers.IO) { lib.saveAnnotation(a) }
}

@Composable
internal fun BoxScope.SelectionBar(hasSelection: Boolean, onHighlight: (String, Boolean) -> Unit, onCopyCited: () -> Unit, onExplain: (() -> Unit)? = null) {
    AnimatedVisibility(hasSelection, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(16.dp), enter = fadeIn(), exit = fadeOut()) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            // Explain, above the bar (the bar is as wide as a phone already): the reading view only, and
            // not for a paper kept away from AI (Explain.swift)
            if (onExplain != null) {
                Surface(Modifier.padding(bottom = 8.dp), shape = CircleShape, tonalElevation = 8.dp, shadowElevation = 6.dp) {
                    TextButton(onExplain, Modifier.padding(horizontal = 6.dp)) { Icon(Icons.Outlined.AutoAwesome, null); Spacer(Modifier.width(6.dp)); Text("Explain") }
                }
            }
            Surface(shape = CircleShape, tonalElevation = 8.dp, shadowElevation = 6.dp) {
                Row(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    for (c in COLORS) {
                        Box(Modifier.size(34.dp).clip(CircleShape).background(HighlightColors.getValue(c)).clickable { onHighlight(c, false) }.semantics { contentDescription = "Highlight $c" })
                    }
                    TextButton({ onHighlight("yellow", true) }) { Icon(Icons.Outlined.EditNote, null); Spacer(Modifier.width(4.dp)); Text("Note") }
                    IconButton({ onCopyCited() }) { Icon(Icons.Filled.FormatQuote, "Copy with citation") }
                }
            }
        }
    }
}

@Composable
internal fun HighlightEditor(model: AppModel, a: Annotation, scope: CoroutineScope, onDismiss: () -> Unit, refreshHighlights: suspend () -> Unit) {
    val ctx = LocalContext.current
    val lib = model.library ?: return
    AnnotationDialog(a, ctx, onDismiss, onDelete = {
        scope.launch {
            withContext(Dispatchers.IO) { lib.deleteAnnotation(a.paperId, a.id) }; onDismiss(); model.reload(); refreshHighlights()
            model.undoAnnotations(if (a.note.isBlank()) "Highlight deleted" else "Note deleted", listOf(a))
        }
    }, onSave = { color, note ->
        scope.launch {
            withContext(Dispatchers.IO) {
                lib.saveAnnotation(a.copy(color = color, note = note.trim(), kind = when {
                    a.kind == AnnotationKind.UNDERLINE -> a.kind
                    note.isBlank() -> AnnotationKind.HIGHLIGHT
                    else -> AnnotationKind.NOTE
                }))
            }
            onDismiss(); model.reload(); refreshHighlights()
            // a colour or note changed: Undo puts the highlight back as it was
            if (color != a.color || note.trim() != a.note) model.undoAnnotations(if (note.trim() != a.note) "Note changed" else "Color changed", listOf(a))
        }
    }, onCopyCited = {
        // the link opens the paper at this highlight on the Mac
        scope.launch { withContext(Dispatchers.IO) { lib.quoteWithCitation(a.paperId, a.quote, a.id) }?.let { copyText(ctx, "quote with its citation", it) } }
    })
}

@Composable
private fun AnnotationDialog(a: Annotation, ctx: android.content.Context, onDismiss: () -> Unit, onDelete: () -> Unit, onSave: (String, String) -> Unit, onCopyCited: () -> Unit = {}) {
    var color by remember { mutableStateOf(a.color.ifBlank { "yellow" }) }
    var note by remember { mutableStateOf(a.note.trim()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (a.note.isNotBlank()) "Note" else "Highlight") },
        text = {
            Column {
                Text("“${a.quote.trim()}”", style = MaterialTheme.typography.bodySmall, maxLines = 6, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    for (c in COLORS) {
                        Box(
                            Modifier.size(36.dp).clip(CircleShape).background(HighlightColors.getValue(c))
                                .border(if (c == color) 3.dp else 0.dp, MaterialTheme.colorScheme.onSurface, CircleShape).clickable { color = c },
                        )
                    }
                }
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(note, { note = it }, Modifier.fillMaxWidth(), label = { Text("Note") }, minLines = 3)
                Row {
                    TextButton({ copyText(ctx, "quote", a.quote.trim()) }) { Text("Copy quote") }
                    TextButton({ onCopyCited() }) { Text("With citation") }
                    TextButton(onDelete, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) { Text("Delete") }
                }
            }
        },
        confirmButton = { TextButton({ onSave(color, note) }) { Text("Save") } },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}

/** A language model's explanation of a passage (Explain on the Mac and iPhone, Explain.swift): its text is the
 *  note and its colour the model that wrote it. One that quotes nothing is the paper's own summary. */
fun Annotation.isExplanation() = kind == AnnotationKind.EXPLANATION && quote.isNotBlank()

/** Who wrote an explanation ("a language model" if it doesn't say). */
fun Annotation.explainedBy() = color.trim().ifBlank { "a language model" }

/** The reading view's purple for explanations (Highlights.swift's m-ex). */
val ExplanationColor = Color(0xFF7360D8)

/** An explanation, read-only (ExplanationSheet in Explain.swift): the passage, the text, who wrote it, Remove. */
@Composable
private fun ExplanationDialog(a: Annotation, onDismiss: () -> Unit, onRemove: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Explanation") },
        text = {
            Column(Modifier.verticalScroll(androidx.compose.foundation.rememberScrollState())) {
                Text("“${a.quote.trim()}”", style = MaterialTheme.typography.bodySmall, maxLines = 6, overflow = TextOverflow.Ellipsis,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                for (p in a.note.split(Regex("\\n\\s*\\n")).map { it.trim() }.filter { it.isNotEmpty() }) {
                    Spacer(Modifier.height(10.dp))
                    Text(boldMarkdown(p), style = MaterialTheme.typography.bodyMedium)
                }
                Spacer(Modifier.height(12.dp))
                Text("✦ Written by ${a.explainedBy()}: check it against the paper.", style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onDismiss) { Text("Done") } },
        dismissButton = { TextButton(onRemove, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) { Text("Remove") } },
    )
}

/** A paragraph with the model's **bold** kept as bold. */
private fun boldMarkdown(p: String) = androidx.compose.ui.text.buildAnnotatedString {
    for (part in splitBold(p)) {
        if (part.startsWith("**") && part.endsWith("**") && part.length > 4) {
            pushStyle(androidx.compose.ui.text.SpanStyle(fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold))
            append(part.substring(2, part.length - 2)); pop()
        } else append(part)
    }
}

/** `p` cut into plain runs and **bold** runs, in order. */
private fun splitBold(p: String): List<String> {
    val out = mutableListOf<String>()
    var at = 0
    for (m in Regex("\\*\\*[^*]+\\*\\*").findAll(p)) {
        if (m.range.first > at) out += p.substring(at, m.range.first)
        out += m.value
        at = m.range.last + 1
    }
    if (at < p.length) out += p.substring(at)
    return out
}

/** A region marked on a figure (core figmark.rs: location "figure"). */
fun Annotation.isFigureMark() = kind == AnnotationKind.FIGURE_MARK || location == "figure"

/** The mark as the viewer draws it, on image [image] of its figure. */
fun Annotation.regionMark(image: Int = 0): RegionMark? = figureRegion(this)?.let { r ->
    RegionMark(id, r.x.toFloat(), r.y.toFloat(), r.w.toFloat(), r.h.toFloat(), r.shape == "ellipse", color, note, image)
}

/** "Figure 3 · region": a mark's line in lists. */
fun figureMarkTitle(a: Annotation) = "${figureRegion(a)?.figure?.ifBlank { null } ?: "Figure"} · region"

/** A mark's editor: its region cropped from the image, colour, shape, note, Delete. */
@Composable
private fun MarkDialog(a: Annotation, file: File?, onDismiss: () -> Unit, onDelete: () -> Unit, onSave: (String, String, Boolean) -> Unit) {
    var color by remember { mutableStateOf(a.color.ifBlank { "yellow" }) }
    var note by remember { mutableStateOf(a.note.trim()) }
    var ellipse by remember { mutableStateOf(figureRegion(a)?.shape == "ellipse") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(figureMarkTitle(a)) },
        text = {
            Column {
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { MarkThumb(file, a.regionMark()?.copy(color = color), 140.dp) }
                if (a.suffix.isNotBlank()) {
                    Spacer(Modifier.height(8.dp))
                    Text(a.suffix, style = MaterialTheme.typography.bodySmall, maxLines = 3, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    for (c in COLORS) {
                        Box(
                            Modifier.size(36.dp).clip(CircleShape).background(HighlightColors.getValue(c))
                                .border(if (c == color) 3.dp else 0.dp, MaterialTheme.colorScheme.onSurface, CircleShape).clickable { color = c },
                        )
                    }
                }
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(!ellipse, { ellipse = false }, { Text("Rectangle") })
                    FilterChip(ellipse, { ellipse = true }, { Text("Ellipse") })
                }
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(note, { note = it }, Modifier.fillMaxWidth(), label = { Text("Note") }, placeholder = { Text("What is here (panel c, a cluster…)") }, minLines = 3)
                TextButton(onDelete, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) { Text("Delete mark") }
            }
        },
        confirmButton = { TextButton({ onSave(color, note, ellipse) }) { Text("Save") } },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}

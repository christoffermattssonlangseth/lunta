package app.lunta.ui

import android.graphics.Bitmap
import android.graphics.Color as AColor
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.lunta.AppModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.lunta_core.FileKind
import uniffi.lunta_core.Paper
import java.io.File

/** The original PDF with selectable text and highlights. Keep the bitmap reader for devices
 *  where WebView or PDF.js can't open the paper. Both readers use the same saved position. */
@Composable
fun PdfReader(model: AppModel, paper: Paper) {
    key(paper.id) { PdfContent(model, paper) }
}

@Composable
private fun PdfContent(model: AppModel, paper: Paper) {
    val path = remember(paper.id) { model.library?.filePath(paper.id, FileKind.PDF) }
    var zoom by remember { mutableFloatStateOf(1f) }
    var overflow by remember { mutableStateOf(false) }
    // the page read, kept with the reading position (data/Positions.kt) and offered on the other
    // devices: the page at the top of the screen
    val list = rememberLazyListState()
    var bitmap by remember { mutableStateOf(false) }
    var web by remember { mutableStateOf<PdfWebView?>(null) }
    var position by remember { mutableStateOf(PdfPosition(0, 0.0)) }
    var resumeBitmap by remember { mutableStateOf<PdfPosition?>(null) }
    var pages by remember { mutableIntStateOf(0) }
    // pages are saved once the page to open at is settled: the first page would otherwise become
    // the newest, on every device
    var settled by remember { mutableStateOf(false) }
    // "Continue on page 12 (from your Mac, 2 hours ago)": the page, how far down it, from where
    var offer by remember { mutableStateOf<Triple<Int, Double, String>?>(null) }
    var note by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    fun currentPage() = if (bitmap) list.firstVisibleItemIndex else position.page
    // how far down the page at the top the screen's top is (0 its top, 1 its bottom)
    fun pageY(): Double? {
        if (!bitmap) return position.y
        val first = list.layoutInfo.visibleItemsInfo.firstOrNull { it.index == list.firstVisibleItemIndex } ?: return null
        return if (first.size > 0) (list.firstVisibleItemScrollOffset.toDouble() / first.size).coerceIn(0.0, 1.0) else null
    }
    // to a page, `y` of the way down it, once it is laid out
    suspend fun goTo(page: Int, y: Double) {
        if (!bitmap) {
            position = PdfPosition(page, y)
            web?.goTo(page, y)
            return
        }
        list.scrollToItem(page)
        if (y <= 0.02) return
        delay(250)     // (the page drawn: its own height)
        val size = list.layoutInfo.visibleItemsInfo.firstOrNull { it.index == page }?.size ?: return
        list.scrollToItem(page, (y * size).toInt())
    }
    LaunchedEffect(bitmap, pages) {
        if (pages == 0 || settled) return@LaunchedEffect
        resumeBitmap?.let {
            goTo(it.page.coerceIn(0, pages - 1), it.y)
            resumeBitmap = null
            settled = true
            return@LaunchedEffect
        }
        val spot = withContext(Dispatchers.IO) { model.positions?.latestPage(paper.id) }
        settled = true
        if (spot == null || spot.page <= 0 || spot.page >= pages || currentPage() == spot.page) return@LaunchedEffect
        val from = spot.from
        if (from != null) {
            // "Continue on page 12 (from your Mac, 2 hours ago)"
            offer = Triple(spot.page, spot.y, "$from, ${spot.ago}")
            delay(12_000)
            if (offer?.first == spot.page) offer = null
        } else if (currentPage() == 0) {
            goTo(spot.page, spot.y)
            note = "Continuing on page ${spot.page + 1}"
            delay(3000)
            note = null
        }
    }
    LaunchedEffect(bitmap) {
        snapshotFlow { currentPage() }.collectLatest { p ->
            if (offer?.first == p) offer = null
            if (!settled) return@collectLatest
            delay(2000)
            val y = pageY()
            withContext(Dispatchers.IO) { model.positions?.savePage(paper.id, p, y) }
        }
    }
    // leaving the app or the PDF: the page now (on the app's scope, which outlives this screen)
    fun savePage() {
        if (!settled) return
        val p = currentPage()
        val y = pageY()
        model.scope.launch { withContext(Dispatchers.IO) { model.positions?.savePage(paper.id, p, y) } }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { savePage() }
    DisposableEffect(paper.id) { onDispose { savePage() } }
    BackHandler { model.pop() }
    Scaffold(
        topBar = {
            Surface(color = MaterialTheme.colorScheme.surface, shadowElevation = 3.dp) {
                Row(Modifier.statusBarsPadding().height(56.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    IconButton({ model.pop() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                    Text(paper.meta.title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    IconButton({ zoom = (zoom / 1.25f).coerceAtLeast(1f) }) { Icon(Icons.Filled.ZoomOut, "Zoom out") }
                    IconButton({ zoom = (zoom * 1.25f).coerceAtMost(4f) }) { Icon(Icons.Filled.ZoomIn, "Zoom in") }
                    if (paper.hasEpub) {
                        Box {
                            IconButton({ overflow = true }) { Icon(Icons.Filled.MoreVert, "More") }
                            DropdownMenu(overflow, { overflow = false }) {
                                DropdownMenuItem({ Text("Open the reading view") }, {
                                    overflow = false; model.pop(); model.push(app.lunta.Screen.Reader(paper.id, false))
                                })
                            }
                        }
                    }
                }
            }
        },
    ) { pad ->
        if (path == null) {
            Box(Modifier.padding(pad).fillMaxSize(), contentAlignment = Alignment.Center) { Text("The PDF isn't on this device yet.") }
        } else {
            Box(Modifier.padding(pad).fillMaxSize()) {
                if (bitmap) {
                    PdfPages(File(path), zoom, list, { pages = it }, Modifier.fillMaxSize())
                } else {
                    PdfWebPages(model, paper, File(path), zoom,
                        onReady = { view, count -> web = view; pages = count },
                        onPosition = { if (it.page < pages) position = it },
                        onFailure = {
                            if (!bitmap) {
                                if (settled) resumeBitmap = position
                                settled = false
                                pages = 0
                                web = null
                                offer = null
                                note = null
                                bitmap = true
                            }
                        })
                }
                offer?.let { (page, y, from) ->
                    Surface(Modifier.align(Alignment.TopCenter).padding(16.dp), shape = MaterialTheme.shapes.large, tonalElevation = 6.dp, shadowElevation = 3.dp) {
                        Row(Modifier.padding(start = 4.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                            TextButton({ offer = null; scope.launch { goTo(page, y) } }) { Text("Continue on page ${page + 1} (from $from)") }
                            IconButton({ offer = null }) { Icon(Icons.Filled.Close, "Stay here") }
                        }
                    }
                }
                note?.let { n ->
                    Surface(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(24.dp), shape = MaterialTheme.shapes.large, tonalElevation = 6.dp, shadowElevation = 3.dp) {
                        Text("🔖  $n", Modifier.padding(horizontal = 16.dp, vertical = 10.dp), style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

@Composable
private fun PdfPages(file: File, zoom: Float, list: LazyListState, onPages: (Int) -> Unit, modifier: Modifier) {
    val renderer by produceState<Result<PdfRenderer>?>(null, file) {
        value = withContext(Dispatchers.IO) {
            runCatching {
                val fd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
                try { PdfRenderer(fd) } catch (e: Exception) { fd.close(); throw e }
            }
        }
    }
    val r = renderer?.getOrNull()
    DisposableEffect(r) { onDispose { runCatching { r?.close() } } }
    if (r == null) {
        Box(modifier, contentAlignment = Alignment.Center) {
            if (renderer == null) CircularProgressIndicator() else Text("Couldn't open this PDF.")
        }
        return
    }
    val lock = remember(r) { Mutex() }
    val pageCount = remember(r) { r.pageCount }
    LaunchedEffect(r) { onPages(pageCount) }
    val density = LocalDensity.current
    val screenW = LocalConfiguration.current.screenWidthDp.dp
    val pageW = screenW * zoom
    val px = with(density) { pageW.roundToPx() }
    Box(modifier.background(MaterialTheme.colorScheme.surfaceVariant).horizontalScroll(rememberScrollState())) {
        LazyColumn(Modifier.width(pageW), state = list, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            items(pageCount) { i ->
                val bmp by produceState<Bitmap?>(null, i, px) {
                    value = withContext(Dispatchers.Default) {
                        lock.withLock {
                            runCatching {
                                r.openPage(i).use { page ->
                                    val h = (px.toFloat() * page.height / page.width).toInt().coerceAtLeast(1)
                                    Bitmap.createBitmap(px, h, Bitmap.Config.ARGB_8888).also {
                                        it.eraseColor(AColor.WHITE)
                                        page.render(it, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                                    }
                                }
                            }.getOrNull()
                        }
                    }
                }
                val b = bmp
                if (b != null) Image(b.asImageBitmap(), "Page ${i + 1}", Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth)
                else Box(Modifier.fillMaxWidth().height(pageW * 1.3f).background(androidx.compose.ui.graphics.Color.White))
            }
        }
    }
}

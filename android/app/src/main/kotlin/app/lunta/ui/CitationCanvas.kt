package app.lunta.ui

import android.graphics.Paint
import android.text.TextPaint
import android.text.TextUtils
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Remove
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.lunta.ui.CitationMapLayout.Relation
import uniffi.lunta_core.MapNode
import kotlin.math.*

/** Positions and radii are in layout units. Gestures and the canvas use screen pixels. */
private class Viewport(
    points: List<MapPoint>, nodes: List<MapLayoutNode>,
    val width: Float, val height: Float, val dp: Float, val timeline: Boolean, covered: Float,
) {
    private val centers = points.map { Offset(it.x.toFloat(), it.y.toFloat()) }
    private val radii = nodes.map { it.radius.toFloat() }
    private val left = centers.indices.minOf { centers[it].x - radii[it] }
    private val right = centers.indices.maxOf { centers[it].x + radii[it] }
    private val top = centers.indices.minOf { centers[it].y - radii[it] }
    private val bottom = centers.indices.maxOf { centers[it].y + radii[it] }
    private val controls = min(44 * dp, height * 0.2f)
    private var fitScale = dp
    private var scale by mutableFloatStateOf(dp)
    private var origin by mutableStateOf(Offset.Zero)

    init { fit(covered) }

    fun fit(covered: Float) {
        val w = if (timeline) max(dp, width - 60 * dp) else width
        val h = if (timeline) max(dp, height - covered - controls - 32 * dp) else height - controls
        fitScale = minOf(1.5f * dp, w / (right - left + 80), h / (bottom - top + 64))
        scale = fitScale
        val available = if (timeline) height - covered else height
        origin = Offset(width, available + controls) / 2f - Offset(left + right, top + bottom) * (scale / 2)
    }

    fun tickX(x: Double) = origin.x + x.toFloat() * scale

    fun transform(zoom: Float, at: Offset = Offset(width / 2, height / 2), pan: Offset = Offset.Zero) {
        val next = (scale * zoom).coerceIn(min(fitScale, 0.15f * dp), 5f * dp)
        origin = at + pan + (origin - at) * (next / scale)
        scale = next
    }

    fun center(i: Int) = origin + centers[i] * scale

    /** Zoomed in far enough that every paper's label is tried, not only the key ones. */
    val zoomedIn get() = scale >= (if (timeline) 1.1f else 0.9f) * dp
    fun radius(i: Int): Float {
        val minimum = if (timeline) min(3 * dp, 32 * scale) else 3 * dp
        return max(minimum, radii[i] * scale)
    }

    /** Use the nearest circle when the touch targets of small papers overlap. */
    fun pick(tap: Offset): Int? {
        var best: Int? = null
        var distance = Float.POSITIVE_INFINITY
        for (i in centers.indices) {
            val d = (tap - center(i)).getDistance()
            if (d < distance && d <= max(24 * dp, radius(i) + 5 * dp)) {
                best = i
                distance = d
            }
        }
        return best
    }

    fun reveal(i: Int, covered: Float) {
        val p = center(i)
        val available = height - covered
        val margin = radius(i) + 12 * dp
        if (p.x < margin || p.x > width - margin || p.y < controls + margin || p.y > available - margin) {
            origin += Offset(width / 2, (available + controls) / 2) - p
        }
    }
}

@Composable
internal fun CitationCanvas(
    graph: CitationMapLayout, drawing: CitationMapLayout.Drawing, papers: List<MapNode>,
    selectedKey: String?, exploring: String?, cardHeight: Dp, onSelect: (String?) -> Unit,
) {
    val displayDensity = LocalDensity.current
    val colors = MaterialTheme.colorScheme
    val labels = remember(papers) { papers.map { it.shortLabel() } }
    val paint = remember(colors, displayDensity) {
        TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = with(displayDensity) { 11.sp.toPx() }
            color = colors.onSurface.toArgb()
            textAlign = Paint.Align.CENTER
        }
    }
    val captions = remember(labels, paint) {
        labels.map { TextUtils.ellipsize(it, paint, 132 * displayDensity.density, TextUtils.TruncateAt.END).toString() }
    }
    val descriptions = remember(papers, graph) { papers.indices.map { description(it, papers, labels, graph) } }
    val select by rememberUpdatedState(onSelect)
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        val w = constraints.maxWidth
        val h = constraints.maxHeight
        if (w == 0 || h == 0) return@BoxWithConstraints
        val timeline = drawing.ticks.isNotEmpty()
        val axis = if (timeline) with(displayDensity) { 28.dp.toPx() } else 0f
        val covered = with(displayDensity) { cardHeight.toPx() }
        val view = remember(graph, drawing, w, h, displayDensity) {
            Viewport(drawing.points, graph.nodes, w.toFloat(), max(1f, h - axis), displayDensity.density, timeline, covered)
        }
        val selectedIndex = papers.indexOfFirst { it.key == selectedKey }
        var focused by remember(view) { mutableIntStateOf(-1) }
        LaunchedEffect(view, selectedIndex) { if (selectedIndex >= 0) view.reveal(selectedIndex, covered) }
        Canvas(Modifier.fillMaxSize()
            .pointerInput(view) {
                detectTapGestures(
                    onDoubleTap = { view.transform(2f, it) },
                    onTap = { tap -> select(view.pick(tap)?.let { papers[it].key }) },
                )
            }
            .pointerInput(view) {
                detectTransformGestures { at, pan, zoom, _ -> view.transform(zoom, at, pan) }
            }
        ) {
            val baseline = if (timeline) size.height - covered - axis else size.height
            clipRect(bottom = max(0f, baseline)) {
                drawGraph(graph, papers, view, colors, selectedIndex, focused, captions, paint)
            }
            if (timeline) {
                val line = colors.outline
                drawLine(line, Offset(0f, baseline), Offset(size.width, baseline), density)
                var next = size.width + 50 * density
                for (tick in drawing.ticks.asReversed()) {
                    val x = view.tickX(tick.x)
                    if (x !in 0f..size.width) continue
                    drawLine(line, Offset(x, baseline), Offset(x, baseline + 5 * density), density)
                    if (next - x < 48 * density) continue
                    drawContext.canvas.nativeCanvas.drawText(tick.label, x, baseline + 20 * density, paint)
                    next = x
                }
            }
        }

        // Separate semantics and keyboard targets leave pointer gestures to the whole canvas.
        papers.forEachIndexed { i, paper ->
            key(paper.key) {
                Box(Modifier.absoluteOffset {
                    val p = view.center(i)
                    IntOffset((p.x - 12.dp.toPx()).roundToInt(), (p.y - 12.dp.toPx()).roundToInt())
                }.size(24.dp).semantics {
                    contentDescription = descriptions[i]
                    role = Role.Button
                    selected = i == selectedIndex
                    onClick("Show details") { select(paper.key); true }
                }.onFocusChanged {
                    if (it.isFocused) {
                        focused = i
                        view.reveal(i, covered)
                    } else if (focused == i) focused = -1
                }.onKeyEvent {
                    if (it.key == Key.Enter || it.key == Key.Spacebar || it.key == Key.DirectionCenter) {
                        if (it.type == KeyEventType.KeyUp) select(paper.key)
                        true
                    } else false
                }.focusable())
                if (paper.key == exploring) {
                    CircularProgressIndicator(Modifier.absoluteOffset {
                        val p = view.center(i)
                        IntOffset((p.x - 10.dp.toPx()).roundToInt(), (p.y - 10.dp.toPx()).roundToInt())
                    }.size(20.dp).semantics { contentDescription = "Exploring ${labels[i]}" },
                        color = colors.tertiary, strokeWidth = 3.dp)
                }
            }
        }
        Surface(Modifier.align(Alignment.TopEnd), color = colors.surface.copy(alpha = 0.94f), shape = MaterialTheme.shapes.medium) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton({ view.transform(0.8f) }) { Icon(Icons.Filled.Remove, "Zoom out") }
                IconButton({ view.transform(1.25f) }) { Icon(Icons.Filled.Add, "Zoom in") }
                TextButton({ view.fit(covered) }) { Text("Fit") }
            }
        }
    }
}

private fun description(i: Int, papers: List<MapNode>, labels: List<String>, graph: CitationMapLayout): String {
    val node = papers[i]
    val membership = if (node.hit.inLibrary == null) "not in your library" else "in your library"
    val relation = if (node.seed) "starting paper" else graph.connection(i)?.let { (other, kind) ->
        val name = if (papers[other].seed) "the starting paper" else labels[other]
        when (kind) {
            Relation.Reference -> "cites $name"
            Relation.Citing -> "cited by $name"
            Relation.Similar -> "similar to $name"
        }
    }
    return listOfNotNull(labels[i], membership, relation, "explored".takeIf { node.explored && !node.seed }).joinToString(", ")
}

private fun DrawScope.drawGraph(
    graph: CitationMapLayout, papers: List<MapNode>, view: Viewport, colors: ColorScheme,
    selected: Int, focused: Int, captions: List<String>, paint: TextPaint,
) {
    val dp = density
    val dash = PathEffect.dashPathEffect(floatArrayOf(4 * dp, 4 * dp))
    val head = Path()
    val centers = papers.indices.map { view.center(it) }
    val radii = FloatArray(papers.size) { view.radius(it) }
    // Links thin and light, fainter still while a paper is selected; the selected paper's on top.
    val lit = { link: CitationMapLayout.Link -> link.from == selected || link.to == selected }
    for ((a, b, similar) in graph.links.filterNot(lit) + graph.links.filter(lit)) {
        val delta = centers[b] - centers[a]
        val length = delta.getDistance()
        val free = length - radii[a] - radii[b]
        if (free <= 2 * dp) continue
        val unit = delta / length
        val start = centers[a] + unit * radii[a]
        val end = centers[b] - unit * radii[b]
        val on = a == selected || b == selected
        val color = if (on) colors.primary else colors.onSurfaceVariant.copy(alpha = if (selected >= 0) 0.15f else 0.3f)
        drawLine(color, start, end, if (on) 1.8f * dp else 0.75f * dp, pathEffect = if (similar) dash else null)
        if (!similar) {
            val size = min((if (on) 7 else 5) * dp, free * 0.6f)
            val base = end - unit * size
            val side = Offset(-unit.y, unit.x) * (size / 2)
            head.reset()
            head.moveTo(end.x, end.y)
            head.lineTo(base.x + side.x, base.y + side.y)
            head.lineTo(base.x - side.x, base.y - side.y)
            head.close()
            drawPath(head, color)
        }
    }
    val occupied = mutableListOf<Rect>()
    for ((i, paper) in papers.withIndex()) {
        val p = centers[i]
        val r = radii[i]
        val saved = paper.hit.inLibrary != null
        drawCircle(if (saved) colors.primary else colors.surface, r, p)
        if (!saved) drawCircle(colors.onSurfaceVariant, r, p, style = Stroke(1.5f * dp))
        if (paper.explored && !paper.seed) drawCircle(if (saved) colors.onPrimary else colors.outline, 2 * dp, p)
        if (i == selected || i == focused || paper.seed) {
            val color = if (i == selected || i == focused) colors.primary else colors.tertiary
            drawCircle(color, r + 4 * dp, p, style = Stroke(2 * dp))
        }
        occupied.add(Rect(p, r + 2 * dp))
    }

    // Give the selected paper, the seed and the explored papers first choice of space, then the most
    // cited. Until zoomed in only the key papers are labelled; zooming reveals the rest where there's room.
    val keyed = keyLabels(graph.nodes)
    val must = { i: Int -> i == selected || i == focused || papers[i].seed || papers[i].explored }
    val order = listOf(selected, focused) + papers.indices.sortedWith(
        compareByDescending<Int> { papers[it].seed || papers[it].explored }.thenByDescending { graph.nodes[it].citedBy }.thenBy { it })
    for (i in order.distinct()) {
        if (i < 0) continue
        if (!must(i) && !view.zoomedIn && graph.nodes[i].key !in keyed) continue
        val p = centers[i]
        val text = captions[i]
        val half = paint.measureText(text) / 2 + 2 * dp
        val top = p.y + radii[i] + 6 * dp
        val x = p.x.coerceIn(min(half, size.width / 2), max(size.width - half, size.width / 2))
        val box = Rect(x - half, top, x + half, top + paint.descent() - paint.ascent())
        if (p.x !in 0f..size.width || top > size.height || box.bottom < 0f) continue
        if (!must(i) && occupied.any { it.overlaps(box) }) continue
        occupied.add(box)
        drawRect(colors.surface.copy(alpha = 0.9f), box.topLeft, box.size)
        drawContext.canvas.nativeCanvas.drawText(text, x, top - paint.ascent(), paint)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun MapLegend() {
    HorizontalDivider()
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        val colors = MaterialTheme.colorScheme
        for (saved in listOf(true, false)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Canvas(Modifier.size(12.dp)) {
                    if (saved) drawCircle(colors.primary)
                    else drawCircle(colors.onSurfaceVariant, style = Stroke(1.5.dp.toPx()))
                }
                Text(if (saved) "In your library" else "Not in your library", Modifier.padding(start = 5.dp),
                    style = MaterialTheme.typography.bodySmall)
            }
        }
        Text("→ cites", style = MaterialTheme.typography.bodySmall)
        Text("– – similar (not a citation)", style = MaterialTheme.typography.bodySmall)
    }
}
